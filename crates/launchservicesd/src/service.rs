use a4d_sys::xpc::{Borrowed, Connection, Dictionary, Kind, Owned, Raw, SerialQueue};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const SERVICE: &std::ffi::CStr = c"com.apple.coreservices.launchservicesd";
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
            info.set_int(c"Flavor", 3);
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
                        || if asn >> 32 == 1 {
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
        if asn >> 32 == 1 {
            return self.app_by_pid(asn as i32);
        }
        let low = asn as u32;
        if asn == 0 || low == 0xffff_fffe {
            return self.app_by_pid(pid);
        }
        if matches!(low, 0xffff_ffff | 0xffff_fffd) {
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
            dict.set_double(c"when", now.as_secs() as f64 - 978_307_200.0);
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
            self.notify(old_index, 513);
            self.notify(old_index, 517);
        }
        for code in [512, 516, 514] {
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
                    asn: 0x1001 + index as u64,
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
                        error = 3;
                    }
                    tracing::info!(pid, front = ?self.front, err = error, "tx aqua-set-front");
                }
                reply.set_int(c"err", error);
            }
            Some(100) => {
                reply.set_uint(c"serverversion", 0x1090_0000);
                reply.set_bool(c"reconnectclient", false);
            }
            // Command 110 is LaunchServices' `LSSharedMemoryPage::CopyForSessionID` asking for
            // the session's shared info page (`lsinfopage`, an xpc_shmem of at least 0xe460
            // bytes, header version 0x104). Darling's libxpc stubs `xpc_shmem_create` and
            // `xpc_shmem_map`, so no page can be sent; on `success: false` the client gets no
            // page and falls back to ordinary server queries.
            Some(110) => {
                reply.set_bool(c"success", false);
            }
            Some(300) => {
                reply.set_bool(c"success", self.front.is_some());
                if let Some(front) = self.front {
                    reply.set_uint(c"asn", front);
                }
            }
            Some(360) => {
                let index = self.resolve(message.uint(c"asn"), pid);
                self.app_info(index, reply, true);
                if index.is_some() {
                    reply.set_bool(c"cacheable", false);
                }
            }
            Some(410) => {
                reply.set_bool(c"success", true);
                self.register(pid, session, message, context);
            }
            Some(500) => {
                let index = self.check_in(pid, session, message);
                self.app_info(index, reply, true);
            }
            Some(505) => self.app_info(self.app_by_pid(pid), reply, true),
            Some(510) => {
                let index = self.resolve(message.uint(c"asn"), pid);
                if let Some(index) = index {
                    merge_info(self.apps[index].info.dictionary(), message);
                }
                self.app_info(index, reply, message.boolean(c"returncurrent"));
            }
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
