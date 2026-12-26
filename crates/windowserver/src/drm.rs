//! The native DRM/KMS backend: scanout through GBM and EGL, libseat sessions and libinput.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use calloop::signals::Signals;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopHandle, LoopSignal, PostAction};
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags};
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmEvent, GbmBufferedSurface};
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::input::{
    AbsolutePositionEvent, InputEvent, KeyState, KeyboardKeyEvent, PointerMotionEvent,
};
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, Frame, Renderer, TextureFilter};
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{UdevBackend, UdevEvent, primary_gpu};
use smithay::reexports::drm::control::connector::State as ConnectorState;
use smithay::reexports::drm::control::{
    Device as ControlDevice, Mode, ModeTypeFlags, connector, crtc,
};
use smithay::reexports::gbm::Device as GbmDevice;
use smithay::reexports::input::Libinput;
use smithay::reexports::input::event::pointer::ButtonState;
use smithay::reexports::rustix::fs::OFlags;
use smithay::utils::{DeviceFd, Physical, Point, Size, Transform};
use sugarplum_models::{DesktopPoint, DisplayScale, ScreenshotError, XkbKeycode};
use sugarplum_skylight_protocol::connection::SessionUser;
use sugarplum_windowserver_base::mach::{MachWindowServer, ScreenshotRequest};
use sugarplum_windowserver_base::{Config, FADE_STEP, Hotkey, Input, is_modifier};

use crate::compositor::{Compositor, IDLE_REDRAW, Mappings, insert_error};
use crate::input;
use crate::ipc::IpcServer;
use crate::scene::{self, Layout, Scene};
use crate::screenshot::{self, Failure};

/// The transform that puts (0, 0) at the top left of the scanout buffer. A dmabuf render target
/// uses `Normal`; change this single constant if the VM shows a flipped screen.
const OUTPUT_TRANSFORM: Transform = Transform::Normal;

type Surface = GbmBufferedSurface<GbmAllocator<DrmDeviceFd>, ()>;

struct State {
    compositor: Compositor,
    renderer: GlesRenderer,
    scene: Scene<GlesTexture>,
    surface: Surface,
    drm: DrmDevice,
    session: LibSeatSession,
    libinput: Libinput,
    layout: Layout,
    screenshot_dir: PathBuf,
    pending_output: Vec<ScreenshotRequest>,
    active: bool,
    flip_pending: bool,
    needs_redraw: bool,
    started: bool,
    last_redraw: Instant,
    exit: Option<String>,
    signal: LoopSignal,
    handle: LoopHandle<'static, State>,
    /// Whether the timer that steps window fades is armed. It is only while one runs or a front app report waits.
    fade_timer: bool,
}

struct Output {
    connector: connector::Handle,
    name: String,
    crtc: crtc::Handle,
    mode: Mode,
}

pub fn run(
    mut config: Config,
    session_user: SessionUser,
    scale: Option<u32>,
    ipc: IpcServer,
    screenshot_dir: &Path,
    signals: Signals,
) -> anyhow::Result<()> {
    fn pick_output(drm: &DrmDevice) -> anyhow::Result<Output> {
        let resources = drm.resource_handles()?;
        for &handle in resources.connectors() {
            let info = drm.get_connector(handle, true)?;
            if info.state() != ConnectorState::Connected {
                continue;
            }
            let modes = info.modes();
            let Some(mode) = modes
                .iter()
                .find(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED))
                .or_else(|| modes.first())
                .copied()
            else {
                continue;
            };
            let mut candidates = Vec::new();
            if let Some(encoder) = info.current_encoder().and_then(|e| drm.get_encoder(e).ok()) {
                candidates.extend(encoder.crtc());
            }
            for &encoder in info.encoders() {
                if let Ok(encoder) = drm.get_encoder(encoder) {
                    candidates.extend(resources.filter_crtcs(encoder.possible_crtcs()));
                }
            }
            let Some(&crtc) = candidates.first() else {
                continue;
            };
            return Ok(Output {
                connector: handle,
                name: format!("{}-{}", info.interface().as_str(), info.interface_id()),
                crtc,
                mode,
            });
        }
        Err(anyhow!("no connected connector with a usable CRTC"))
    }

    fn pick_gpu(seat: &str, udev: &UdevBackend) -> anyhow::Result<PathBuf> {
        if let Some(path) = primary_gpu(seat)? {
            return Ok(path);
        }
        udev.device_list()
            .map(|(_, path)| path.to_path_buf())
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("card"))
            })
            .context("no GPU found on this seat")
    }

    let desktop = config.desktop;
    let mut event_loop: EventLoop<'static, State> = EventLoop::try_new()?;
    let handle = event_loop.handle();

    let (mut session, notifier) = LibSeatSession::new().map_err(|e| {
        anyhow!(
            "could not open a seat session: {e}; start seatd and set LIBSEAT_BACKEND=seatd \
             (the user needs the seatd group, e.g. video)"
        )
    })?;
    let seat = session.seat();
    tracing::info!("session seat={seat}");
    handle
        .insert_source(notifier, |event, _, state| state.on_session(event))
        .map_err(insert_error)?;

    let udev = UdevBackend::new(&seat)?;
    let gpu = pick_gpu(&seat, &udev)?;
    handle
        .insert_source(udev, |event, _, _| match event {
            UdevEvent::Added { device_id, path } => {
                tracing::info!("udev device added id={device_id} path={}", path.display());
            }
            UdevEvent::Changed { device_id } => {
                tracing::info!("udev device changed id={device_id}");
            }
            UdevEvent::Removed { device_id } => {
                tracing::info!("udev device removed id={device_id}");
            }
        })
        .map_err(insert_error)?;

    let fd = session.open(
        &gpu,
        OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
    )?;
    let drm_fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (mut drm, drm_notifier) = DrmDevice::new(drm_fd.clone(), true)?;
    handle
        .insert_source(drm_notifier, |event, _, state| match event {
            DrmEvent::VBlank(_) => state.on_vblank(),
            DrmEvent::Error(e) => tracing::warn!("drm error: {e}"),
        })
        .map_err(insert_error)?;
    let gbm = GbmDevice::new(drm_fd.clone())?;

    #[allow(
        unsafe_code,
        reason = "EGLDisplay::new is unsafe because eglTerminate on drop can invalidate other displays"
    )]
    // SAFETY: this process creates exactly one EGLDisplay, for the GBM device, and no other code
    // in it calls eglTerminate or creates displays from the same native handle.
    let display = unsafe { EGLDisplay::new(gbm.clone())? };
    let context = EGLContext::new(&display)?;
    #[allow(
        unsafe_code,
        reason = "GlesRenderer::new is unsafe because the context must not be current on another thread"
    )]
    // SAFETY: the context was just created and this single-threaded process never makes it
    // current anywhere else.
    let mut renderer = unsafe { GlesRenderer::new(context)? };
    renderer.downscale_filter(TextureFilter::Linear)?;
    tracing::info!("renderer gles (GL vendor, version and renderer strings are logged by smithay)");

    let output = pick_output(&drm)?;
    let (mode_w, mode_h) = output.mode.size();
    let output_size = Size::from((i32::from(mode_w), i32::from(mode_h)));
    let layout = Layout::fit(output_size, desktop);
    config.scale = scale.map_or_else(|| scene::backing_scale(layout.scale), DisplayScale::new);
    tracing::info!(
        "drm backend device={} connector={} mode={}x{}@{} crtc={} scale={} backing_scale={} offset={},{}",
        gpu.display(),
        output.name,
        mode_w,
        mode_h,
        output.mode.vrefresh(),
        u32::from(output.crtc),
        layout.scale,
        config.scale.get(),
        layout.offset.x,
        layout.offset.y
    );

    let mut server = MachWindowServer::new(config, session_user, Mappings::default());
    let center = DesktopPoint::new(desktop.width as i32 / 2, desktop.height as i32 / 2);
    server.place_pointer(center);
    let compositor = Compositor::new(server, ipc, screenshot_dir.to_path_buf());

    let drm_surface = drm.create_surface(output.crtc, output.mode, &[output.connector])?;
    let allocator = GbmAllocator::new(gbm, GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
    let render_formats =
        <GlesRenderer as Bind<Dmabuf>>::supported_formats(&renderer).unwrap_or_default();
    let surface = GbmBufferedSurface::new(
        drm_surface,
        allocator,
        &[Fourcc::Argb8888, Fourcc::Xrgb8888],
        render_formats,
    )?;

    let mut libinput = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
    libinput
        .udev_assign_seat(&seat)
        .map_err(|()| anyhow!("libinput could not assign seat {seat}"))?;
    handle
        .insert_source(
            LibinputInputBackend::new(libinput.clone()),
            |event, _, state| state.on_input(event),
        )
        .map_err(insert_error)?;

    handle
        .insert_source(signals, |event, _, state| {
            state.request_exit(format!("{:?}", event.signal()));
        })
        .map_err(insert_error)?;
    handle
        .insert_source(compositor.client_source()?, |_, _, state| {
            if state.compositor.poll() {
                state.needs_redraw = true;
            }
            Ok(PostAction::Continue)
        })
        .map_err(insert_error)?;
    handle
        .insert_source(Timer::from_duration(IDLE_REDRAW), |_, _, state| {
            TimeoutAction::ToDuration(state.idle())
        })
        .map_err(insert_error)?;

    let mut state = State {
        compositor,
        renderer,
        scene: Scene::default(),
        surface,
        drm,
        session: session.clone(),
        libinput,
        layout,
        screenshot_dir: screenshot_dir.to_path_buf(),
        pending_output: Vec::new(),
        active: session.is_active(),
        flip_pending: false,
        needs_redraw: true,
        started: false,
        last_redraw: Instant::now(),
        exit: None,
        signal: event_loop.get_signal(),
        handle: handle.clone(),
        fade_timer: false,
    };

    // The first frame, which no event asks for.
    state.after_dispatch();
    event_loop.run(None, &mut state, |state| {
        state.after_dispatch();
        if state.exit.is_some() {
            state.signal.stop();
        }
    })?;
    tracing::info!(
        "exiting reason={}",
        state.exit.as_deref().unwrap_or("event loop stopped")
    );
    Ok(())
}

impl State {
    fn request_exit(&mut self, reason: String) {
        if self.exit.is_none() {
            self.exit = Some(reason);
        }
        self.signal.stop();
    }

    /// Step the fades one frame, and keep stepping while any runs or a front app report waits.
    fn fade_step(&mut self) -> TimeoutAction {
        if self.compositor.tick() {
            self.needs_redraw = true;
        }
        if self.compositor.needs_ticks() {
            TimeoutAction::ToDuration(FADE_STEP)
        } else {
            self.fade_timer = false;
            TimeoutAction::Drop
        }
    }

    /// Arm the timer that steps fades and ends the wait for a front app report, when either has begun and none
    /// is armed. The loop is otherwise event driven, so nothing ticks at other times.
    fn arm_fade_timer(&mut self) {
        if self.fade_timer || !self.compositor.needs_ticks() {
            return;
        }
        self.fade_timer = true;
        let timer = Timer::from_duration(FADE_STEP);
        if self
            .handle
            .insert_source(timer, |_, _, state| state.fade_step())
            .is_err()
        {
            self.fade_timer = false;
        }
    }

    /// Act on what the dispatched events left to do.
    fn after_dispatch(&mut self) {
        self.service_screenshots();
        if self.active && !self.flip_pending && self.needs_redraw {
            self.render();
        }
        self.arm_fade_timer();
        self.compositor.flush();
    }

    /// Returns how long to wait before the next call.
    fn idle(&mut self) -> Duration {
        self.compositor.resume_accepting();
        let elapsed = self.last_redraw.elapsed();
        if elapsed < IDLE_REDRAW {
            return IDLE_REDRAW - elapsed;
        }
        self.needs_redraw = true;
        IDLE_REDRAW
    }

    fn service_screenshots(&mut self) {
        for request in self.compositor.take_screenshots() {
            if !self.active {
                let failure = Failure::new(ScreenshotError::Inactive, "session is not active");
                self.complete_screenshot(&request, "desktop", Err(failure));
            } else if request.wants_output() {
                self.pending_output.push(request);
                self.needs_redraw = true;
            } else {
                let server = &mut self.compositor.server;
                let cursor = server
                    .server()
                    .cursor_position()
                    .filter(|_| request.wants_cursor());
                let result =
                    screenshot::render_desktop(&mut self.renderer, &mut self.scene, server, cursor);
                self.complete_screenshot(&request, "desktop", result);
            }
        }
    }

    fn complete_screenshot(
        &mut self,
        request: &ScreenshotRequest,
        mode: &str,
        result: Result<screenshot::Shot, Failure>,
    ) {
        screenshot::complete(
            &mut self.compositor,
            &self.screenshot_dir,
            request,
            mode,
            result,
        );
    }

    fn compose(&mut self) -> anyhow::Result<SyncPoint> {
        let started = Instant::now();
        self.scene
            .import_dirty(&mut self.renderer, &mut self.compositor.server);
        self.renderer.upscale_filter(
            self.scene
                .filter(self.compositor.server.server(), &self.layout),
        )?;
        self.scene.ensure_cursor(&mut self.renderer);
        let size: Size<i32, Physical> = self.layout.output;
        let (mut dmabuf, _age) = self.surface.next_buffer()?;
        let mut target = self.renderer.bind(&mut dmabuf)?;
        let sync = {
            let mut frame = self.renderer.render(&mut target, size, OUTPUT_TRANSFORM)?;
            let server = self.compositor.server.server();
            scene::draw(
                &mut frame,
                &self.scene,
                server,
                &self.layout,
                server.cursor_position(),
            )?;
            frame.finish()?
        };
        for request in std::mem::take(&mut self.pending_output) {
            let result = screenshot::read_framebuffer(&mut self.renderer, &target, size);
            screenshot::complete(
                &mut self.compositor,
                &self.screenshot_dir,
                &request,
                "output",
                result,
            );
        }
        tracing::debug!(
            compose_us = started.elapsed().as_micros() as u64,
            "composed frame"
        );
        Ok(sync)
    }

    fn render(&mut self) {
        self.compositor.tick();
        self.last_redraw = Instant::now();
        self.needs_redraw = false;
        match self.compose() {
            Ok(sync) => match self.surface.queue_buffer(Some(sync), None, ()) {
                Ok(()) => {
                    self.flip_pending = true;
                    if !self.started {
                        self.started = true;
                        let desktop = self.layout.desktop;
                        tracing::info!(
                            "Smithay DRM compositor started (desktop={}x{})",
                            desktop.width,
                            desktop.height
                        );
                    }
                }
                Err(e) => tracing::warn!("drm queue_buffer failed: {e}"),
            },
            Err(e) => {
                tracing::warn!("drm render failed: {e}");
                for request in std::mem::take(&mut self.pending_output) {
                    let failure = Failure::new(ScreenshotError::Render, format!("compose: {e}"));
                    self.complete_screenshot(&request, "output", Err(failure));
                }
            }
        }
    }

    fn on_vblank(&mut self) {
        if let Err(e) = self.surface.frame_submitted() {
            tracing::warn!("drm frame_submitted failed: {e}");
        }
        self.flip_pending = false;
    }

    fn on_session(&mut self, event: SessionEvent) {
        match event {
            SessionEvent::PauseSession => {
                self.libinput.suspend();
                self.drm.pause();
                self.active = false;
                self.flip_pending = false;
                let _ = self.compositor.input(Input::ReleaseAll);
                for request in std::mem::take(&mut self.pending_output) {
                    let failure = Failure::new(ScreenshotError::Inactive, "session paused");
                    self.complete_screenshot(&request, "output", Err(failure));
                }
                tracing::info!("session paused");
            }
            SessionEvent::ActivateSession => {
                if self.libinput.resume().is_err() {
                    tracing::warn!("libinput resume failed");
                }
                if let Err(e) = self.drm.activate(false) {
                    tracing::warn!("drm activate failed: {e}");
                }
                if let Err(e) = self.surface.surface().reset_state() {
                    tracing::warn!("drm reset_state failed: {e}");
                }
                self.surface.reset_buffers();
                self.flip_pending = false;
                self.needs_redraw = true;
                self.active = true;
                tracing::info!("session activated");
            }
        }
    }

    fn on_input(&mut self, event: InputEvent<LibinputInputBackend>) {
        let layout = self.layout;
        let input = match event {
            InputEvent::DeviceAdded { device } => {
                tracing::info!("input device added name=\"{}\"", device.name());
                return;
            }
            InputEvent::DeviceRemoved { device } => {
                tracing::info!("input device removed name=\"{}\"", device.name());
                return;
            }
            // Libinput counts devices holding this key. Route the first press and
            // the final release so a second keyboard cannot clear a held modifier.
            InputEvent::Keyboard { ref event, .. }
                if is_modifier(XkbKeycode(event.key_code().raw()))
                    && event.count() > u32::from(event.state() == KeyState::Pressed) =>
            {
                return;
            }
            // Libinput reports the seat-wide count for a button across devices.
            InputEvent::PointerButton { ref event, .. }
                if event.seat_button_count()
                    > u32::from(event.button_state() == ButtonState::Pressed) =>
            {
                return;
            }
            InputEvent::PointerMotion { event } => {
                Input::MotionBy(layout.delta_to_desktop(event.delta_x(), event.delta_y()))
            }
            event => {
                let translated = input::translate(event, |event| {
                    layout.output_to_desktop(Point::from((
                        event.x_transformed(layout.output.w),
                        event.y_transformed(layout.output.h),
                    )))
                });
                let Some(input) = translated else { return };
                input
            }
        };
        let effects = self.compositor.input(input);
        if effects.redraw || effects.moved {
            self.needs_redraw = true;
        }
        match effects.hotkey {
            Some(Hotkey::VtSwitch(vt)) => {
                tracing::info!("vt switch requested vt={vt}");
                if let Err(e) = self.session.change_vt(vt) {
                    tracing::warn!("vt switch failed vt={vt}: {e:?}");
                }
            }
            Some(Hotkey::Exit) => self.request_exit("ctrl-alt-backspace".to_string()),
            None => {}
        }
    }
}
