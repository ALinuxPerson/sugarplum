use a4d_sys::xpc::{Borrowed, Connection, Dictionary, Kind, Owned, Raw, SerialQueue};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

/// Command numbers of the `command` key in Big Sur LaunchServices requests.
mod command {
    /// `LSClientToServerConnection::setupServerConnection`; sends `clientversion`, reads `serverversion` and `reconnectclient`.
    pub const SETUP_CONNECTION: i64 = 100;
    /// `LSSharedMemoryPage::CopyForSessionID`, asking for the session's shared info page
    /// (`lsinfopage`, an xpc_shmem of at least 0xe460 bytes, header version 0x104). Darling's
    /// libxpc stubs `xpc_shmem_create` and `xpc_shmem_map`, so no page can be sent; on
    /// `success: false` the client gets no page and falls back to ordinary server queries.
    pub const COPY_SHARED_MEMORY_PAGE: i64 = 110;
    /// `_LSCopyFrontApplication`.
    pub const COPY_FRONT_APPLICATION: i64 = 300;
    /// `_LSCopyApplicationInformation`.
    pub const COPY_APPLICATION_INFORMATION: i64 = 360;
    /// `LSNotificationReceiver::modify`.
    pub const MODIFY_NOTIFICATIONS: i64 = 410;
    /// `_LSApplicationCheckIn` and `_LSReCheckinApplication`.
    pub const APPLICATION_CHECK_IN: i64 = 500;
    /// `_LSApplicationCheckIn`, sent with no arguments; reads `success` and the `result` dictionary.
    pub const COPY_CHECKED_IN_INFORMATION: i64 = 505;
    /// `_LSSetApplicationInformation`.
    pub const SET_APPLICATION_INFORMATION: i64 = 510;
}

/// Notification codes delivered to listeners registered with `MODIFY_NOTIFICATIONS`.
mod notification {
    pub const BECAME_FRONTMOST: i64 = 512;
    pub const LOST_FRONTMOST: i64 = 513;
    pub const ORDER_CHANGED: i64 = 514;
    pub const MENU_BAR_ACQUIRED: i64 = 516;
    pub const MENU_BAR_LOST: i64 = 517;
}

const SERVICE: &std::ffi::CStr = c"com.apple.coreservices.launchservicesd";
/// Version reported to clients; equal to the `clientversion` Big Sur's LaunchServices sends.
const SERVER_VERSION: u64 = 0x1090_0000;
/// Low word of the first app's ASN; later apps count up from it.
const FIRST_ASN: u64 = 0x1001;
/// High word marking an ASN whose low word is a pid.
const PID_ASN_HIGH: u64 = 1;
/// ASN low word that resolves to the calling process.
const ASN_LOW_CALLER: u32 = 0xffff_fffe;
/// ASN low word that resolves to the front app.
const ASN_LOW_FRONT: u32 = 0xffff_ffff;
/// Alternate ASN low word that also resolves to the front app.
const ASN_LOW_FRONT_ALT: u32 = 0xffff_fffd;
/// Unix seconds at 2001-01-01, the CFAbsoluteTime epoch used for `when`.
const CF_ABSOLUTE_TIME_EPOCH: f64 = 978_307_200.0;
/// `Flavor` reported when the app supplied none.
const DEFAULT_FLAVOR: i64 = 3;
/// errno value for "no such process", the `err` when the caller has no entry.
const ESRCH: i64 = 3;
const ASN_UUID: [u8; 16] = [
    0xc9, 0x61, 0x72, 0xa0, 0xce, 0x74, 0x4d, 0x62, 0xaf, 0xef, 0xec, 0xfe, 0x4d, 0x04, 0xd8, 0x27,
];

struct App {
    pid: i32,
    asn: u64,
    session: i64,
    info: Owned,
}

impl App {
    fn sync_defaults(&self, front: Option<u64>) {
        let info = self.info.dictionary();
        info.set(c"LSASN", asn_dictionary(self.asn).borrow());
        info.set_int(c"pid", self.pid.into());
        info.set_int(c"originalPid", self.pid.into());
        info.set_int(c"LSSessionID", self.session);
        if !info.has_string(c"ApplicationType") {
            info.set_string(c"ApplicationType", c"Foreground");
        }
        info.set_bool(c"LSApplicationHasRegistered", true);
        if info.value(c"Flavor").is_none() {
            info.set_int(c"Flavor", DEFAULT_FLAVOR);
        }
        let front = asn_dictionary(front.unwrap_or(self.asn));
        info.set(c"LSFrontASN", front.borrow());
        info.set(c"LSMenuBarOwnerASN", front.borrow());
        info.set_bool(c"LSFrontReservationExists", false);
    }
}

fn asn_dictionary(asn: u64) -> Owned {
    let object = Dictionary::create();
    let dict = object.dictionary();
    dict.set_uuid(c"com.apple.coreservices.asn", &ASN_UUID);
    dict.set_uint(c"com.apple.coreservices.asn.hi", asn >> 32);
    dict.set_uint(c"com.apple.coreservices.asn.lo", u64::from(asn as u32));
    object
}

struct Registration {
    pid: i32,
    client_id: u64,
    session: i64,
    codes: Vec<u64>,
    asns: Vec<u64>,
    connection: Option<Owned>,
    next_message: u64,
}

impl Registration {
    fn matches(&self, app: &App, code: i64) -> bool {
        self.codes.contains(&(code as u64))
            && (self.asns.is_empty()
                || self.asns.iter().any(|&asn| {
                    asn == app.asn
                        || if asn >> 32 == PID_ASN_HIGH {
                            asn as i32 == app.pid
                        } else {
                            asn as u32 == app.asn as u32
                        }
                }))
    }
}

struct Service {
    queue: SerialQueue,
    apps: Vec<App>,
    front: Option<u64>,
    registrations: Vec<Registration>,
}

impl Service {
    fn app_by_pid(&self, pid: i32) -> Option<usize> {
        self.apps.iter().position(|app| app.pid == pid)
    }

    fn resolve(&self, asn: u64, pid: i32) -> Option<usize> {
        if asn >> 32 == PID_ASN_HIGH {
            return self.app_by_pid(asn as i32);
        }
        let low = asn as u32;
        if asn == 0 || low == ASN_LOW_CALLER {
            return self.app_by_pid(pid);
        }
        if matches!(low, ASN_LOW_FRONT | ASN_LOW_FRONT_ALT) {
            return self.apps.iter().position(|app| Some(app.asn) == self.front);
        }
        self.apps
            .iter()
            .position(|app| app.asn == asn || app.asn == u64::from(low))
    }

    fn notify(&mut self, index: usize, code: i64) {
        let app = &self.apps[index];
        app.sync_defaults(self.front);
        for registration in &mut self.registrations {
            let Some(connection) = &registration.connection else {
                continue;
            };
            if !registration.matches(app, code) {
                continue;
            }
            let message = Dictionary::create();
            let dict = message.dictionary();
            let msgid = registration.next_message;
            registration.next_message += 1;
            dict.set_int(c"code", code);
            dict.set_uint(c"clientid", registration.client_id);
            dict.set_int(c"session", registration.session);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            dict.set_double(c"when", now.as_secs() as f64 - CF_ABSOLUTE_TIME_EPOCH);
            dict.set_uint(c"affected", app.asn);
            dict.set(c"info", app.info.dictionary().copy().borrow());
            dict.set_uint(c"msgid", msgid);
            if tracing::enabled!(tracing::Level::TRACE) {
                tracing::trace!(pid = registration.pid, msg = %dict.description(), "notify.msg");
            }
            connection.connection().send(dict);
            tracing::info!(
                code,
                pid = registration.pid,
                clientid = registration.client_id,
                affected = format_args!("{:#x}", app.asn),
                msgid,
                "notify"
            );
        }
    }

    fn set_front(&mut self, index: usize) {
        let asn = self.apps[index].asn;
        if self.front == Some(asn) {
            return;
        }
        let old = self.front.replace(asn);
        if let Some(old_index) = self.apps.iter().position(|app| Some(app.asn) == old) {
            self.notify(old_index, notification::LOST_FRONTMOST);
            self.notify(old_index, notification::MENU_BAR_LOST);
        }
        for code in [
            notification::BECAME_FRONTMOST,
            notification::MENU_BAR_ACQUIRED,
            notification::ORDER_CHANGED,
        ] {
            self.notify(index, code);
        }
    }

    #[allow(unsafe_code)]
    fn register(&mut self, pid: i32, session: i64, message: Dictionary<'_>, context: Raw) {
        let client_id = message.uint(c"clientid");
        let index = match self
            .registrations
            .iter()
            .position(|r| r.pid == pid && r.client_id == client_id)
        {
            Some(index) => index,
            None if self.registrations.len() < 64 => {
                self.registrations.push(Registration {
                    pid,
                    client_id,
                    session,
                    codes: Vec::new(),
                    asns: Vec::new(),
                    connection: None,
                    next_message: 1,
                });
                self.registrations.len() - 1
            }
            None => return,
        };
        let reg = &mut self.registrations[index];
        reg.session = session;
        if reg.connection.is_none()
            && let Some(connection) = message
                .value(c"listener")
                .and_then(|listener| Connection::from_endpoint(listener.borrow()))
        {
            let peer = connection.connection();
            peer.set_queue(&self.queue);
            // The context is process-long and the connection targets the service queue.
            unsafe { peer.set_handler(notification_event, context) };
            peer.resume();
            reg.connection = Some(connection);
        }
        if let Some(codes) = message.array(c"set") {
            reg.codes = codes.take(64).collect();
        }
        if let Some(additions) = message.array(c"addasn") {
            for asn in additions {
                if reg.asns.len() == 16 {
                    break;
                }
                if !reg.asns.contains(&asn) {
                    reg.asns.push(asn);
                }
            }
        }
        if let Some(removals) = message.array(c"removeasn") {
            for asn in removals {
                if let Some(index) = reg.asns.iter().position(|&value| value == asn) {
                    reg.asns.swap_remove(index);
                }
            }
        }
        tracing::info!(
            pid,
            clientid = client_id,
            codes = ?reg.codes,
            asns = ?reg.asns,
            "tx register_notification"
        );
    }

    fn app_info(&self, index: Option<usize>, reply: Dictionary<'_>, include_info: bool) {
        reply.set_bool(c"success", index.is_some());
        if let Some(index) = index {
            let app = &self.apps[index];
            app.sync_defaults(self.front);
            if include_info {
                reply.set(c"result", app.info.dictionary().copy().borrow());
            }
        }
    }

    fn check_in(&mut self, pid: i32, session: i64, message: Dictionary<'_>) -> Option<usize> {
        let index = match self.app_by_pid(pid) {
            Some(index) => index,
            None if self.apps.len() < 64 => {
                let index = self.apps.len();
                self.apps.push(App {
                    pid,
                    asn: FIRST_ASN + index as u64,
                    session,
                    info: Dictionary::create(),
                });
                index
            }
            None => return None,
        };
        let app = &mut self.apps[index];
        app.session = session;
        merge_info(app.info.dictionary(), message);
        let info = app.info.dictionary();
        if !info.has_string(c"ApplicationType") || info.is_string(c"ApplicationType", c"Foreground")
        {
            self.set_front(index);
        }
        Some(index)
    }

    fn handle(&mut self, peer: Connection<'_>, message: Dictionary<'_>, context: Raw) {
        let pid = peer.pid();
        let session = message.int(c"session");
        let command = message.value(c"command").map(|_| message.int(c"command"));
        tracing::debug!(pid, cmd = ?command, session, "rx");
        if tracing::enabled!(tracing::Level::TRACE) {
            tracing::trace!(pid, cmd = ?command, msg = %message.description(), "rx.msg");
        }
        let Some(reply_owner) = message.reply() else {
            return;
        };
        let reply = reply_owner.dictionary();
        match command {
            None if message.value(c"darling-op").is_some() => {
                let mut error = 0;
                if message.is_string(c"darling-op", c"aqua-set-front") {
                    if let Some(index) = self.app_by_pid(pid) {
                        self.set_front(index);
                    } else {
                        error = ESRCH;
                    }
                    tracing::info!(pid, front = ?self.front, err = error, "tx aqua-set-front");
                }
                reply.set_int(c"err", error);
            }
            Some(command::SETUP_CONNECTION) => {
                reply.set_uint(c"serverversion", SERVER_VERSION);
                reply.set_bool(c"reconnectclient", false);
            }
            Some(command::COPY_SHARED_MEMORY_PAGE) => {
                reply.set_bool(c"success", false);
            }
            Some(command::COPY_FRONT_APPLICATION) => {
                reply.set_bool(c"success", self.front.is_some());
                if let Some(front) = self.front {
                    reply.set_uint(c"asn", front);
                }
            }
            Some(command::COPY_APPLICATION_INFORMATION) => {
                let index = self.resolve(message.uint(c"asn"), pid);
                self.app_info(index, reply, true);
                if index.is_some() {
                    reply.set_bool(c"cacheable", false);
                }
            }
            Some(command::MODIFY_NOTIFICATIONS) => {
                reply.set_bool(c"success", true);
                self.register(pid, session, message, context);
            }
            Some(command::APPLICATION_CHECK_IN) => {
                let index = self.check_in(pid, session, message);
                self.app_info(index, reply, true);
            }
            Some(command::COPY_CHECKED_IN_INFORMATION) => {
                self.app_info(self.app_by_pid(pid), reply, true)
            }
            Some(command::SET_APPLICATION_INFORMATION) => {
                let index = self.resolve(message.uint(c"asn"), pid);
                if let Some(index) = index {
                    merge_info(self.apps[index].info.dictionary(), message);
                }
                self.app_info(index, reply, message.boolean(c"returncurrent"));
            }
            // Seen but unimplemented: 200 `_LSCopyMetaApplicationInformation`, 320
            // `_LSCopyApplicationArrayInFrontToBackOrder`, 370 `_LSCopyLaunchModifiers`, 450
            // `_LSSendNotification`, 520 `_LSSignalApplicationReady`.
            _ => {
                tracing::debug!(
                    pid,
                    cmd = ?command,
                    msg = %message.description(),
                    "unimplemented command, replying success"
                );
                reply.set_bool(c"success", true);
            }
        }
        if tracing::enabled!(tracing::Level::TRACE) {
            tracing::trace!(pid, cmd = ?command, msg = %reply.description(), "tx.msg");
        }
        message
            .remote()
            .and_then(Connection::from_object)
            .unwrap_or(peer)
            .send(reply);
    }
}

fn merge_info(info: Dictionary<'_>, message: Dictionary<'_>) {
    if let Some(update) = message.value(c"info")
        && let Some(update) = Dictionary::from_object(update.borrow())
    {
        info.merge(update);
    }
}

// The boxed service remains alive for dispatch_main. All three callbacks are
// scheduled on its serial queue, so there is only one mutable access at a time.
#[allow(unsafe_code)]
extern "C" fn listener_event(context: Raw, _: Raw, event: Raw) {
    let Some(peer) = (unsafe { Borrowed::from_raw(event) }).and_then(Connection::from_object)
    else {
        return;
    };
    let service = unsafe { &mut *context.cast::<Service>() };
    peer.set_queue(&service.queue);
    unsafe { peer.set_handler(peer_event, context) };
    peer.resume();
}

#[allow(unsafe_code)]
extern "C" fn peer_event(context: Raw, connection: Raw, event: Raw) {
    let Some(peer) = (unsafe { Borrowed::from_raw(connection) }).and_then(Connection::from_object)
    else {
        return;
    };
    let Some(message) = (unsafe { Borrowed::from_raw(event) }).and_then(Dictionary::from_object)
    else {
        return;
    };
    unsafe { &mut *context.cast::<Service>() }.handle(peer, message, context);
}

#[allow(unsafe_code)]
extern "C" fn notification_event(context: Raw, connection: Raw, event: Raw) {
    if !unsafe { Borrowed::from_raw(event) }
        .is_some_and(|event| event.kind() == Kind::ConnectionInvalid)
    {
        return;
    }
    let service = unsafe { &mut *context.cast::<Service>() };
    if let Some(index) = service.registrations.iter().position(|reg| {
        reg.connection
            .as_ref()
            .is_some_and(|owner| owner.borrow().raw() == connection)
    }) {
        let registration = service.registrations.remove(index);
        if let Some(owner) = registration.connection {
            owner.connection().cancel();
        }
    }
}

#[allow(unsafe_code)]
pub fn run() -> ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() > 1 {
        if args.len() == 3 && args[1] == "--register" {
            tracing::info!(app = ?args[2], "--register invoked (no-op success)");
        } else {
            tracing::warn!(?args, "unexpected args, exiting");
        }
        return ExitCode::SUCCESS;
    }
    let queue = SerialQueue::new("org.aqua4darling.launchservicesd");
    let Some(listener) = Connection::listen(SERVICE, &queue) else {
        tracing::error!("xpc_connection_create_mach_service returned NULL");
        return ExitCode::FAILURE;
    };
    tracing::info!(service = %SERVICE.to_string_lossy(), "listening on Mach service");
    let service = Box::new(Service {
        queue,
        apps: Vec::new(),
        front: None,
        registrations: Vec::new(),
    });
    let context = Box::into_raw(service).cast();
    // The service and listener are process-long. The serial queue owns callback execution.
    unsafe { listener.connection().set_handler(listener_event, context) };
    listener.connection().resume();
    std::mem::forget(listener);
    a4d_sys::xpc::dispatch_forever()
}
