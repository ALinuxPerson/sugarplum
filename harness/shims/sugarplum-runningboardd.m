// Isolated com.apple.runningboard XPC server for Dock launch and desktop prefixes.
// Handles handshakeWithRequest:, acquireAssertionWithDescriptor:error:,
// void_invalidateAssertionWithIdentifier:error:, async_invalidateAssertionWithIdentifier:,
// executeLaunchRequest:identifier:error:,
// void_subscribeToProcessStateChangesWithConfiguration:error:, and
// async_unsubscribeFromProcessStateChangesWithIdentifier:, and broadcasts
// async_observedProcessExitEvents:completion: when spawned children exit.
#import <Foundation/Foundation.h>
#include <bsm/libbsm.h>
#include <errno.h>
#include <fcntl.h>
#include <libproc.h>
#include <pthread.h>
#include <sys/wait.h>
#include <spawn.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include <xpc/xpc.h>

extern void xpc_connection_get_audit_token(xpc_connection_t connection, audit_token_t *token);

@interface BSAuditToken : NSObject <NSSecureCoding> {
@public
    NSData *_auditToken;
}
- (instancetype)initWithAuditTokenData:(NSData *)data;
@end

@implementation BSAuditToken

+ (BOOL)supportsSecureCoding {
    return YES;
}

- (instancetype)initWithAuditTokenData:(NSData *)data {
    self = [super init];
    if (self) {
        _auditToken = [data copy];
    }
    return self;
}

- (instancetype)initWithCoder:(NSCoder *)coder {
    self = [super init];
    if (self) {
        _auditToken = [[coder decodeObjectOfClass:[NSData class] forKey:@"_auditToken"] retain];
    }
    return self;
}

- (void)encodeWithCoder:(NSCoder *)coder {
    if (_auditToken) {
        [coder encodeObject:_auditToken forKey:@"_auditToken"];
    }
}

- (void)dealloc {
    [_auditToken release];
    [super dealloc];
}

@end

static int64_t g_next_index = 0;
static int64_t g_acquire_count = 0;

typedef struct {
    xpc_connection_t conn;
    pid_t peer_pid;
    int64_t identifier;
    int64_t events;
} monitor_sub_t;

static pthread_mutex_t g_monitors_lock = PTHREAD_MUTEX_INITIALIZER;
static monitor_sub_t *g_monitors = NULL;
static size_t g_monitors_count = 0;
static size_t g_monitors_cap = 0;

static xpc_object_t archive_object_into_dict(xpc_object_t parent, id obj) {
    int64_t idx = __atomic_add_fetch(&g_next_index, 1, __ATOMIC_RELAXED);
    NSString *key = [NSString stringWithFormat:@"%lld", (long long)idx];
    NSKeyedArchiver *archiver = [[NSKeyedArchiver alloc] initRequiringSecureCoding:YES];
    [archiver encodeObject:obj forKey:key];
    [archiver finishEncoding];
    NSData *data = [archiver encodedData];
    xpc_dictionary_set_data(parent, "bsx_archive", data.bytes, data.length);
    [archiver release];

    xpc_object_t ref = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(ref, "bsx_index", key.UTF8String);
    return ref;
}

static void archive_error_reply(xpc_object_t reply, const char *domain, NSInteger code, const char *reason) {
    @autoreleasepool {
        NSString *nsDomain = domain ? [NSString stringWithUTF8String:domain] : @"RBSServiceErrorDomain";
        NSString *nsReason = reason ? [NSString stringWithUTF8String:reason] : @"Unknown error";
        NSDictionary *userInfo = @{NSLocalizedFailureReasonErrorKey: nsReason};
        NSError *err = [NSError errorWithDomain:nsDomain code:code userInfo:userInfo];
        xpc_object_t ref = archive_object_into_dict(reply, err);
        xpc_dictionary_set_value(reply, "__RBSXPCError__", ref);
        xpc_release(ref);
    }
}

static xpc_object_t create_process_handle(pid_t pid, uid_t uid, gid_t gid,
                                          xpc_object_t req_identity,
                                          const char *bundle_id,
                                          const char *bundle_path,
                                          const char *exec_path) {
    xpc_object_t coded = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_uint64(coded, "_pid", (uint64_t)pid);

    bool copied_identity = false;
    if (req_identity && xpc_get_type(req_identity) == XPC_TYPE_DICTIONARY
        && !xpc_dictionary_get_value(req_identity, "bsx_index")) {
        xpc_object_t copy = xpc_copy(req_identity);
        if (copy) {
            xpc_dictionary_set_value(coded, "_identity", copy);
            xpc_release(copy);
            copied_identity = true;
        }
    }
    if (!copied_identity) {
        char procname[64] = {0};
        proc_name(pid, procname, sizeof(procname));
        char desc[160];
        snprintf(desc, sizeof(desc), "anon<%s>(%u)", procname, (unsigned)uid);

        xpc_object_t ident = xpc_dictionary_create(NULL, NULL, 0);
        xpc_dictionary_set_string(ident, "bsx_class", "RBSProcessIdentity");
        xpc_dictionary_set_int64(ident, "_pid", (int64_t)pid);
        xpc_dictionary_set_int64(ident, "_euid", (int64_t)uid);
        xpc_dictionary_set_string(ident, "_description", desc);
        xpc_dictionary_set_value(coded, "_identity", ident);
        xpc_release(ident);
    }

    if (bundle_path && bundle_path[0]) {
        xpc_dictionary_set_string(coded, "_beforeTranslocationBundlePath", bundle_path);
    }

    xpc_object_t bundle = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(bundle, "bsx_class", "RBSProcessBundle");
    if (bundle_id && bundle_id[0]) {
        xpc_dictionary_set_string(bundle, "_identifier", bundle_id);
    }
    if (bundle_path && bundle_path[0]) {
        xpc_dictionary_set_string(bundle, "_path", bundle_path);
    }
    if (exec_path && exec_path[0]) {
        xpc_dictionary_set_string(bundle, "_executablePath", exec_path);
    }
    xpc_dictionary_set_value(coded, "_bundle", bundle);
    xpc_release(bundle);

    audit_token_t token = {0};
    token.val[0] = (uint32_t)uid;
    token.val[1] = (uint32_t)uid;
    token.val[2] = (uint32_t)gid;
    token.val[3] = (uint32_t)uid;
    token.val[4] = (uint32_t)gid;
    token.val[5] = (uint32_t)pid;
    token.val[6] = 100000u;
    token.val[7] = 1u;

    @autoreleasepool {
        NSData *tokData = [NSData dataWithBytes:&token length:sizeof(token)];
        BSAuditToken *bsTok = [[[BSAuditToken alloc] initWithAuditTokenData:tokData] autorelease];
        xpc_object_t tokRef = archive_object_into_dict(coded, bsTok);
        xpc_dictionary_set_value(coded, "_bsAuditToken", tokRef);
        xpc_release(tokRef);
    }

    xpc_object_t handle = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(handle, "bsx_class", "RBSProcessHandle");
    xpc_dictionary_set_value(handle, "_codedHandle", coded);
    xpc_release(coded);
    return handle;
}

static xpc_object_t create_assertion_id(pid_t client_pid) {
    int64_t cnt = __atomic_add_fetch(&g_acquire_count, 1, __ATOMIC_RELAXED);
    xpc_object_t ident = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(ident, "bsx_class", "RBSAssertionIdentifier");
    xpc_dictionary_set_int64(ident, "clientPid", (int64_t)client_pid);
    xpc_dictionary_set_int64(ident, "serverPid", (int64_t)getpid());
    xpc_dictionary_set_int64(ident, "count", cnt);
    return ident;
}

static xpc_object_t handshake_response_create(xpc_connection_t conn) {
    audit_token_t peer_tok = {0};
    xpc_connection_get_audit_token(conn, &peer_tok);
    pid_t peer_pid = xpc_connection_get_pid(conn);
    uid_t peer_euid = xpc_connection_get_euid(conn);
    gid_t peer_egid = xpc_connection_get_egid(conn);
    uid_t auid = peer_tok.val[0];
    if ((int32_t)auid == -1 || (auid == 0 && peer_euid != 0)) {
        auid = peer_euid;
    }

    xpc_object_t resp = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(resp, "bsx_class", "RBSHandshakeResponse");
    static const char *const arr_keys[] = {"success-keys", "success-values", "fail-keys", "fail-values"};
    for (size_t i = 0; i < sizeof(arr_keys) / sizeof(arr_keys[0]); i++) {
        xpc_object_t empty = xpc_array_create(NULL, 0);
        xpc_dictionary_set_value(resp, arr_keys[i], empty);
        xpc_release(empty);
    }
    xpc_object_t handle = create_process_handle(peer_pid, auid, peer_egid, NULL, NULL, NULL, NULL);
    xpc_dictionary_set_value(resp, "_handle", handle);
    xpc_release(handle);
    return resp;
}

static id unarchive_from_containers(xpc_object_t val, xpc_object_t c0, xpc_object_t c1, xpc_object_t c2) {
    if (!val || xpc_get_type(val) != XPC_TYPE_DICTIONARY) {
        return nil;
    }
    const char *idx = xpc_dictionary_get_string(val, "bsx_index");
    if (!idx) {
        return nil;
    }
    xpc_object_t containers[] = {val, c0, c1, c2};
    for (size_t i = 0; i < sizeof(containers) / sizeof(containers[0]); i++) {
        xpc_object_t dict = containers[i];
        if (!dict || xpc_get_type(dict) != XPC_TYPE_DICTIONARY) {
            continue;
        }
        xpc_object_t arc = xpc_dictionary_get_value(dict, "bsx_archive");
        if (!arc || xpc_get_type(arc) != XPC_TYPE_DATA) {
            continue;
        }
        const void *bytes = xpc_data_get_bytes_ptr(arc);
        size_t len = xpc_data_get_length(arc);
        if (!bytes || len == 0) {
            continue;
        }
        NSData *data = [NSData dataWithBytesNoCopy:(void *)bytes length:len freeWhenDone:NO];
        NSKeyedUnarchiver *u = [[NSKeyedUnarchiver alloc] initForReadingFromData:data error:nil];
        if (!u) {
            continue;
        }
        u.requiresSecureCoding = YES;
        NSSet *classes = [NSSet setWithObjects:[NSArray class], [NSDictionary class], [NSString class], [NSNumber class], nil];
        id obj = [u decodeObjectOfClasses:classes forKey:[NSString stringWithUTF8String:idx]];
        [u finishDecoding];
        [u release];
        if (obj) {
            return obj;
        }
    }
    return nil;
}

static NSString *decode_xpc_string(xpc_object_t val, xpc_object_t c0, xpc_object_t c1, xpc_object_t c2) {
    if (!val) {
        return nil;
    }
    xpc_type_t t = xpc_get_type(val);
    if (t == XPC_TYPE_STRING) {
        const char *s = xpc_string_get_string_ptr(val);
        return s ? [NSString stringWithUTF8String:s] : nil;
    }
    if (t == XPC_TYPE_DICTIONARY) {
        id obj = unarchive_from_containers(val, c0, c1, c2);
        if ([obj isKindOfClass:[NSString class]]) {
            return (NSString *)obj;
        }
    }
    return nil;
}

static NSArray<NSString *> *decode_xpc_string_array(xpc_object_t val, xpc_object_t c0, xpc_object_t c1, xpc_object_t c2) {
    NSMutableArray<NSString *> *result = [NSMutableArray array];
    if (!val) {
        return result;
    }
    xpc_type_t t = xpc_get_type(val);
    if (t == XPC_TYPE_ARRAY) {
        size_t count = xpc_array_get_count(val);
        for (size_t i = 0; i < count; i++) {
            NSString *item = decode_xpc_string(xpc_array_get_value(val, i), c0, c1, c2);
            if (item) {
                [result addObject:item];
            }
        }
        return result;
    }
    if (t == XPC_TYPE_DICTIONARY) {
        id obj = unarchive_from_containers(val, c0, c1, c2);
        if ([obj isKindOfClass:[NSArray class]]) {
            for (id item in (NSArray *)obj) {
                if ([item isKindOfClass:[NSString class]]) {
                    [result addObject:item];
                }
            }
            return result;
        }
        xpc_object_t inner = xpc_dictionary_get_value(val, "bsx_values");
        if (inner && xpc_get_type(inner) == XPC_TYPE_ARRAY) {
            return decode_xpc_string_array(inner, c0, c1, c2);
        }
    }
    return result;
}

static NSDictionary<NSString *, NSString *> *decode_xpc_string_dict(xpc_object_t val, xpc_object_t c0, xpc_object_t c1, xpc_object_t c2) {
    NSMutableDictionary<NSString *, NSString *> *result = [NSMutableDictionary dictionary];
    if (!val || xpc_get_type(val) != XPC_TYPE_DICTIONARY) {
        return result;
    }
    id obj = unarchive_from_containers(val, c0, c1, c2);
    if ([obj isKindOfClass:[NSDictionary class]]) {
        [(NSDictionary *)obj enumerateKeysAndObjectsUsingBlock:^(id k, id v, BOOL *stop) {
            (void)stop;
            if ([k isKindOfClass:[NSString class]] && [v isKindOfClass:[NSString class]]) {
                result[k] = v;
            }
        }];
        return result;
    }
    xpc_object_t bsx_keys = xpc_dictionary_get_value(val, "bsx_keys");
    xpc_object_t bsx_vals = xpc_dictionary_get_value(val, "bsx_values");
    if (bsx_keys && bsx_vals && xpc_get_type(bsx_keys) == XPC_TYPE_ARRAY && xpc_get_type(bsx_vals) == XPC_TYPE_ARRAY) {
        size_t n = xpc_array_get_count(bsx_keys);
        size_t m = xpc_array_get_count(bsx_vals);
        for (size_t i = 0; i < n && i < m; i++) {
            NSString *k = decode_xpc_string(xpc_array_get_value(bsx_keys, i), c0, c1, c2);
            NSString *v = decode_xpc_string(xpc_array_get_value(bsx_vals, i), c0, c1, c2);
            if (k && v) {
                result[k] = v;
            }
        }
        return result;
    }
    xpc_dictionary_apply(val, ^bool(const char *key, xpc_object_t item) {
        if (strcmp(key, "bsx_class") == 0 || strcmp(key, "bsx_archive") == 0 || strcmp(key, "bsx_index") == 0) {
            return true;
        }
        NSString *v = decode_xpc_string(item, c0, c1, c2);
        if (v) {
            result[[NSString stringWithUTF8String:key]] = v;
        }
        return true;
    });
    return result;
}

static BOOL is_safe_executable_path(NSString *path) {
    if (!path.length || ![path hasPrefix:@"/"]) {
        return NO;
    }
    for (NSString *comp in [path pathComponents]) {
        if ([comp isEqualToString:@".."]) {
            return NO;
        }
    }
    const char *fsPath = path.fileSystemRepresentation;
    struct stat st;
    if (stat(fsPath, &st) != 0 || !S_ISREG(st.st_mode)) {
        return NO;
    }
    return access(fsPath, R_OK | X_OK) == 0;
}

static NSDictionary<NSString *, NSString *> *load_base_env(void) {
    NSMutableDictionary<NSString *, NSString *> *env = [NSMutableDictionary dictionary];
    NSError *err = nil;
    NSString *contents = [NSString stringWithContentsOfFile:@"/var/db/sugarplum-runningboard.env"
                                                   encoding:NSUTF8StringEncoding
                                                      error:&err];
    if (!contents) {
        fprintf(stderr, "[aqua-rbs] unable to read /var/db/sugarplum-runningboard.env: %s\n",
                err ? err.localizedDescription.UTF8String : "missing");
        return env;
    }
    for (NSString *rawLine in [contents componentsSeparatedByCharactersInSet:[NSCharacterSet newlineCharacterSet]]) {
        NSString *line = [rawLine stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceCharacterSet]];
        if (!line.length || [line hasPrefix:@"#"]) {
            continue;
        }
        NSRange eq = [line rangeOfString:@"="];
        if (eq.location == NSNotFound || eq.location == 0) {
            continue;
        }
        NSString *key = [line substringToIndex:eq.location];
        NSString *val = [line substringFromIndex:eq.location + 1];
        env[key] = val;
    }
    return env;
}

static bool get_xpc_int64(xpc_object_t dict, const char *key, int64_t *out) {
    if (!dict || xpc_get_type(dict) != XPC_TYPE_DICTIONARY) {
        return false;
    }
    xpc_object_t val = xpc_dictionary_get_value(dict, key);
    if (!val) {
        return false;
    }
    xpc_type_t t = xpc_get_type(val);
    if (t == XPC_TYPE_INT64) {
        *out = xpc_int64_get_value(val);
        return true;
    }
    if (t == XPC_TYPE_UINT64) {
        *out = (int64_t)xpc_uint64_get_value(val);
        return true;
    }
    return false;
}

static void remove_monitors_for_connection(xpc_connection_t conn) {
    pthread_mutex_lock(&g_monitors_lock);
    size_t out = 0;
    for (size_t i = 0; i < g_monitors_count; i++) {
        if (g_monitors[i].conn == conn) {
            xpc_release(g_monitors[i].conn);
        } else {
            g_monitors[out++] = g_monitors[i];
        }
    }
    g_monitors_count = out;
    pthread_mutex_unlock(&g_monitors_lock);
}

static void subscribe_monitor(xpc_connection_t conn, xpc_object_t cfg) {
    if (!cfg || xpc_get_type(cfg) != XPC_TYPE_DICTIONARY) {
        return;
    }
    int64_t identifier = 0;
    int64_t events = 0;
    (void)get_xpc_int64(cfg, "_identifier", &identifier);
    (void)get_xpc_int64(cfg, "_events", &events);
    pid_t peer_pid = xpc_connection_get_pid(conn);

    pthread_mutex_lock(&g_monitors_lock);
    bool found = false;
    for (size_t i = 0; i < g_monitors_count; i++) {
        if (g_monitors[i].conn == conn && g_monitors[i].identifier == identifier) {
            g_monitors[i].peer_pid = peer_pid;
            g_monitors[i].events = events;
            found = true;
            break;
        }
    }
    if (!found) {
        if (g_monitors_count == g_monitors_cap) {
            size_t new_cap = g_monitors_cap ? g_monitors_cap * 2 : 8;
            monitor_sub_t *grown = realloc(g_monitors, new_cap * sizeof(*grown));
            if (grown) {
                g_monitors = grown;
                g_monitors_cap = new_cap;
            }
        }
        if (g_monitors_count < g_monitors_cap) {
            g_monitors[g_monitors_count++] = (monitor_sub_t){
                .conn = (xpc_connection_t)xpc_retain(conn),
                .peer_pid = peer_pid,
                .identifier = identifier,
                .events = events,
            };
        }
    }
    pthread_mutex_unlock(&g_monitors_lock);
    fprintf(stderr, "[aqua-rbs] subscribe monitor peer=%d id=%lld events=%lld\n",
            peer_pid, (long long)identifier, (long long)events);
}

static void unsubscribe_monitor(xpc_connection_t conn, xpc_object_t msg) {
    pid_t peer_pid = xpc_connection_get_pid(conn);
    xpc_object_t arg0 = xpc_dictionary_get_value(msg, "rbs_argument_0");
    bool has_id = false;
    int64_t identifier = 0;
    if (arg0) {
        xpc_type_t t = xpc_get_type(arg0);
        if (t == XPC_TYPE_INT64) {
            identifier = xpc_int64_get_value(arg0);
            has_id = true;
        } else if (t == XPC_TYPE_UINT64) {
            identifier = (int64_t)xpc_uint64_get_value(arg0);
            has_id = true;
        } else if (t == XPC_TYPE_DICTIONARY) {
            id obj = unarchive_from_containers(arg0, msg, NULL, NULL);
            if ([obj isKindOfClass:[NSNumber class]]) {
                identifier = [(NSNumber *)obj longLongValue];
                has_id = true;
            }
        }
    }
    if (!has_id) {
        remove_monitors_for_connection(conn);
        fprintf(stderr, "[aqua-rbs] unsubscribe monitor peer=%d id=-1\n", peer_pid);
        return;
    }

    pthread_mutex_lock(&g_monitors_lock);
    size_t out = 0;
    for (size_t i = 0; i < g_monitors_count; i++) {
        if (g_monitors[i].conn == conn && g_monitors[i].identifier == identifier) {
            xpc_release(g_monitors[i].conn);
        } else {
            g_monitors[out++] = g_monitors[i];
        }
    }
    g_monitors_count = out;
    pthread_mutex_unlock(&g_monitors_lock);
    fprintf(stderr, "[aqua-rbs] unsubscribe monitor peer=%d id=%lld\n",
            peer_pid, (long long)identifier);
}

static xpc_object_t create_exit_events_message(int status, xpc_object_t exit_handle) {
    xpc_object_t exit_ctx = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(exit_ctx, "bsx_class", "RBSProcessExitContext");
    bool voluntary = WIFEXITED(status) && WEXITSTATUS(status) == 0;
    xpc_dictionary_set_int64(exit_ctx, "_type", voluntary ? 1 : 2);
    xpc_dictionary_set_int64(exit_ctx, "_legacyCode", (int64_t)status);
    if (!voluntary) {
        xpc_object_t exit_status = xpc_dictionary_create(NULL, NULL, 0);
        xpc_dictionary_set_string(exit_status, "bsx_class", "RBSProcessExitStatus");
        int64_t domain = WIFSIGNALED(status) ? 2 : 0;
        int64_t code = WIFSIGNALED(status) ? (int64_t)WTERMSIG(status) : (int64_t)WEXITSTATUS(status);
        xpc_dictionary_set_int64(exit_status, "_domain", domain);
        xpc_dictionary_set_int64(exit_status, "_code", code);
        xpc_dictionary_set_value(exit_ctx, "_status", exit_status);
        xpc_release(exit_status);
    }

    xpc_object_t exit_event = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(exit_event, "bsx_class", "RBSProcessExitEvent");
    xpc_dictionary_set_value(exit_event, "_process", exit_handle);
    xpc_dictionary_set_value(exit_event, "_context", exit_ctx);
    xpc_release(exit_ctx);

    xpc_object_t events_arr = xpc_array_create(NULL, 0);
    xpc_array_append_value(events_arr, exit_event);
    xpc_release(exit_event);

    xpc_object_t msg = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_string(msg, "rbs_selector", "async_observedProcessExitEvents:completion:");
    xpc_dictionary_set_value(msg, "rbs_argument_0", events_arr);
    xpc_release(events_arr);
    return msg;
}

static void notify_monitors_of_exit(pid_t child_pid, int status, xpc_object_t exit_handle) {
    if (!exit_handle) {
        return;
    }
    xpc_connection_t *targets = NULL;
    pid_t *pids = NULL;
    size_t n_targets = 0;

    pthread_mutex_lock(&g_monitors_lock);
    if (g_monitors_count > 0) {
        targets = calloc(g_monitors_count, sizeof(*targets));
        pids = calloc(g_monitors_count, sizeof(*pids));
        if (targets && pids) {
            for (size_t i = 0; i < g_monitors_count; i++) {
                if ((g_monitors[i].events & 1) == 0) {
                    continue;
                }
                bool seen = false;
                for (size_t j = 0; j < n_targets; j++) {
                    if (targets[j] == g_monitors[i].conn) {
                        seen = true;
                        break;
                    }
                }
                if (!seen) {
                    targets[n_targets] = (xpc_connection_t)xpc_retain(g_monitors[i].conn);
                    pids[n_targets] = g_monitors[i].peer_pid;
                    n_targets++;
                }
            }
        }
    }
    pthread_mutex_unlock(&g_monitors_lock);

    for (size_t i = 0; i < n_targets; i++) {
        xpc_object_t msg = create_exit_events_message(status, exit_handle);
        if (msg) {
            xpc_connection_send_message(targets[i], msg);
            fprintf(stderr, "[aqua-rbs] sent exit event pid=%d status=%d to peer=%d\n",
                    child_pid, status, pids[i]);
            xpc_release(msg);
        }
        xpc_release(targets[i]);
    }
    free(targets);
    free(pids);
}

static void handle_execute_launch(xpc_connection_t conn, xpc_object_t msg, xpc_object_t reply) {
    xpc_object_t req = xpc_dictionary_get_value(msg, "rbs_argument_0");
    if (!req || xpc_get_type(req) != XPC_TYPE_DICTIONARY) {
        archive_error_reply(reply, "RBSServiceErrorDomain", 500, "Missing launch request argument");
        return;
    }
    xpc_object_t ctx = xpc_dictionary_get_value(req, "_context");
    if (!ctx || xpc_get_type(ctx) != XPC_TYPE_DICTIONARY) {
        archive_error_reply(reply, "RBSServiceErrorDomain", 500, "Missing launch request context");
        return;
    }

    NSString *bundlePath = decode_xpc_string(xpc_dictionary_get_value(ctx, "_beforeTranslocationBundlePath"), ctx, req, msg);
    NSString *bundleId = decode_xpc_string(xpc_dictionary_get_value(ctx, "_bundleIdentifier"), ctx, req, msg);
    NSString *execPath = decode_xpc_string(xpc_dictionary_get_value(ctx, "__overrideExecutablePath"), ctx, req, msg);

    if (!execPath.length && bundlePath.length) {
        NSString *plistPath = [bundlePath stringByAppendingPathComponent:@"Contents/Info.plist"];
        NSDictionary *info = [NSDictionary dictionaryWithContentsOfFile:plistPath];
        NSString *cfExe = [info[@"CFBundleExecutable"] isKindOfClass:[NSString class]] ? info[@"CFBundleExecutable"] : nil;
        if (!bundleId.length && [info[@"CFBundleIdentifier"] isKindOfClass:[NSString class]]) {
            bundleId = info[@"CFBundleIdentifier"];
        }
        if (cfExe.length) {
            execPath = [[bundlePath stringByAppendingPathComponent:@"Contents/MacOS"] stringByAppendingPathComponent:cfExe];
        }
    }
    if (!bundlePath.length && execPath.length && [[execPath stringByDeletingLastPathComponent] hasSuffix:@"/Contents/MacOS"]) {
        bundlePath = [[[execPath stringByDeletingLastPathComponent] stringByDeletingLastPathComponent] stringByDeletingLastPathComponent];
    }

    NSArray<NSString *> *decodedArgs =
        decode_xpc_string_array(xpc_dictionary_get_value(ctx, "_arguments"), ctx, req, msg);
    xpc_object_t req_identity = xpc_dictionary_get_value(ctx, "_identity");
    const char *id_class = (req_identity && xpc_get_type(req_identity) == XPC_TYPE_DICTIONARY)
        ? xpc_dictionary_get_string(req_identity, "bsx_class") : NULL;
    const char *id_label = (req_identity && xpc_get_type(req_identity) == XPC_TYPE_DICTIONARY)
        ? xpc_dictionary_get_string(req_identity, "_applicationJobLabel") : NULL;
    fprintf(stderr,
            "[aqua-rbs] rx executeLaunchRequest: peer=%d exe=%s bundle=%s path=%s argc=%lu id_class=%s label=%s\n",
            xpc_connection_get_pid(conn),
            execPath ? execPath.UTF8String : "(null)",
            bundleId ? bundleId.UTF8String : "(null)",
            bundlePath ? bundlePath.UTF8String : "(null)",
            (unsigned long)decodedArgs.count,
            id_class ? id_class : "(null)",
            id_label ? id_label : "(null)");

    if (!is_safe_executable_path(execPath)) {
        fprintf(stderr, "[aqua-rbs] rejected executable path=%s bundle=%s\n",
                execPath ? execPath.UTF8String : "(null)",
                bundlePath ? bundlePath.UTF8String : "(null)");
        archive_error_reply(reply, "RBSServiceErrorDomain", 500, "Executable path is missing or not executable");
        return;
    }

    NSDictionary<NSString *, NSString *> *baseEnv = load_base_env();
    NSMutableDictionary<NSString *, NSString *> *mergedEnv = [NSMutableDictionary dictionaryWithDictionary:baseEnv];
    NSDictionary<NSString *, NSString *> *addEnv =
        decode_xpc_string_dict(xpc_dictionary_get_value(ctx, "__additionalEnvironment"), ctx, req, msg);
    [mergedEnv addEntriesFromDictionary:addEnv];

    static NSString *const kProtectedKeys[] = {
        @"DYLD_SHARED_REGION",
        @"DYLD_SHARED_CACHE_DIR",
        @"DARLING_DYLD_CACHE_PROBE_IMAGE",
        @"OBJC_DISABLE_PREOPTIMIZATION",
        @"DYLD_INSERT_LIBRARIES",
        @"SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK",
        @"SUGARPLUM_SKYLIGHT_EVENT_PATH",
        @"SUGARPLUM_SKYLIGHT_SEND_OPEN_APPLICATION",
        @"SUGARPLUM_SKYLIGHT_LOG_FILE",
        @"STUB_VERBOSE",
        @"SUGARPLUM_SKYLIGHT_STUB_VERBOSE",
        @"HOME",
        @"USER",
        @"LOGNAME",
    };
    for (size_t i = 0; i < sizeof(kProtectedKeys) / sizeof(kProtectedKeys[0]); i++) {
        NSString *val = baseEnv[kProtectedKeys[i]];
        if (val) {
            mergedEnv[kProtectedKeys[i]] = val;
        }
    }

    NSString *childLogPath = baseEnv[@"SUGARPLUM_RBS_CHILD_LOG"];
    [mergedEnv removeObjectForKey:@"DARLING_DSMOS_KEY"];
    [mergedEnv removeObjectForKey:@"SUDO_ASKPASS"];
    [mergedEnv removeObjectForKey:@"SUGARPLUM_HARNESS_THERMAL_STREAM"];
    [mergedEnv removeObjectForKey:@"SUGARPLUM_HARNESS_BACKEND"];
    [mergedEnv removeObjectForKey:@"SUGARPLUM_RBS_CHILD_LOG"];

    NSArray<NSString *> *envKeys = [mergedEnv.allKeys sortedArrayUsingSelector:@selector(compare:)];
    fprintf(stderr, "[aqua-rbs] env keys=%s\n", [[envKeys componentsJoinedByString:@","] UTF8String]);

    NSMutableArray<NSString *> *argvList = [NSMutableArray arrayWithObject:execPath];
    [argvList addObjectsFromArray:decodedArgs];
    if (![argvList containsObject:@"-NSWindowHostsLayersInWindowServer"]) {
        [argvList addObject:@"-NSWindowHostsLayersInWindowServer"];
        [argvList addObject:@"NO"];
    }
    if (![argvList containsObject:@"-ApplePersistenceIgnoreState"]) {
        [argvList addObject:@"-ApplePersistenceIgnoreState"];
        [argvList addObject:@"YES"];
    }

    size_t argc = argvList.count;
    char **c_argv = calloc(argc + 1, sizeof(char *));
    for (size_t i = 0; i < argc; i++) {
        c_argv[i] = strdup(argvList[i].UTF8String);
    }

    size_t envc = mergedEnv.count;
    char **c_envp = calloc(envc + 1, sizeof(char *));
    __block size_t ei = 0;
    [mergedEnv enumerateKeysAndObjectsUsingBlock:^(NSString *k, NSString *v, BOOL *stop) {
        (void)stop;
        NSString *entry = [NSString stringWithFormat:@"%@=%@", k, v];
        c_envp[ei++] = strdup(entry.UTF8String);
    }];

    posix_spawn_file_actions_t actions;
    posix_spawn_file_actions_init(&actions);
    posix_spawn_file_actions_addopen(&actions, STDIN_FILENO, "/dev/null", O_RDONLY, 0);
    if (childLogPath.length) {
        posix_spawn_file_actions_addopen(&actions, STDOUT_FILENO, childLogPath.fileSystemRepresentation,
                                         O_WRONLY | O_CREAT | O_APPEND, 0600);
        posix_spawn_file_actions_adddup2(&actions, STDOUT_FILENO, STDERR_FILENO);
    }

    pid_t child_pid = -1;
    int spawn_err = posix_spawn(&child_pid, execPath.fileSystemRepresentation, &actions, NULL, c_argv, c_envp);
    posix_spawn_file_actions_destroy(&actions);

    for (size_t i = 0; i < argc; i++) free(c_argv[i]);
    free(c_argv);
    for (size_t i = 0; i < envc; i++) free(c_envp[i]);
    free(c_envp);

    if (spawn_err != 0 || child_pid <= 0) {
        const char *msg_err = strerror(spawn_err);
        fprintf(stderr, "[aqua-rbs] posix_spawn failed exe=%s err=%d (%s)\n",
                execPath.UTF8String, spawn_err, msg_err);
        archive_error_reply(reply, "RBSLaunchErrorDomain", spawn_err, msg_err);
        return;
    }

    uid_t peer_uid = xpc_connection_get_euid(conn);
    gid_t peer_gid = xpc_connection_get_egid(conn);
    xpc_object_t handle = create_process_handle(
        child_pid, peer_uid, peer_gid, req_identity,
        bundleId ? bundleId.UTF8String : NULL,
        bundlePath ? bundlePath.UTF8String : NULL,
        execPath.UTF8String);
    xpc_dictionary_set_value(reply, "return-value", handle);
    xpc_release(handle);

    xpc_object_t exit_handle = create_process_handle(
        child_pid, peer_uid, peer_gid, req_identity,
        bundleId ? bundleId.UTF8String : NULL,
        bundlePath ? bundlePath.UTF8String : NULL,
        execPath.UTF8String);
    void *raw_exit_handle = (void *)exit_handle;

    // Collect this launch without blocking the XPC connection or consuming
    // another request's exit status. Keep the result in the session evidence.
    dispatch_async(dispatch_get_global_queue(DISPATCH_QUEUE_PRIORITY_DEFAULT, 0), ^{
        int status = 0;
        pid_t result;
        do {
            result = waitpid(child_pid, &status, 0);
        } while (result < 0 && errno == EINTR);
        if (result < 0) {
            fprintf(stderr, "[aqua-rbs] waitpid pid=%d: %s\n", child_pid, strerror(errno));
        } else {
            fprintf(stderr, "[aqua-rbs] exited pid=%d status=%d\n", child_pid, status);
            notify_monitors_of_exit(child_pid, status, (xpc_object_t)raw_exit_handle);
        }
        if (raw_exit_handle) {
            xpc_release((xpc_object_t)raw_exit_handle);
        }
    });
    fprintf(stderr, "[aqua-rbs] spawned pid=%d exe=%s bundle=%s\n",
            child_pid, execPath.UTF8String, bundleId ? bundleId.UTF8String : "(null)");

    xpc_object_t attrs = xpc_dictionary_get_value(ctx, "_attributes");
    bool has_attrs = false;
    if (attrs) {
        if (xpc_get_type(attrs) == XPC_TYPE_ARRAY) {
            has_attrs = xpc_array_get_count(attrs) > 0;
        } else {
            has_attrs = true;
        }
    }
    if (has_attrs) {
        xpc_object_t assert_id = create_assertion_id(xpc_connection_get_pid(conn));
        xpc_dictionary_set_value(reply, "assertion-identifier", assert_id);
        xpc_release(assert_id);
    }
}

static void handle_message(xpc_connection_t conn, xpc_object_t msg) {
    xpc_type_t t = xpc_get_type(msg);
    if (t == XPC_TYPE_ERROR) {
        remove_monitors_for_connection(conn);
        return;
    }
    if (t != XPC_TYPE_DICTIONARY) {
        return;
    }

    const char *sel = xpc_dictionary_get_string(msg, "rbs_selector");
    xpc_object_t reply = xpc_dictionary_create_reply(msg);
    if (!sel) {
        if (reply) {
            xpc_release(reply);
            xpc_connection_cancel(conn);
        }
        return;
    }

    @autoreleasepool {
        if (strcmp(sel, "handshakeWithRequest:") == 0) {
            if (!reply) {
                return;
            }
            fprintf(stderr, "[aqua-rbs] handshakeWithRequest: from pid=%d\n", xpc_connection_get_pid(conn));
            xpc_object_t resp = handshake_response_create(conn);
            if (resp) {
                xpc_dictionary_set_value(reply, "return-value", resp);
                xpc_release(resp);
            }
        } else if (strcmp(sel, "acquireAssertionWithDescriptor:error:") == 0) {
            if (!reply) {
                return;
            }
            xpc_object_t arg0 = xpc_dictionary_get_value(msg, "rbs_argument_0");
            if (!arg0 || xpc_get_type(arg0) != XPC_TYPE_DICTIONARY) {
                archive_error_reply(reply, "RBSAssertionErrorDomain", 2, "Cannot acquire an assertion with no attributes");
            } else {
                xpc_object_t assert_id = create_assertion_id(xpc_connection_get_pid(conn));
                xpc_dictionary_set_value(reply, "return-value", assert_id);
                xpc_release(assert_id);
            }
        } else if (strcmp(sel, "void_invalidateAssertionWithIdentifier:error:") == 0) {
            if (!reply) {
                return;
            }
            fprintf(stderr, "[aqua-rbs] void_invalidateAssertionWithIdentifier:error: from pid=%d\n",
                    xpc_connection_get_pid(conn));
        } else if (strcmp(sel, "async_invalidateAssertionWithIdentifier:") == 0) {
            // Fire-and-forget assertion invalidation from launchservicesd; assertions are stateless here.
        } else if (strcmp(sel, "executeLaunchRequest:identifier:error:") == 0) {
            if (!reply) {
                return;
            }
            handle_execute_launch(conn, msg, reply);
        } else if (strcmp(sel, "void_subscribeToProcessStateChangesWithConfiguration:error:") == 0) {
            subscribe_monitor(conn, xpc_dictionary_get_value(msg, "rbs_argument_0"));
        } else if (strcmp(sel, "async_unsubscribeFromProcessStateChangesWithIdentifier:") == 0) {
            unsubscribe_monitor(conn, msg);
        } else {
            fprintf(stderr, "[aqua-rbs] unimplemented selector=%s from pid=%d\n",
                    sel, xpc_connection_get_pid(conn));
            if (reply) {
                archive_error_reply(reply, "RBSServiceErrorDomain", 501, "The server has no implementation for this message");
            }
        }
    }

    if (reply) {
        xpc_connection_send_message(conn, reply);
        xpc_release(reply);
    }
}

int main(void) {
    fprintf(stderr, "[aqua-rbs] starting com.apple.runningboard pid=%d uid=%d\n", getpid(), geteuid());

    dispatch_queue_t q = dispatch_queue_create("org.darlinghq.runningboardd.connections", DISPATCH_QUEUE_CONCURRENT);
    xpc_connection_t listener = xpc_connection_create_mach_service(
        "com.apple.runningboard", q, XPC_CONNECTION_MACH_SERVICE_LISTENER);
    if (!listener) {
        fprintf(stderr, "[aqua-rbs] failed to create mach service listener\n");
        return 1;
    }
    xpc_connection_set_event_handler(listener, ^(xpc_object_t peer) {
        if (xpc_get_type(peer) != XPC_TYPE_CONNECTION) {
            return;
        }
        xpc_connection_t client = (xpc_connection_t)peer;
        xpc_connection_set_target_queue(client, q);
        xpc_connection_set_event_handler(client, ^(xpc_object_t event) {
            handle_message(client, event);
        });
        xpc_connection_resume(client);
    });
    xpc_connection_resume(listener);
    dispatch_main();
    return 0;
}
