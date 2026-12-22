//! Client messages.

use sugarplum_models::display::backing_size;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopRect, DockOrientation, DockReason,
    FrontOptions, GroupOrdering, MenuBarRecord, OrderPlace, Pid, PixelSize, ScreenshotError, Seq,
    Stride, WindowId, WindowLevel,
};
use sugarplum_protocol::spaces::Error as SpaceError;
use sugarplum_protocol::transaction::{self, Operation};
use sugarplum_protocol::{
    AppPolicy, BackgroundMask, ClientMessage, Connected, DockBounds, FadeProperty, Header, Hit,
    PointerState, Reply, ServerMessage,
};

use crate::{
    Backings, Delivery, Effects, ScreenshotRequest, Window, WindowKey, WindowListRequest,
    WindowServer, screenshot, spaces, window_list,
};

/// Where a new window goes on an axis if the app asks for a spot off screen.
const OFF_SCREEN_PLACEMENT: i32 = 120;

/// A title cut to what the socket path carries ([`crate::limits::MAX_TITLE_BYTES`]), at a character boundary.
fn truncated_title(mut title: String) -> String {
    if title.len() > crate::limits::MAX_TITLE_BYTES {
        let mut end = crate::limits::MAX_TITLE_BYTES;
        while !title.is_char_boundary(end) {
            end -= 1;
        }
        title.truncate(end);
    }
    title
}

impl<B: Backings> WindowServer<B> {
    /// Handle one message from a client. `payload` holds the bytes that followed
    /// its frame.
    pub fn handle(
        &mut self,
        client: ConnectionId,
        header: Header,
        message: ClientMessage,
        payload: &[u8],
    ) -> Effects {
        let mut fx = self.handle_message(client, header, message, payload);
        self.route_mach(&mut fx);
        fx
    }

    fn handle_message(
        &mut self,
        client: ConnectionId,
        header: Header,
        message: ClientMessage,
        payload: &[u8],
    ) -> Effects {
        if let ClientMessage::Present = message {
            return self.attach_presenter(client, header);
        }
        if let Some(&presenting) = self.presenters.get(&client) {
            return self.presenter_message(client, presenting, header, message);
        }
        if let ClientMessage::MachMemoryData { ok, .. } = message {
            // The relay answers a memory read; it names no process.
            return self.memory_data(client, header.seq, ok, payload);
        }
        if let ClientMessage::MachRequest { port, msgh_id, .. } = message {
            // A Mach request carries its sender's pid in its header. The relay's control socket carries requests of many
            // processes and has no pid of its own; a connection socket has the pid its `NewConnectionPort` named. So a
            // Mach request is checked against the socket's pid (if it has one) in `mach_request`, and binds none.
            return self.mach_request(client, header, port, msgh_id, payload);
        }
        // Every other message (the socket protocol) names the sender's process, which binds the socket to it.
        let mut fx = Effects::default();
        if self.identify(client, header.pid) {
            let changed = self.request(client, header, message, payload, &mut fx);
            fx.redraw |= changed;
        }
        fx
    }

    /// Check a message against its sender, apply it and reply. Returns whether
    /// the screen changed.
    fn request(
        &mut self,
        client: ConnectionId,
        Header { pid, seq }: Header,
        message: ClientMessage,
        payload: &[u8],
        fx: &mut Effects,
    ) -> bool {
        use ClientMessage as C;
        let registered = self.sessions.is_registered(client);
        // Replies need a sequence number, and most requests a registered socket.
        let request = registered && seq != Seq::default();
        let owned = self
            .windows
            .get((pid, message.wid()))
            .is_some_and(|win| win.owner == client);
        let mut changed = false;
        let connecting = matches!(message, C::Connect) && seq != Seq::default();
        let reply = match message {
            C::Spaces { .. } if seq != Seq::default() => {
                let result = if registered {
                    spaces::dispatch(&mut self.spaces, payload)
                } else {
                    Err(SpaceError::Transport)
                };
                let (status, payload) = match result {
                    Ok(payload) => (Ok(()), payload),
                    Err(error) => (Err(error), Vec::new()),
                };
                fx.deliveries.push(Delivery {
                    to: client,
                    pid,
                    message: ServerMessage::SpacesReply {
                        seq,
                        status,
                        len: payload.len() as u32,
                    },
                    payload,
                });
                return false;
            }
            C::Connect if seq != Seq::default() => {
                self.register_client(client, pid, None);
                ServerMessage::Reply(Reply::new(seq, &self.connected(client)))
            }
            C::Create {
                wid: WindowId::NONE,
                rect,
                backing_type,
            } if request => match self.create_window(client, pid, rect, backing_type, fx) {
                Some((assigned, screen_changed)) => {
                    changed = screen_changed;
                    let win = self.windows.get((pid, assigned)).expect("created window");
                    ServerMessage::Reply(Reply::new(seq, &win.geometry()))
                }
                None => ServerMessage::Reply(Reply::failed(seq)),
            },
            C::WindowBounds { wid } | C::WindowMetadata { wid } if request => {
                ServerMessage::Reply(match self.windows.find(wid) {
                    Some(win) if matches!(message, C::WindowBounds { .. }) => {
                        Reply::new(seq, &win.geometry())
                    }
                    Some(win) => Reply::new(seq, &win.metadata()),
                    None => Reply::failed(seq),
                })
            }
            C::WindowAt { point } if request => {
                let hit = self
                    .window_at(point)
                    .and_then(|key| self.windows.get(key))
                    .map(|win| Hit {
                        wid: win.wid(),
                        owner: win.owner,
                        origin: win.rect.origin,
                    });
                ServerMessage::Reply(Reply::new(seq, &hit.unwrap_or_default()))
            }
            C::PointerState if request => {
                let state = PointerState {
                    position: self.pointer.position,
                    input: self.pointer.snapshot(None),
                    modifiers: self.keyboard.reported_modifiers(),
                };
                ServerMessage::Reply(Reply::new(seq, &state))
            }
            C::BackgroundEvents {
                cid,
                mask,
                keep_shape,
                ..
            } => {
                let rects = (!keep_shape).then(|| sugarplum_protocol::background::decode(payload));
                self.set_background(client, cid, mask, rects, fx);
                return false;
            }
            C::BackgroundMask { cid } if request => {
                let mask = self.background_mask(client, cid);
                ServerMessage::Reply(Reply::new(seq, &BackgroundMask { mask }))
            }
            C::MenuBars(record) => return self.set_menu_bar(client, pid, record, fx),
            C::DockBounds if request => ServerMessage::Reply(Reply::new(seq, &self.dock_bounds())),
            C::Transaction { .. } => {
                let operations = transaction::decode(payload);
                return self.transaction(client, pid, &operations, fx);
            }
            C::CopyOrderingGroup { wid } if request => {
                let key = (pid, wid);
                let members = if owned {
                    self.groups
                        .descendants(key)
                        .into_iter()
                        .filter(|&member| self.windows.contains(member))
                        .flat_map(|member| member.1.0.to_le_bytes())
                        .collect()
                } else {
                    Vec::new()
                };
                fx.deliveries.push(Delivery {
                    to: client,
                    pid,
                    message: ServerMessage::OrderingGroup {
                        seq,
                        len: members.len() as u32,
                    },
                    payload: members,
                });
                return false;
            }
            C::AppPolicy(_)
            | C::ActivatePid { .. }
            | C::Screenshot { .. }
            | C::WindowList { .. } => {
                return self.apply(pid, seq, message, fx);
            }
            C::Shape { wid, .. } | C::Move { wid, .. } if request => {
                if owned {
                    changed = self.apply(pid, seq, message, fx);
                    let win = self.windows.get((pid, wid)).expect("owned window");
                    ServerMessage::FrameReply(Reply::new(seq, &win.geometry()))
                } else {
                    ServerMessage::Reply(Reply::failed(seq))
                }
            }
            C::Order { .. }
            | C::DeferredOrdering { .. }
            | C::AddToOrderingGroup { .. }
            | C::RemoveFromOrderingGroup { .. }
            | C::Title { .. }
            | C::Flush { .. }
            | C::Release { .. }
            | C::Level { .. }
            | C::StatusItem { .. }
            | C::WindowFade { .. }
            | C::WindowOpacity { .. }
            | C::WindowResolution { .. }
            | C::WindowTags { .. }
                if owned =>
            {
                return self.apply(pid, seq, message, fx);
            }
            _ => return false,
        };
        fx.send(client, pid, reply);
        if connecting {
            // A client starts with the input state as it is, behind the reply it is waiting for.
            let (buttons, modifiers) = self.input_state();
            fx.send(
                client,
                pid,
                ServerMessage::InputState { buttons, modifiers },
            );
        }
        changed
    }

    /// Keep what `client` says about its menu bar. Shared by the socket protocol's `MenuBars` and Apple's `SetMenuBars`.
    /// Returns whether the screen changed.
    pub(crate) fn set_menu_bar(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        record: MenuBarRecord,
        fx: &mut Effects,
    ) -> bool {
        // Whoever sends it, the record is kept; only the owner's changes the screen.
        let changed = self.menu_bars.set(client, record);
        if changed {
            self.layout_status(None, fx);
        }
        tracing::debug!(
            pid = pid.0,
            cid = client.0,
            owner = self.menu_bars.owner() == Some(client),
            image = record.image_window.0,
            highlighted = record.highlight.is_some(),
            "menu bar record"
        );
        changed
    }

    /// Create a window for `client`: allocate its id, place and record it as `ClientMessage::Create` says, and make
    /// the client its owner. Shared by the socket protocol's `Create` and Apple's `CreateWindow`. Returns the new
    /// window and whether the screen changed, or `None` if the client has the most windows it may.
    pub(crate) fn create_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        rect: DesktopRect,
        backing_type: BackingType,
        fx: &mut Effects,
    ) -> Option<(WindowId, bool)> {
        let wid = self.windows.allocate(client)?;
        let changed = self.apply(
            pid,
            Seq::default(),
            ClientMessage::Create {
                wid,
                rect,
                backing_type,
            },
            fx,
        );
        self.windows
            .get_mut((pid, wid))
            .expect("created window")
            .owner = client;
        Some((wid, changed))
    }

    /// What a socket is told when it connects: its id and the session's display.
    const fn connected(&self, client: ConnectionId) -> Connected {
        Connected {
            connection: client,
            display: self.display(),
        }
    }

    /// Make `client` the presenter of process `pid`'s windows. Refused (and the connection left as it is) unless the
    /// process has a Mach connection, `client` is neither registered as an app nor already a presenter (a presenter
    /// is bound once, to one pid), and no other connection presents for that process.
    fn attach_presenter(&mut self, client: ConnectionId, header: Header) -> Effects {
        let pid = header.pid;
        let mut fx = Effects::default();
        if pid != Pid::default()
            && self.sessions.has_mach_connection(pid)
            && !self.sessions.is_registered(client)
            && !self.presenters.contains_key(&client)
            && !self
                .presenters
                .values()
                .any(|&presenting| presenting == pid)
        {
            tracing::info!(cid = client.0, pid = pid.0, "presenter attached");
            self.presenters.insert(client, pid);
            // The presenter is told the session's display as a connecting socket is, in answer to its hello: the display's
            // scale decides the backing size a frame must have. It is sent nothing else but frame acknowledgements.
            if header.seq != Seq::default() {
                let connected = self.connected(client);
                fx.send(
                    client,
                    pid,
                    ServerMessage::Reply(Reply::new(header.seq, &connected)),
                );
            }
        } else {
            peer_warn!(
                self,
                client,
                "presenter refused",
                cid = client.0,
                pid = pid.0,
                "presenter refused"
            );
            if header.seq != Seq::default() {
                fx.send(client, pid, ServerMessage::Reply(Reply::failed(header.seq)));
            }
        }
        fx
    }

    /// What a presenter may send: frames of its own process's windows, and nothing else.
    fn presenter_message(
        &mut self,
        client: ConnectionId,
        presenting: Pid,
        header: Header,
        message: ClientMessage,
    ) -> Effects {
        let mut fx = Effects::default();
        // A flush for a window this server does not have is answered, not ignored: the presenter cannot see a window go,
        // and without the answer it would send the same frame for ever.
        if let ClientMessage::Flush { wid, .. } = message
            && header.pid == presenting
            && self.windows.get((presenting, wid)).is_none()
        {
            tracing::debug!(
                pid = presenting.0,
                wid = wid.0,
                "presenter flushed an unknown window"
            );
            fx.send(client, presenting, ServerMessage::WindowGone { wid });
            return fx;
        }
        if let ClientMessage::Flush { wid, .. } = message
            && header.pid == presenting
            && self.windows.get((presenting, wid)).is_some_and(|win| {
                // The window belongs to a Mach connection of the same process, never to a socket-path connection.
                self.sessions.pid_of(win.owner) == Some(presenting)
                    && self.sessions.is_mach(win.owner)
            })
        {
            if let ClientMessage::Flush {
                size,
                stride,
                generation,
                frame,
                ..
            } = message
            {
                tracing::debug!(
                    pid = presenting.0,
                    wid = message.wid().0,
                    width = size.width,
                    height = size.height,
                    stride = %stride,
                    generation,
                    frame,
                    buffer = %sugarplum_models::paths::backing(presenting, message.wid()).into_path_buf().display(),
                    "presenter frame for a window of its process"
                );
            }
            let accepted = self.apply(presenting, header.seq, message.clone(), &mut fx);
            fx.redraw = accepted;
            if accepted {
                self.client_backing_presented((presenting, message.wid()));
            }
            if !accepted {
                tracing::debug!(pid = presenting.0, "presenter frame refused");
            }
            // `apply` takes a frame only if it is the backing size of the window; say so, so the presenter can stop sending it.
            if accepted
                && let ClientMessage::Flush {
                    wid,
                    generation,
                    frame,
                    ..
                } = message
            {
                fx.send(
                    client,
                    presenting,
                    ServerMessage::FrameAccepted {
                        wid,
                        generation,
                        frame,
                    },
                );
            }
        } else {
            peer_warn!(
                self,
                client,
                "presenter message refused",
                cid = client.0,
                pid = header.pid.0,
                presenting = presenting.0,
                "presenter message refused"
            );
        }
        fx
    }

    /// The connection that presents for process `pid`, if any.
    pub(crate) fn presenter_of(&self, pid: Pid) -> Option<ConnectionId> {
        self.presenters
            .iter()
            .find_map(|(&client, &presenting)| (presenting == pid).then_some(client))
    }

    /// Tell the presenter of `pid` that its window `wid` no longer exists. Only a window of a Mach connection has a
    /// presenter (a socket-path app's pixels never go through one), so callers check that first.
    pub(crate) fn tell_presenter_gone(&self, pid: Pid, wid: WindowId, fx: &mut Effects) {
        if let Some(presenter) = self.presenter_of(pid) {
            fx.send(presenter, pid, ServerMessage::WindowGone { wid });
        }
    }

    /// Whether `client` owns the window `wid` of process `pid`.
    pub(crate) fn owns_window(&self, client: ConnectionId, pid: Pid, wid: WindowId) -> bool {
        self.windows
            .get((pid, wid))
            .is_some_and(|win| win.owner == client)
    }

    /// Change the state as an accepted message says. Returns whether the screen
    /// changed.
    pub(crate) fn apply(
        &mut self,
        pid: Pid,
        seq: Seq,
        mut message: ClientMessage,
        fx: &mut Effects,
    ) -> bool {
        use ClientMessage as C;
        if self.sessions.needs_layout(pid) {
            let name = self.config.keyboard_layout.clone();
            tracing::info!(pid = pid.0, layout = %name, "sending keyboard layout");
            self.notify(pid, ServerMessage::KeyboardLayout { name }, fx);
        }
        let wid = message.wid();
        let key = (pid, wid);
        let places = matches!(
            message,
            C::Create { .. }
                | C::Shape { .. }
                | C::Move { .. }
                | C::Order { .. }
                | C::Title { .. }
                | C::Flush { .. }
        );
        if places && !self.windows.contains(key) {
            self.stacking.push(key);
        }
        let status = self.stacking.status.contains(&key);
        // Status slots and shapes in window coordinates keep the current origin.
        if let Some(win) = self.windows.get(key) {
            match &mut message {
                C::Create { rect, .. } if status => rect.origin = win.rect.origin,
                C::Shape {
                    rect, keep_origin, ..
                } if status || *keep_origin => rect.origin = win.rect.origin,
                C::Move { origin, .. } if status => *origin = win.rect.origin,
                _ => {}
            }
        }
        let resized = status
            && match message {
                C::Create { rect, .. } | C::Shape { rect, .. } => self
                    .windows
                    .get(key)
                    .is_some_and(|win| win.rect.size != rect.size),
                _ => false,
            };
        let changed = match message {
            C::StatusItem {
                registered: register,
                ..
            } => {
                if register && !status && self.windows.contains(key) {
                    self.stacking.status.push(key);
                } else if !register {
                    self.stacking.status.retain(|&k| k != key);
                    if let Some(win) = self.windows.get_mut(key) {
                        win.status_hidden = false;
                    }
                }
                if register && let Some(win) = self.windows.get_mut(key) {
                    win.level = WindowLevel::Status;
                }
                self.layout_status(register.then_some(key), fx);
                let place = if register {
                    OrderPlace::Above
                } else {
                    OrderPlace::Out
                };
                self.order_window(key, place, WindowId::NONE, fx);
                true
            }
            C::AppPolicy(policy) => {
                let ui_element = policy == AppPolicy::UiElement;
                tracing::info!(pid = pid.0, ui_element, "app policy");
                self.sessions.set_ui_element(pid, ui_element);
                false
            }
            C::Create {
                rect, backing_type, ..
            } => {
                let desktop = self.config.desktop;
                let place = |pos: i32, extent: u32| {
                    if (0..i64::from(extent)).contains(&i64::from(pos)) {
                        pos
                    } else {
                        OFF_SCREEN_PLACEMENT
                    }
                };
                let win = self.windows.entry(key);
                win.rect = DesktopRect {
                    origin: DesktopPoint::new(
                        place(rect.origin.x, desktop.width),
                        place(rect.origin.y, desktop.height),
                    ),
                    size: rect.size,
                };
                win.backing_type = if backing_type == BackingType::Retained {
                    BackingType::Buffered
                } else {
                    backing_type
                };
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", win.rect.origin.x, win.rect.origin.y),
                    size = %format_args!("{}x{}", rect.size.width, rect.size.height),
                    "window created"
                );
                true
            }
            C::Shape { rect, .. } => {
                let win = self.windows.entry(key);
                if win.rect.size != rect.size {
                    win.backing_size = PixelSize::default();
                    self.backings.unmap(key);
                }
                win.rect = rect;
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", rect.origin.x, rect.origin.y),
                    size = %format_args!("{}x{}", rect.size.width, rect.size.height),
                    "window shaped"
                );
                true
            }
            C::Move { origin, .. } => {
                self.windows.entry(key).rect.origin = origin;
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", origin.x, origin.y),
                    "window moved"
                );
                true
            }
            C::Order {
                place, relative_to, ..
            } => {
                self.order_window(key, place, relative_to, fx);
                true
            }
            C::Title { title, .. } => {
                let win = self.windows.entry(key);
                win.title = truncated_title(title);
                // Mark the extra before its first frame and before AppKit's
                // later status-slot registration can identify it.
                if win.title.starts_with("com.apple.menuextra.") {
                    win.level = WindowLevel::Status;
                }
                tracing::info!(pid = pid.0, wid = wid.0, title = ?win.title, "window titled");
                true
            }
            C::Flush {
                size,
                stride,
                generation,
                frame,
                ..
            } => {
                let display = self.display();
                let Some(win) = self.windows.get_mut(key) else {
                    return false;
                };
                // Geometry comes from create, move and shape requests. A
                // frame produced before a resize or resolution switch cannot
                // replace the backing with the wrong dimensions.
                if win.rect.size.is_empty() || size.is_empty() {
                    return false;
                }
                let window_scale = display.window_scale(win.resolution);
                let expected = backing_size(win.rect.size, window_scale);
                if size != expected {
                    return false;
                }
                let min_stride = Stride::packed(size.width);
                let max_stride = sugarplum_models::display::max_stride(size.width);
                let effective_stride = if stride.0 > 0 { stride } else { min_stride };
                if effective_stride > max_stride {
                    return false;
                }
                if effective_stride < min_stride {
                    return false;
                }
                if win.backing_size != size || win.generation != generation {
                    self.backings.unmap(key);
                }
                win.generation = generation;
                win.take_frame(size, effective_stride);
                self.backings.map(key);
                tracing::info!(
                    pid = pid.0,
                    wid = wid.0,
                    pos = %format_args!("({},{})", win.rect.origin.x, win.rect.origin.y),
                    size = %format_args!("{}x{}", win.rect.size.width, win.rect.size.height),
                    backing = %format_args!("{}x{}", size.width, size.height),
                    stride = %win.stride,
                    seq = frame,
                    "window flushed"
                );
                true
            }
            C::Release { .. } => {
                let front = self.is_active_front(key);
                let mach = self
                    .windows
                    .get(key)
                    .is_some_and(|win| self.sessions.is_mach(win.owner));
                if let Some(win) = self.windows.remove(key) {
                    self.release_client_backing(&win, fx);
                    self.spaces.forget_window(wid);
                    if mach {
                        self.backings.discard(key);
                        self.tell_presenter_gone(pid, wid, fx);
                    } else {
                        self.backings.unmap(key);
                    }
                    // The window's structural regions go with it.
                    self.structural.retain(|_, region| region.wid != wid);
                }
                if status {
                    self.stacking.status.retain(|&k| k != key);
                    self.layout_status(None, fx);
                }
                self.stacking.remove(key);
                self.groups.detach_all(key);
                self.forget_input_focus(key);
                tracing::info!(pid = pid.0, wid = wid.0, "window released");
                self.pass_focus_on(front, fx);
                true
            }
            C::Level { level, .. } => {
                if let Some(win) = self.windows.get_mut(key) {
                    win.level = if status { WindowLevel::Status } else { level };
                    tracing::info!(
                        pid = pid.0,
                        wid = wid.0,
                        level = i32::from(win.level),
                        "window level set"
                    );
                    true
                } else {
                    false
                }
            }
            C::WindowFade { property, .. } => {
                if let Some(win) = self.windows.get_mut(key) {
                    match property {
                        FadeProperty::OnOrderOut(on) => win.fade_on_order_out = on,
                        FadeProperty::Duration(duration) => win.fade_duration = duration,
                    }
                }
                false
            }
            C::WindowOpacity { opaque, .. } => {
                if let Some(win) = self.windows.get_mut(key) {
                    win.opaque = opaque;
                }
                false
            }
            C::WindowResolution { resolution, .. } => {
                let display = self.display();
                if resolution.get().is_finite()
                    && resolution.get() > 0.0
                    && let Some(win) = self.windows.get_mut(key)
                    && (win.resolution.get() - resolution.get()).abs() > f64::EPSILON
                {
                    win.resolution = resolution;
                    // A late resolution notification can describe the already
                    // presented Dock. Its observer skips identical frames.
                    if win.backing_size
                        != backing_size(win.rect.size, display.window_scale(resolution))
                    {
                        win.backing_size = PixelSize::default();
                        self.backings.unmap(key);
                    }
                }
                false
            }
            C::WindowTags { mask, clear, .. } => {
                if let Some(win) = self.windows.get_mut(key) {
                    if clear {
                        win.tags.remove(mask);
                    } else {
                        win.tags.insert(mask);
                    }
                    // Shows which bits AppKit sets: only the prevents-activation one is acted on.
                    tracing::debug!(
                        pid = pid.0,
                        wid = wid.0,
                        clear,
                        tags = %format_args!("{:#034x}", win.tags.as_u128()),
                        "window tags"
                    );
                }
                false
            }
            C::AddToOrderingGroup {
                parent, ordering, ..
            } => {
                let parent_key = (pid, parent);
                let same_owner = self.windows.get(parent_key).map(|win| win.owner)
                    == self.windows.get(key).map(|win| win.owner);
                let attached = same_owner && self.groups.attach(parent_key, key, ordering);
                tracing::debug!(
                    pid = pid.0,
                    parent = parent.0,
                    child = wid.0,
                    ordering = i32::from(ordering),
                    attached,
                    "ordering group add"
                );
                false
            }
            C::RemoveFromOrderingGroup { .. } => {
                self.groups.detach_from_parent(key);
                tracing::debug!(pid = pid.0, wid = wid.0, "ordering group remove");
                false
            }
            C::DeferredOrdering { .. } => {
                if self.sessions.pending_click == Some(key) {
                    self.sessions.pending_click = None;
                    tracing::debug!(
                        pid = pid.0,
                        wid = wid.0,
                        "deferred ordering completes the click"
                    );
                    self.complete_click(key, fx)
                } else {
                    tracing::debug!(
                        pid = pid.0,
                        wid = wid.0,
                        "deferred ordering without a pending click"
                    );
                    false
                }
            }
            C::ActivatePid { target, options } => self.request_activation(pid, target, options, fx),
            C::Screenshot { name, flags } => {
                if screenshot::valid_name(&name) {
                    fx.screenshots.push(ScreenshotRequest {
                        pid,
                        seq,
                        name,
                        flags,
                    });
                } else {
                    tracing::warn!("screenshot failed name={name:?} error=invalid name");
                    self.reply_screenshot(pid, seq, Err(ScreenshotError::Name), (0, 0), fx);
                }
                false
            }
            C::WindowList { name } => {
                if window_list::valid_name(&name) {
                    let (list, count) = self.window_list();
                    fx.window_lists.push(WindowListRequest {
                        pid,
                        seq,
                        name,
                        json: list.to_string(),
                        count,
                    });
                } else {
                    tracing::warn!("window list failed name={name:?} error=invalid name");
                    let reply = ServerMessage::WindowList {
                        seq,
                        result: Err(ScreenshotError::Name),
                        count: 0,
                    };
                    self.notify(pid, reply, fx);
                }
                false
            }
            C::Connect
            | C::WindowBounds { .. }
            | C::WindowAt { .. }
            | C::WindowMetadata { .. }
            | C::Spaces { .. }
            | C::PointerState
            | C::BackgroundEvents { .. }
            | C::BackgroundMask { .. }
            | C::MenuBars(_)
            | C::Transaction { .. }
            | C::CopyOrderingGroup { .. }
            | C::MachRequest { .. }
            | C::MachMemoryData { .. }
            | C::Present
            | C::DockBounds => {
                tracing::debug!("unhandled request pid={pid}");
                false
            }
        };
        if resized {
            self.layout_status(Some(key), fx);
        }
        self.client_backing_resized(key, fx);
        changed
    }

    /// Make `target` the front app, as `requester` asked: `ActivatePid` from a socket client and
    /// `SetFrontProcess` from a Mach client both end here. Returns whether the screen changed.
    pub(crate) fn request_activation(
        &mut self,
        pid: Pid,
        target: Pid,
        options: FrontOptions,
        fx: &mut Effects,
    ) -> bool {
        if target == Pid::default() {
            return false;
        }
        if self.sessions.client_for(target).is_none() {
            tracing::info!(
                requester = pid.0,
                target = target.0,
                options = options.bits(),
                "activation request dropped: target not connected"
            );
            return false;
        }
        // Big Sur leaves raising to the app's own `SLSOrderFrontConditionally`, except
        // perhaps with the all-windows option.
        let raised = if options.contains(FrontOptions::ALL_WINDOWS) {
            let windows = &self.windows;
            self.stacking.raise_each_in_level(windows, |k| {
                k.0 == target
                    && windows
                        .get(k)
                        .is_some_and(|win| win.mapped && win.is_focusable())
            })
        } else {
            0
        };
        let activated = self.activate(target, fx);
        tracing::info!(
            requester = pid.0,
            target = target.0,
            options = options.bits(),
            windows = raised,
            activated,
            "activation requested"
        );
        raised > 0 || activated
    }

    /// Place the status items right to left from the top right corner, and tell the apps whose item
    /// moved or came back. `notify` is told even if its item did not move.
    ///
    /// The items get the rightmost `min(available space, bar width)` points, where the available
    /// space is the one in the record on screen (the whole bar without one). Every item from the
    /// first that does not fit is hidden: neither drawn nor hit, and sent no frame. Items that stay
    /// visible do not move. The owner of a hidden item is not told that it was hidden, as real macOS
    /// does; its window only stops being on screen.
    pub(crate) fn layout_status(&mut self, notify: Option<WindowKey>, fx: &mut Effects) {
        let width = self.config.desktop.width;
        let room = self
            .menu_bars
            .shown()
            .and_then(|(_, record)| record.available_space)
            .map_or(width, |space| {
                u32::try_from(space.get()).unwrap_or(0).min(width)
            });
        let mut used = 0u32;
        let mut fits = true;
        for index in 0..self.stacking.status.len() {
            let key @ (pid, wid) = self.stacking.status[index];
            let Some(win) = self.windows.get_mut(key) else {
                continue;
            };
            fits = fits && used.saturating_add(win.rect.size.width) <= room;
            if !fits {
                win.status_hidden = true;
                continue;
            }
            used += win.rect.size.width;
            let was_hidden = std::mem::take(&mut win.status_hidden);
            let slot = DesktopPoint::new(width.saturating_sub(used) as i32, 0);
            if win.rect.origin == slot && notify != Some(key) && !was_hidden {
                continue;
            }
            win.rect.origin = slot;
            let frame = win.geometry();
            tracing::info!(
                pid = pid.0,
                wid = wid.0,
                x = frame.rect.origin.x,
                width = frame.rect.size.width,
                "status frame"
            );
            self.notify(pid, ServerMessage::StatusFrame(frame), fx);
        }
    }

    pub(crate) fn order_window(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        fx: &mut Effects,
    ) {
        let front = place == OrderPlace::Out && self.is_active_front(key);
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        // An order-out with the fade property set keeps the window drawn, fading, though it is
        // ordered out in every other way; a second order-out or an order-in ends the fade at once.
        let was_fading = win.is_fading();
        let fades = place == OrderPlace::Out && !was_fading && win.start_fade();
        if !fades {
            win.end_fade();
        }
        win.mapped = place != OrderPlace::Out;
        win.ordered = Some(win.mapped);
        if fades {
            tracing::debug!(
                pid = key.0.0,
                wid = key.1.0,
                duration_ms = win.fade_duration.as_millis() as u64,
                "fade started"
            );
        } else if was_fading {
            tracing::debug!(pid = key.0.0, wid = key.1.0, "fade cut short");
        }
        self.stacking.place(key, place, relative_to, &self.windows);
        let (pid, wid) = key;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            place = i32::from(place),
            "window ordered"
        );
        if place == OrderPlace::Out {
            self.forget_input_focus(key);
        }
        self.pass_focus_on(front, fx);
    }

    /// Apply a transaction's operations in order, as one step: one `fx`, so nothing is drawn in
    /// between. Each goes through the code of the single request it stands for. Operations on
    /// windows the sender does not own are skipped.
    fn transaction(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        operations: &[Operation],
        fx: &mut Effects,
    ) -> bool {
        use ClientMessage as C;
        let mut changed = false;
        for &operation in operations {
            let wid = operation.wid();
            let key = (pid, wid);
            if !self.windows.get(key).is_some_and(|win| win.owner == client) {
                tracing::debug!(
                    pid = pid.0,
                    wid = wid.0,
                    ?operation,
                    "transaction operation skipped"
                );
                continue;
            }
            changed |= match operation {
                Operation::SetLevel { wid, level } => {
                    self.apply(pid, Seq::default(), C::Level { wid, level }, fx)
                }
                Operation::Order {
                    wid,
                    place,
                    relative,
                } => self.apply(
                    pid,
                    Seq::default(),
                    C::Order {
                        wid,
                        place,
                        relative_to: relative,
                    },
                    fx,
                ),
                Operation::OrderGroup {
                    place, relative, ..
                } => {
                    self.order_group(key, place, relative, fx);
                    true
                }
                Operation::Reset { .. } => {
                    // Big Sur's effect is unknown: this takes the window out of its group.
                    self.groups.detach_all(key);
                    false
                }
            };
        }
        tracing::debug!(
            pid = pid.0,
            operations = operations.len(),
            "transaction applied"
        );
        changed
    }

    /// Order a window with the windows attached under it. Out orders them all out. Any other place
    /// puts the window where a single order would, then each attached window that is ordered in
    /// directly above or below its parent, keeping group order; one that is ordered out stays out.
    fn order_group(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        fx: &mut Effects,
    ) {
        self.order_window(key, place, relative_to, fx);
        if place == OrderPlace::Out {
            for member in self.groups.descendants(key) {
                self.order_window(member, OrderPlace::Out, WindowId::NONE, fx);
            }
        } else {
            self.place_attached(key, fx);
        }
    }

    /// Put the windows attached under `parent` against it, and theirs against them.
    fn place_attached(&mut self, parent: WindowKey, fx: &mut Effects) {
        let (mut above, mut below) = (parent, parent);
        for (child, ordering) in self.groups.children(parent).to_vec() {
            if !self.windows.get(child).is_some_and(|win| win.mapped) {
                continue;
            }
            let (place, anchor) = match ordering {
                GroupOrdering::Above => (OrderPlace::Above, above),
                GroupOrdering::Below => (OrderPlace::Below, below),
            };
            self.order_window(child, place, anchor.1, fx);
            self.place_attached(child, fx);
            // The next sibling goes beyond everything that was just placed with this one.
            let mut placed = vec![child];
            placed.extend(self.groups.descendants(child));
            placed.retain(|&member| self.windows.get(member).is_some_and(|win| win.mapped));
            match ordering {
                GroupOrdering::Above => above = self.stacking.highest(&placed).unwrap_or(child),
                GroupOrdering::Below => below = self.stacking.lowest(&placed).unwrap_or(child),
            }
        }
    }

    /// Whether `key` is the front window of the active app, the one that receives the next key.
    fn is_active_front(&self, key: WindowKey) -> bool {
        self.sessions.active == Some(key.0) && self.front_window() == Some(key)
    }

    /// After the active app's front window (see [`Self::is_active_front`]) left the screen, by being
    /// ordered out or released: activate the owner of the window that now receives the next key.
    /// AppKit can close its last document without disconnecting. Whichever of the order-out and the
    /// release comes first does it, and the other finds the window no longer front.
    fn pass_focus_on(&mut self, was_front: bool, fx: &mut Effects) {
        if was_front && let Some((next, _)) = self.front_window() {
            self.activate(next, fx);
        }
    }

    /// Forget a window that left the screen or the server as the key-focus window or the
    /// window of a pending click.
    fn forget_input_focus(&mut self, key: WindowKey) {
        if self.sessions.key_focus == Some(key) {
            self.sessions.key_focus = None;
        }
        if self.sessions.pending_click == Some(key) {
            self.sessions.pending_click = None;
        }
    }

    pub(crate) fn dock_bounds(&self) -> DockBounds {
        let desktop = self.config.desktop;
        // The Dock's window can cover the desktop. Only its visible pixels
        // occupy screen space, just as only those pixels receive clicks.
        let bounds = self
            .visible_windows()
            .filter(|win| win.is_dock())
            .filter_map(|win: &Window| win.pixel_bounds(self.backings.pixels(win.key())?, desktop))
            .reduce(|visible, other| visible.union(&other));
        let rect = if let Some(visible) = bounds {
            DesktopRect::new(
                visible.min.x as i32,
                visible.min.y as i32,
                visible.width() as u32,
                visible.height() as u32,
            )
        } else {
            DesktopRect::new(0, desktop.height as i32, desktop.width, 0)
        };
        // Big Sur's bottom Dock orientation, with no special reason.
        DockBounds {
            rect,
            orientation: DockOrientation::Bottom,
            reason: DockReason::NONE,
        }
    }
}
