/*
 * Clean-room minimal launchservicesd XPC responder for Big Sur LaunchServices
 * running inside an isolated Darling prefix overlay.
 *
 * Implements the minimal XPC protocol required by Big Sur LaunchServices
 * (_LSApplicationCheckIn / kLSXPCInitializeConnection / _LSSetApplicationInformation /
 * _LSCopyApplicationInformation / _LSCopyFrontUIApplication / LSNotificationReceiver)
 * while remaining compatible with Darling's "--register" CLI invocation and "darling-op".
 */

#include <dispatch/dispatch.h>
#include <inttypes.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <xpc/xpc.h>

#define MAX_APP_ENTRIES 64
#define LOG_DESC_MAX 512

#define LS_CMD_COPY_FRONT_UI_APP 300
#define LS_CMD_COPY_APP_INFO 360
#define LS_CMD_REGISTER_NOTIFICATION 410
#define LS_CMD_APP_CHECKIN 500
#define LS_CMD_CHECK_CHECKIN 505
#define LS_CMD_SET_APP_INFO 510
#define LS_CMD_INIT_CONNECTION 100

#define LS_EXPECTED_VERSION 0x10900000ULL

static const uuid_t kLSASNTypeUUID = {
    0xc9, 0x61, 0x72, 0xa0, 0xce, 0x74, 0x4d, 0x62,
    0xaf, 0xef, 0xec, 0xfe, 0x4d, 0x04, 0xd8, 0x27,
};

typedef struct {
    bool in_use;
    pid_t pid;
    uint64_t asn;
    int64_t session;
    xpc_object_t info;
} app_entry_t;

static FILE *g_log_fp = NULL;
static dispatch_queue_t g_queue = NULL;
static app_entry_t g_entries[MAX_APP_ENTRIES];
static uint32_t g_next_asn_lo = 0x1001;
/* Front ownership (LSFrontASN/LSMenuBarOwnerASN) is driven by app check-in
 * and by "aqua-set-front" from the Wayland activation bridge. */
static uint64_t g_front_asn = 0;

static void open_log(void) {
    if (g_log_fp) {
        return;
    }
    g_log_fp = fopen("/var/log/aqua4darling-launchservicesd.log", "a");
    if (!g_log_fp) {
        g_log_fp = fopen("/tmp/aqua4darling-launchservicesd.log", "a");
    }
    if (!g_log_fp) {
        g_log_fp = stderr;
    }
}

static void log_msg(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void log_msg(const char *fmt, ...) {
    open_log();
    time_t now = time(NULL);
    struct tm tm_now;
    char tbuf[32] = "0000-00-00 00:00:00";
    if (localtime_r(&now, &tm_now) != NULL) {
        strftime(tbuf, sizeof(tbuf), "%Y-%m-%d %H:%M:%S", &tm_now);
    }
    fprintf(g_log_fp, "%s [lsd:%d] ", tbuf, (int)getpid());
    va_list ap;
    va_start(ap, fmt);
    vfprintf(g_log_fp, fmt, ap);
    va_end(ap);
    fputc('\n', g_log_fp);
    fflush(g_log_fp);
}

static void log_bounded_xpc(const char *prefix, xpc_object_t obj) {
    if (!obj) {
        log_msg("%s <null>", prefix);
        return;
    }
    char *desc = xpc_copy_description(obj);
    if (!desc) {
        log_msg("%s <no-desc>", prefix);
        return;
    }
    size_t len = strlen(desc);
    if (len > LOG_DESC_MAX) {
        log_msg("%s %.*s... (truncated %zu bytes)", prefix, LOG_DESC_MAX, desc, len);
    } else {
        log_msg("%s %s", prefix, desc);
    }
    free(desc);
}

/*
 * Build the 3-key dictionary decoded into LSASNRef by
 * LaunchServices::_MyCFXPCCreateCFObjectFromXPCObject.
 */
static xpc_object_t make_asn_dict(uint64_t asn) {
    xpc_object_t d = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_uuid(d, "com.apple.coreservices.asn", kLSASNTypeUUID);
    xpc_dictionary_set_uint64(d, "com.apple.coreservices.asn.hi", (asn >> 32) & 0xffffffffULL);
    xpc_dictionary_set_uint64(d, "com.apple.coreservices.asn.lo", asn & 0xffffffffULL);
    return d;
}

static void merge_xpc_dict(xpc_object_t dst, xpc_object_t src) {
    if (!dst || !src || xpc_get_type(src) != XPC_TYPE_DICTIONARY) {
        return;
    }
    xpc_dictionary_apply(src, ^bool(const char *key, xpc_object_t val) {
        if (key && val) {
            xpc_dictionary_set_value(dst, key, val);
        }
        return true;
    });
}

static xpc_object_t clone_xpc_dict(xpc_object_t src) {
    xpc_object_t copy = xpc_dictionary_create(NULL, NULL, 0);
    merge_xpc_dict(copy, src);
    return copy;
}

static app_entry_t *find_entry_by_pid(pid_t pid) {
    for (size_t i = 0; i < MAX_APP_ENTRIES; ++i) {
        if (g_entries[i].in_use && g_entries[i].pid == pid) {
            return &g_entries[i];
        }
    }
    return NULL;
}

static app_entry_t *find_entry_by_asn(uint64_t asn) {
    if (asn == 0) {
        return NULL;
    }
    for (size_t i = 0; i < MAX_APP_ENTRIES; ++i) {
        if (g_entries[i].in_use && g_entries[i].asn == asn) {
            return &g_entries[i];
        }
    }
    return NULL;
}

static app_entry_t *alloc_entry(pid_t pid, int64_t session) {
    app_entry_t *existing = find_entry_by_pid(pid);
    if (existing) {
        return existing;
    }
    for (size_t i = 0; i < MAX_APP_ENTRIES; ++i) {
        if (!g_entries[i].in_use) {
            g_entries[i].in_use = true;
            g_entries[i].pid = pid;
            g_entries[i].asn = (uint64_t)(g_next_asn_lo++);
            g_entries[i].session = session;
            g_entries[i].info = xpc_dictionary_create(NULL, NULL, 0);
            return &g_entries[i];
        }
    }
    return NULL;
}

static void sync_entry_defaults(app_entry_t *e) {
    xpc_object_t asn_dict = make_asn_dict(e->asn);
    xpc_dictionary_set_value(e->info, "LSASN", asn_dict);
    xpc_release(asn_dict);

    xpc_dictionary_set_int64(e->info, "pid", (int64_t)e->pid);
    xpc_dictionary_set_int64(e->info, "originalPid", (int64_t)e->pid);
    xpc_dictionary_set_int64(e->info, "LSSessionID", e->session);
    if (!xpc_dictionary_get_string(e->info, "ApplicationType")) {
        xpc_dictionary_set_string(e->info, "ApplicationType", "Foreground");
    }
    xpc_dictionary_set_bool(e->info, "LSApplicationHasRegistered", true);
    if (!xpc_dictionary_get_value(e->info, "Flavor")) {
        xpc_dictionary_set_int64(e->info, "Flavor", 3);
    }

    uint64_t front = g_front_asn ? g_front_asn : e->asn;
    xpc_object_t front_dict = make_asn_dict(front);
    xpc_dictionary_set_value(e->info, "LSFrontASN", front_dict);
    xpc_dictionary_set_value(e->info, "LSMenuBarOwnerASN", front_dict);
    xpc_release(front_dict);
    xpc_dictionary_set_bool(e->info, "LSFrontReservationExists", false);
}

static app_entry_t *resolve_entry_for_asn_arg(uint64_t raw_asn, pid_t caller_pid) {
    if ((raw_asn >> 32) == 1ULL) {
        return find_entry_by_pid((pid_t)(raw_asn & 0xffffffffULL));
    }
    uint32_t lo = (uint32_t)(raw_asn & 0xffffffffULL);
    if (raw_asn == 0 || raw_asn == 0xfffffffeULL || raw_asn == 0xfffffffffffffffeULL || lo == 0xfffffffeU) {
        return find_entry_by_pid(caller_pid);
    }
    if (raw_asn == 0xffffffffULL || raw_asn == 0xfffffffdULL || raw_asn == 0xfffffffffffffffdULL ||
        lo == 0xffffffffU || lo == 0xfffffffdU) {
        return find_entry_by_asn(g_front_asn);
    }
    app_entry_t *by_exact = find_entry_by_asn(raw_asn);
    return by_exact ? by_exact : find_entry_by_asn((uint64_t)lo);
}

static void handle_message(xpc_connection_t peer, xpc_object_t msg) {
    pid_t pid = xpc_connection_get_pid(peer);
    int64_t cmd = -1;
    bool has_cmd = xpc_dictionary_get_value(msg, "command") != NULL;
    if (has_cmd) {
        cmd = xpc_dictionary_get_int64(msg, "command");
    }
    int64_t session = xpc_dictionary_get_int64(msg, "session");

    log_msg("rx pid=%d has_cmd=%d cmd=%" PRId64 " session=%" PRId64, (int)pid, has_cmd ? 1 : 0, cmd, session);
    log_bounded_xpc("  rx.msg:", msg);

    xpc_object_t reply = xpc_dictionary_create_reply(msg);
    if (!reply) {
        log_msg("  no reply expected (one-way message)");
        return;
    }

    if (!has_cmd && xpc_dictionary_get_value(msg, "darling-op") != NULL) {
        const char *op = xpc_dictionary_get_string(msg, "darling-op");
        if (op && !strcmp(op, "aqua-set-front")) {
            app_entry_t *e = find_entry_by_pid(pid);
            if (e) {
                g_front_asn = e->asn;
                xpc_dictionary_set_int64(reply, "err", 0);
                log_msg("  tx aqua-set-front pid=%d asn=0x%" PRIx64 " front=0x%" PRIx64, (int)pid, e->asn, g_front_asn);
            } else {
                xpc_dictionary_set_int64(reply, "err", 3);
                log_msg("  tx aqua-set-front NOT_FOUND pid=%d", (int)pid);
            }
        } else {
            xpc_dictionary_set_int64(reply, "err", 0);
            log_msg("  tx darling-op=%s err=0", op ? op : "<non-str>");
        }
    } else if (cmd == LS_CMD_INIT_CONNECTION) {
        uint64_t client_ver = xpc_dictionary_get_uint64(msg, "clientversion");
        xpc_dictionary_set_uint64(reply, "serverversion", LS_EXPECTED_VERSION);
        xpc_dictionary_set_bool(reply, "reconnectclient", false);
        log_msg("  tx init serverversion=0x%" PRIx64 " (client=0x%" PRIx64 ")", LS_EXPECTED_VERSION, client_ver);
    } else if (cmd == LS_CMD_APP_CHECKIN) {
        app_entry_t *e = alloc_entry(pid, session);
        if (!e) {
            xpc_dictionary_set_bool(reply, "success", false);
            log_msg("  tx checkin FAILED (table full)");
        } else {
            e->session = session;
            xpc_object_t in_info = xpc_dictionary_get_dictionary(msg, "info");
            merge_xpc_dict(e->info, in_info);
            const char *app_type = xpc_dictionary_get_string(e->info, "ApplicationType");
            if (!app_type || !strcmp(app_type, "Foreground")) {
                g_front_asn = e->asn;
            }
            sync_entry_defaults(e);
            xpc_object_t res = clone_xpc_dict(e->info);
            xpc_dictionary_set_bool(reply, "success", true);
            xpc_dictionary_set_value(reply, "result", res);
            xpc_release(res);
            log_msg("  tx checkin OK pid=%d asn=0x%" PRIx64 " front=0x%" PRIx64, (int)pid, e->asn, g_front_asn);
        }
    } else if (cmd == LS_CMD_CHECK_CHECKIN) {
        app_entry_t *e = find_entry_by_pid(pid);
        if (e) {
            sync_entry_defaults(e);
            xpc_object_t res = clone_xpc_dict(e->info);
            xpc_dictionary_set_bool(reply, "success", true);
            xpc_dictionary_set_value(reply, "result", res);
            xpc_release(res);
            log_msg("  tx check_checkin FOUND pid=%d asn=0x%" PRIx64, (int)pid, e->asn);
        } else {
            xpc_dictionary_set_bool(reply, "success", false);
            log_msg("  tx check_checkin NOT_FOUND pid=%d", (int)pid);
        }
    } else if (cmd == LS_CMD_SET_APP_INFO) {
        uint64_t req_asn = xpc_dictionary_get_uint64(msg, "asn");
        app_entry_t *e = resolve_entry_for_asn_arg(req_asn, pid);
        if (!e) {
            xpc_dictionary_set_bool(reply, "success", false);
            log_msg("  tx set_app_info NOT_FOUND asn=0x%" PRIx64, req_asn);
        } else {
            xpc_object_t in_info = xpc_dictionary_get_dictionary(msg, "info");
            merge_xpc_dict(e->info, in_info);
            sync_entry_defaults(e);
            xpc_dictionary_set_bool(reply, "success", true);
            if (xpc_dictionary_get_bool(msg, "returncurrent")) {
                xpc_object_t res = clone_xpc_dict(e->info);
                xpc_dictionary_set_value(reply, "result", res);
                xpc_release(res);
            }
            log_msg("  tx set_app_info OK asn=0x%" PRIx64, e->asn);
        }
    } else if (cmd == LS_CMD_COPY_APP_INFO) {
        uint64_t req_asn = xpc_dictionary_get_uint64(msg, "asn");
        app_entry_t *e = resolve_entry_for_asn_arg(req_asn, pid);
        if (e) {
            sync_entry_defaults(e);
            xpc_object_t res = clone_xpc_dict(e->info);
            xpc_dictionary_set_bool(reply, "success", true);
            xpc_dictionary_set_value(reply, "result", res);
            xpc_dictionary_set_bool(reply, "cacheable", false);
            xpc_release(res);
            log_msg("  tx copy_app_info OK req_asn=0x%" PRIx64 " -> asn=0x%" PRIx64, req_asn, e->asn);
        } else {
            xpc_dictionary_set_bool(reply, "success", false);
            log_msg("  tx copy_app_info NOT_FOUND req_asn=0x%" PRIx64, req_asn);
        }
    } else if (cmd == LS_CMD_COPY_FRONT_UI_APP) {
        if (g_front_asn != 0) {
            xpc_dictionary_set_bool(reply, "success", true);
            xpc_dictionary_set_uint64(reply, "asn", g_front_asn);
            log_msg("  tx copy_front_ui_app OK front=0x%" PRIx64, g_front_asn);
        } else {
            xpc_dictionary_set_bool(reply, "success", false);
            log_msg("  tx copy_front_ui_app NONE");
        }
    } else if (cmd == LS_CMD_REGISTER_NOTIFICATION) {
        xpc_dictionary_set_bool(reply, "success", true);
        log_msg("  tx register_notification OK");
    } else {
        xpc_dictionary_set_bool(reply, "success", true);
        log_msg("  tx UNKNOWN command cmd=%" PRId64 " -> success=true fallback", cmd);
    }

    xpc_connection_t remote = xpc_dictionary_get_remote_connection(msg);
    if (!remote) {
        remote = peer;
    }
    xpc_connection_send_message(remote, reply);
    xpc_release(reply);
}

static void handle_peer(xpc_connection_t peer) {
    pid_t pid = xpc_connection_get_pid(peer);
    log_msg("accepted peer pid=%d (%p)", (int)pid, (void *)peer);
    xpc_connection_set_target_queue(peer, g_queue);
    xpc_connection_set_event_handler(peer, ^(xpc_object_t event) {
        xpc_type_t type = xpc_get_type(event);
        if (type == XPC_TYPE_DICTIONARY) {
            handle_message(peer, event);
        } else if (type == XPC_TYPE_ERROR) {
            const char *err_str = xpc_dictionary_get_string(event, XPC_ERROR_KEY_DESCRIPTION);
            log_msg("peer pid=%d error event: %s", (int)pid, err_str ? err_str : "<unknown>");
        } else {
            log_msg("peer pid=%d unexpected event type=%p", (int)pid, (void *)type);
        }
    });
    xpc_connection_resume(peer);
}

int main(int argc, char **argv) {
    if (argc == 3 && strcmp(argv[1], "--register") == 0) {
        log_msg("--register invoked for %s (no-op success)", argv[2]);
        return 0;
    }
    if (argc >= 2) {
        log_msg("unexpected args (argc=%d, argv[1]=%s), exiting", argc, argv[1]);
        return 0;
    }

    open_log();
    log_msg("starting minimal launchservicesd XPC responder");

    g_queue = dispatch_queue_create("org.aqua4darling.launchservicesd", DISPATCH_QUEUE_SERIAL);
    xpc_connection_t listener = xpc_connection_create_mach_service(
        "com.apple.coreservices.launchservicesd",
        g_queue,
        XPC_CONNECTION_MACH_SERVICE_LISTENER
    );
    if (!listener) {
        log_msg("FATAL: xpc_connection_create_mach_service returned NULL");
        return 1;
    }

    xpc_connection_set_event_handler(listener, ^(xpc_object_t event) {
        xpc_type_t type = xpc_get_type(event);
        if (type == XPC_TYPE_CONNECTION) {
            handle_peer((xpc_connection_t)event);
        } else if (type == XPC_TYPE_ERROR) {
            const char *err_str = xpc_dictionary_get_string(event, XPC_ERROR_KEY_DESCRIPTION);
            log_msg("listener error: %s", err_str ? err_str : "<unknown>");
        } else {
            log_msg("listener unexpected event type=%p", (void *)type);
        }
    });
    xpc_connection_resume(listener);
    log_msg("listening on Mach service com.apple.coreservices.launchservicesd");

    dispatch_main();
    return 0;
}
