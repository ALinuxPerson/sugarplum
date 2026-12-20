// SugarplumProbe: Unix-socket server speaking newline-delimited JSON.
//   request : {"cmd": "...", "id": <optional, echoed>, "timeout": <seconds, default 30>, ...}
//   reply   : {"ok": true, ...result} or {"ok": false, "error": "..."}
// Requests on one connection are handled in order; different connections run concurrently.
#import "SPCommon.h"

#import <errno.h>
#import <sys/socket.h>
#import <sys/stat.h>
#import <sys/un.h>
#import <unistd.h>

NSDictionary *SPError(NSString *format, ...) {
    va_list ap;
    va_start(ap, format);
    NSString *msg = [[NSString alloc] initWithFormat:format arguments:ap];
    va_end(ap);
    return @{@"ok": @NO, @"error": msg};
}

id SPJSONSafe(id object) {
    if (!object || object == (id)kCFNull) {
        return [NSNull null];
    }
    if ([object isKindOfClass:[NSString class]]) {
        return object;
    }
    if ([object isKindOfClass:[NSNumber class]]) {
        if (CFGetTypeID((__bridge CFTypeRef)object) == CFBooleanGetTypeID()) {
            return object;
        }
        double d = [object doubleValue];
        return (isnan(d) || isinf(d)) ? [NSNull null] : object;
    }
    if ([object isKindOfClass:[NSData class]]) {
        NSData *data = object;
        NSMutableString *hex = [NSMutableString stringWithCapacity:data.length * 2];
        const uint8_t *p = data.bytes;
        for (NSUInteger i = 0; i < data.length && i < 256; ++i) {
            [hex appendFormat:@"%02x", p[i]];
        }
        return @{@"data_hex": hex, @"len": @(data.length)};
    }
    if ([object isKindOfClass:[NSArray class]]) {
        NSMutableArray *out = [NSMutableArray array];
        for (id item in object) {
            [out addObject:SPJSONSafe(item)];
        }
        return out;
    }
    if ([object isKindOfClass:[NSDictionary class]]) {
        NSMutableDictionary *out = [NSMutableDictionary dictionary];
        [object enumerateKeysAndObjectsUsingBlock:^(id k, id v, BOOL *stop) {
            out[[k isKindOfClass:[NSString class]] ? k : [k description]] = SPJSONSafe(v);
        }];
        return out;
    }
    return [object description];
}

NSString *SPJSONLine(id object) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:SPJSONSafe(object) options:0 error:NULL];
    return data ? [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] : @"{\"ok\":false,\"error\":\"json\"}";
}

@interface SPCommand : NSObject
@property(copy) SPHandler handler;
@property SPQueue queue;
@end
@implementation SPCommand
@end

@implementation SPServer {
    NSMutableDictionary<NSString *, SPCommand *> *_commands;
    int _listenFD;
    dispatch_source_t _acceptSource;
}

+ (instancetype)shared {
    static SPServer *s;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        s = [[SPServer alloc] init];
    });
    return s;
}

- (instancetype)init {
    if ((self = [super init])) {
        _commands = [NSMutableDictionary dictionary];
        _listenFD = -1;
    }
    return self;
}

- (NSArray<NSString *> *)commandNames {
    return [_commands.allKeys sortedArrayUsingSelector:@selector(compare:)];
}

- (void)registerCommand:(NSString *)name queue:(SPQueue)queue handler:(SPHandler)handler {
    SPCommand *c = [[SPCommand alloc] init];
    c.handler = handler;
    c.queue = queue;
    _commands[name] = c;
}

- (BOOL)startOnPath:(NSString *)path error:(NSString **)error {
    unlink(path.fileSystemRepresentation);
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) {
        if (error) *error = [NSString stringWithFormat:@"socket: %s", strerror(errno)];
        return NO;
    }
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    strlcpy(addr.sun_path, path.fileSystemRepresentation, sizeof(addr.sun_path));
    mode_t old = umask(0077);
    int rc = bind(fd, (struct sockaddr *)&addr, sizeof(addr));
    umask(old);
    if (rc != 0 || listen(fd, 8) != 0) {
        if (error) *error = [NSString stringWithFormat:@"bind/listen %@: %s", path, strerror(errno)];
        close(fd);
        return NO;
    }
    chmod(path.fileSystemRepresentation, 0600);
    _listenFD = fd;
    _acceptSource = dispatch_source_create(DISPATCH_SOURCE_TYPE_READ, (uintptr_t)fd, 0,
                                           dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0));
    dispatch_source_set_event_handler(_acceptSource, ^{
        int client = accept(fd, NULL, NULL);
        if (client < 0) {
            return;
        }
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            [self serveClient:client];
        });
    });
    dispatch_resume(_acceptSource);
    return YES;
}

static void writeAll(int fd, NSString *line) {
    NSData *data = [[line stringByAppendingString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding];
    const uint8_t *p = data.bytes;
    size_t left = data.length;
    while (left > 0) {
        ssize_t n = write(fd, p, left);
        if (n <= 0) {
            if (n < 0 && errno == EINTR) continue;
            return;
        }
        p += n;
        left -= (size_t)n;
    }
}

- (NSDictionary *)runRequest:(NSDictionary *)req {
    NSString *name = SPStr(req, @"cmd");
    SPCommand *cmd = name ? _commands[name] : nil;
    if (!cmd) {
        return SPError(@"unknown cmd %@ (known: %@)", name ?: @"(none)", [self.commandNames componentsJoinedByString:@" "]);
    }
    __block NSDictionary *result = nil;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    __block BOOL replied = NO;
    SPReply reply = ^(NSDictionary *r) {
        @synchronized(self) {
            if (replied) return;
            replied = YES;
            result = r;
        }
        dispatch_semaphore_signal(sem);
    };
    void (^run)(void) = ^{
        @try {
            cmd.handler(req, reply);
        } @catch (NSException *e) {
            reply(SPError(@"exception: %@ %@", e.name, e.reason));
        }
    };
    if (cmd.queue == SPQueueMain) {
        dispatch_async(dispatch_get_main_queue(), run);
    } else {
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), run);
    }
    double timeout = SPNum(req, @"timeout", 30);
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(timeout * NSEC_PER_SEC))) != 0) {
        @synchronized(self) {
            if (!replied) {
                replied = YES;
                result = SPError(@"timeout after %.0fs (is the main thread blocked?)", timeout);
            }
        }
    }
    return result;
}

- (void)serveClient:(int)fd {
    NSMutableData *pending = [NSMutableData data];
    uint8_t buf[8192];
    for (;;) {
        ssize_t n = read(fd, buf, sizeof(buf));
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        [pending appendBytes:buf length:(NSUInteger)n];
        for (;;) {
            const uint8_t *bytes = pending.bytes;
            const uint8_t *nl = memchr(bytes, '\n', pending.length);
            if (!nl) break;
            NSData *lineData = [pending subdataWithRange:NSMakeRange(0, (NSUInteger)(nl - bytes))];
            [pending replaceBytesInRange:NSMakeRange(0, (NSUInteger)(nl - bytes) + 1) withBytes:NULL length:0];
            if (lineData.length == 0) continue;
            NSError *err = nil;
            id obj = [NSJSONSerialization JSONObjectWithData:lineData options:0 error:&err];
            NSMutableDictionary *out;
            if (![obj isKindOfClass:[NSDictionary class]]) {
                out = [SPError(@"bad json: %@", err.localizedDescription ?: @"not an object") mutableCopy];
            } else {
                NSDictionary *r = [self runRequest:obj];
                out = [r mutableCopy];
                if (!out[@"ok"]) out[@"ok"] = @YES;
                if (obj[@"id"]) out[@"id"] = obj[@"id"];
            }
            writeAll(fd, SPJSONLine(out));
        }
    }
    close(fd);
}
@end
