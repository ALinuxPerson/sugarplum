#include <CoreFoundation/CoreFoundation.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include "skylight_events.h"
#include "skylight_log.h"
#include "wayland_appkit.h"

#define AQUA_OP_CREATE  1U
#define AQUA_OP_SHAPE   2U
#define AQUA_OP_MOVE    3U
#define AQUA_OP_ORDER   4U
#define AQUA_OP_TITLE   5U
#define AQUA_OP_FLUSH   6U
#define AQUA_OP_RELEASE 7U

static long skylight_compat_stub(const char *name) {
    if (getenv("STUB_VERBOSE")) {
        SL_LOG_INFO("STUB: %s called\n", name);
    }
    return 0;
}

#define DEFINE_SKYLIGHT_STUB(name) \
    long name(void) { return skylight_compat_stub(#name); }

DEFINE_SKYLIGHT_STUB(SLSCoordinatedLocalNotificationCenter)
DEFINE_SKYLIGHT_STUB(SLSCopyCoordinatedDistributedNotificationFencePort)
DEFINE_SKYLIGHT_STUB(SLSCopySystemStatusBarMetrics)
DEFINE_SKYLIGHT_STUB(SLSDisplayGetCurrentVBLDeltaInNanoseconds)
DEFINE_SKYLIGHT_STUB(SLSDisplayGetPreferHDR10)
DEFINE_SKYLIGHT_STUB(SLSDisplayGetPriorVBLTimeInNanoseconds)
DEFINE_SKYLIGHT_STUB(SLSHWCaptureWindowListInRectWithSeed)
DEFINE_SKYLIGHT_STUB(SLSSpaceClientDrivenMoveSpacersToPointFenced)
DEFINE_SKYLIGHT_STUB(SLSTileSpaceMoveSpacersForSizeFenced)
DEFINE_SKYLIGHT_STUB(SLSTransactionSystemStatusBarRegisterReplicantWindow)
DEFINE_SKYLIGHT_STUB(SLSTransactionSystemStatusBarRegisterSortedWindow)
DEFINE_SKYLIGHT_STUB(SLSTransactionSystemStatusBarSetSelectedContentFrame)
DEFINE_SKYLIGHT_STUB(SLSTransactionSystemStatusBarUnregisterWindow)

const uint32_t kSLSCaptureDisablePrompting = 0x10000U;
const uint32_t kSLSCaptureIgnoreTCCPermissions = 0x20000U;
const uint32_t kSLSHIDEventTypeDirectTouch = 0x3bU;
const uint32_t kSLSSpaceAbsoluteLevelScreenLock = 0x12cU;

#define DEFINE_SKYLIGHT_CFSTR(name) \
    const CFStringRef name = CFSTR(#name);

DEFINE_SKYLIGHT_CFSTR(SLWindowContextShouldUseCA)
DEFINE_SKYLIGHT_CFSTR(kSLMenuBarIsRevealedKey)
DEFINE_SKYLIGHT_CFSTR(kSLMenuBarRevealDurationKey)
DEFINE_SKYLIGHT_CFSTR(kSLMenuBarTitleMaterialTintColorKey)
DEFINE_SKYLIGHT_CFSTR(kSLSBuiltInDevicesKey)
DEFINE_SKYLIGHT_CFSTR(kSLSCoordinatedScreenTimeSuppressedNotificationName)
DEFINE_SKYLIGHT_CFSTR(kSLSCoordinatedSystemStatusBarMetricsChangedNotificationName)
DEFINE_SKYLIGHT_CFSTR(kSLSDeviceDictionariesKey)
DEFINE_SKYLIGHT_CFSTR(kSLSGestureScrollDeviceTypeKey)
DEFINE_SKYLIGHT_CFSTR(kSLSGestureScrollDevicesKey)
DEFINE_SKYLIGHT_CFSTR(kSLSMenuBarHasHiddenUserspaceBarKey)
DEFINE_SKYLIGHT_CFSTR(kSLSMenuBarIncreasedContrast)
DEFINE_SKYLIGHT_CFSTR(kSLSMenuBarRTLKey)
DEFINE_SKYLIGHT_CFSTR(kSLSMenuBarReduceTransparency)
DEFINE_SKYLIGHT_CFSTR(kSLSMouseDevicesKey)
DEFINE_SKYLIGHT_CFSTR(kSLSScreenTimeSuppressAnimationDurationKey)
DEFINE_SKYLIGHT_CFSTR(kSLSScreenTimeSuppressStateKey)
DEFINE_SKYLIGHT_CFSTR(kSLSTrackpadDevicesKey)
DEFINE_SKYLIGHT_CFSTR(kSLWindowInnerRimDensity)
DEFINE_SKYLIGHT_CFSTR(kSLWindowInnerRimRadius)
DEFINE_SKYLIGHT_CFSTR(kSLWindowInnerRimStyleWhite)
DEFINE_SKYLIGHT_CFSTR(kSLWindowRimRadius)
DEFINE_SKYLIGHT_CFSTR(kSLWindowRimStyleWhite)

typedef struct {
    double x;
    double y;
} SLPoint;

typedef struct {
    double width;
    double height;
} SLSize;

typedef struct {
    SLPoint origin;
    SLSize size;
} SLRect;

typedef struct {
    int width;
    int height;
    int initialized;
} SLVirtualDisplayState;

static pthread_mutex_t g_sl_lock = PTHREAD_MUTEX_INITIALIZER;
#ifndef AQUA_RUST_SKYLIGHT
static pthread_mutex_t g_ipc_lock = PTHREAD_MUTEX_INITIALIZER;
static int g_ipc_fd = -1;
static int g_ipc_warned = 0;
#endif
static SLVirtualDisplayState g_display = {.width = 1280, .height = 800, .initialized = 0};
static CFMachPortRef g_ws_mach_port = NULL;
static SLPoint g_pointer;
static void sl_handle_input(AquaIpcMsg input);
#ifdef AQUA_RUST_SKYLIGHT
extern uint32_t SLSMainConnectionID(void);
extern _Bool a4d_skylight_backing_path(uint32_t pid, uint32_t wid, char *result, size_t capacity);
extern void a4d_skylight_send(AquaIpcMsg input, void (*on_input)(AquaIpcMsg),
                              void (*open_application)(void));
#else
static int g_open_application_scheduled;
static void *sl_ipc_read(void *arg);
#endif

__attribute__((visibility("hidden"))) double sl_display_height(void) {
    return (double)g_display.height;
}

static int sl_native_event_path(void) {
    static int mode = -1;
    if (mode < 0) {
        const char *env = getenv("AQUA_EVENT_PATH");
        mode = !(env && !strcmp(env, "direct"));
        SL_LOG_INFO("[skylight] event path=%s\n", mode ? "native" : "direct");
    }
    return mode;
}

typedef struct {
    uint32_t wid;
    int in_use;
    SLRect bounds;
    int mapped;
    double resolution;
    uint64_t tags[2];
    char title[256];
    uint8_t *pixels;
    size_t stride;
    int buf_w;
    int buf_h;
    void *cg_ctx;
    int32_t backing_type;
    int32_t level;
    uint8_t opaque;
    void *ca_context;
    int shm_fd;
    size_t shm_size;
    char shm_path[128];
    uint32_t flush_seq;
} SLWindowEntry;

#ifndef AQUA_RUST_SKYLIGHT
static const char *sl_ipc_socket_path(void) {
    const char *env_p = getenv("AQUA_WINDOWSERVER_SOCK");
    if (env_p && env_p[0] != '\0') {
        return env_p;
    }
    return "/Volumes/SystemRoot/tmp/aqua-windowserver.sock";
}
#endif

static void sl_ipc_send(uint32_t op, uint32_t wid, int32_t x, int32_t y,
                        uint32_t w, uint32_t h, int32_t arg0, uint32_t seq,
                        const char *text) {
    AquaIpcMsg msg;
    memset(&msg, 0, sizeof(msg));
    msg.magic = AQUA_IPC_MAGIC;
    msg.op = op;
    msg.wid = wid;
    msg.pid = (uint32_t)getpid();
    msg.x = x;
    msg.y = y;
    msg.w = w;
    msg.h = h;
    msg.arg0 = arg0;
    msg.seq = seq;
    if (text && text[0] != '\0') {
        snprintf(msg.text, sizeof(msg.text), "%s", text);
    }

#ifdef AQUA_RUST_SKYLIGHT
    a4d_skylight_send(msg, sl_handle_input, aqua_appkit_open_application);
#else
    pthread_mutex_lock(&g_ipc_lock);
    if (g_ipc_fd < 0) {
        const char *sock_path = sl_ipc_socket_path();
        int fd = socket(AF_UNIX, SOCK_STREAM, 0);
        if (fd >= 0) {
#ifdef SO_NOSIGPIPE
            int one = 1;
            setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one));
#endif
            struct sockaddr_un addr;
            memset(&addr, 0, sizeof(addr));
            addr.sun_family = AF_UNIX;
            if (strlen(sock_path) < sizeof(addr.sun_path)) {
                snprintf(addr.sun_path, sizeof(addr.sun_path), "%s", sock_path);
                if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) == 0) {
                    g_ipc_fd = fd;
                    g_ipc_warned = 0;
                    int reader_fd = dup(fd);
                    pthread_t reader;
                    if (reader_fd >= 0) {
                        if (pthread_create(&reader, NULL, sl_ipc_read,
                                           (void *)(intptr_t)reader_fd) == 0) {
                            pthread_detach(reader);
                        } else {
                            close(reader_fd);
                        }
                    }
                    const char *send_open = getenv("AQUA_SEND_OPEN_APPLICATION");
                    if (!g_open_application_scheduled && send_open && strcmp(send_open, "1") == 0) {
                        g_open_application_scheduled = 1;
                        aqua_appkit_open_application();
                    }
                    SL_LOG_INFO("[skylight] connected to aqua-windowserver socket %s fd=%d\n",
                            sock_path, fd);
                } else {
                    if (!g_ipc_warned) {
                        g_ipc_warned = 1;
                        SL_LOG_WARN("[skylight] aqua-windowserver connect(%s) deferred: errno=%d (%s)\n",
                                sock_path, errno, strerror(errno));
                    }
                    close(fd);
                }
            } else {
                close(fd);
            }
        }
    }
    if (g_ipc_fd >= 0) {
        const uint8_t *p = (const uint8_t *)&msg;
        size_t rem = sizeof(msg);
        while (rem > 0U) {
            ssize_t n = send(g_ipc_fd, p, rem, 0);
            if (n <= 0) {
                if (n < 0 && errno == EINTR) {
                    continue;
                }
                shutdown(g_ipc_fd, SHUT_RDWR);
                close(g_ipc_fd);
                g_ipc_fd = -1;
                break;
            }
            p += (size_t)n;
            rem -= (size_t)n;
        }
    }
    pthread_mutex_unlock(&g_ipc_lock);
#endif
}

#define SL_MAX_WINDOWS 64
static SLWindowEntry g_windows[SL_MAX_WINDOWS];
static uint32_t g_next_wid = 100U;

static void skylight_ensure_display_locked(void) {
    if (g_display.initialized) {
        return;
    }
    g_display.initialized = 1;
    setvbuf(stdout, NULL, _IONBF, 0);
    SL_LOG_INFO("[skylight] virtual display backend initialized %dx%d (awaiting aqua-windowserver IPC)\n",
            g_display.width, g_display.height);
}

static void skylight_ensure_display(void) {
    pthread_mutex_lock(&g_sl_lock);
    skylight_ensure_display_locked();
    pthread_mutex_unlock(&g_sl_lock);
}

#ifdef AQUA_RUST_SKYLIGHT
__attribute__((visibility("hidden"))) void a4d_skylight_init_display(void) {
    skylight_ensure_display();
}
#else
uint32_t SLSMainConnectionID(void) {
    skylight_ensure_display();
    return 0x10001U;
}

uint32_t _SLSDefaultConnection(void) {
    skylight_ensure_display();
    return 0x10001U;
}

int32_t SLSServerIsConnected(void) {
    skylight_ensure_display();
    return 1;
}

#endif

int32_t SLSGetDenyWindowServerConnections(void) {
    return 0;
}

int32_t SLSServerMightHaveAcceleration(void) {
    return 0;
}

CFDictionaryRef SLSessionCopyCurrentDictionary(void) {
    skylight_ensure_display();
    CFMutableDictionaryRef dict = CFDictionaryCreateMutable(
        kCFAllocatorDefault, 0, &kCFTypeDictionaryKeyCallBacks,
        &kCFTypeDictionaryValueCallBacks);
    if (!dict) {
        return NULL;
    }
    uint32_t uid = (uint32_t)getuid();
    uint32_t cset = 0U;
    CFNumberRef uid_num = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &uid);
    CFNumberRef cset_num = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &cset);
    CFDictionarySetValue(dict, CFSTR("kCGSSessionOnConsoleKey"), kCFBooleanTrue);
    CFDictionarySetValue(dict, CFSTR("kCGSessionLoginDoneKey"), kCFBooleanTrue);
    CFDictionarySetValue(dict, CFSTR("kCGSSessionLoginDoneKey"), kCFBooleanTrue);
    if (uid_num) {
        CFDictionarySetValue(dict, CFSTR("kCGSSessionUserIDKey"), uid_num);
        CFRelease(uid_num);
    }
    if (cset_num) {
        CFDictionarySetValue(dict, CFSTR("kCGSSessionConsoleSetKey"), cset_num);
        CFRelease(cset_num);
    }
    return dict;
}

CFMachPortRef SLWindowServerCFMachPort(void) {
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    if (!g_ws_mach_port) {
        mach_port_t port = MACH_PORT_NULL;
        kern_return_t kr = mach_port_allocate(mach_task_self(),
                                              MACH_PORT_RIGHT_RECEIVE, &port);
        if (kr == KERN_SUCCESS && port != MACH_PORT_NULL) {
            mach_port_insert_right(mach_task_self(), port, port,
                                   MACH_MSG_TYPE_MAKE_SEND);
            Boolean should_free = false;
            g_ws_mach_port = CFMachPortCreateWithPort(
                kCFAllocatorDefault, port, NULL, NULL, &should_free);
            SL_LOG_INFO("[skylight] SLWindowServerCFMachPort port=0x%x ref=%p\n",
                    port, (void *)g_ws_mach_port);
        } else {
            SL_LOG_WARN("[skylight] mach_port_allocate failed kr=%d\n", kr);
        }
    }
    CFMachPortRef res = g_ws_mach_port;
    if (res) {
        CFRetain(res);
    }
    pthread_mutex_unlock(&g_sl_lock);
    return res;
}

#ifndef AQUA_RUST_SKYLIGHT
uint32_t SLMainDisplayID(void) {
    skylight_ensure_display();
    return 1U;
}

uint32_t SLSMainDisplayID(void) {
    skylight_ensure_display();
    return 1U;
}

uint32_t SLSDisplayChangedSeed(void) {
    return 1U;
}

uint32_t SLSGetNumberOfDisplays(void) {
    skylight_ensure_display();
    return 1U;
}

int32_t SLSGetActiveDisplayList(uint32_t maxDisplays, uint32_t *activeDisplays,
                                uint32_t *displayCount) {
    skylight_ensure_display();
    if (activeDisplays && maxDisplays > 0U) {
        activeDisplays[0] = 1U;
    }
    if (displayCount) {
        *displayCount = 1U;
    }
    return 0;
}

int32_t SLSGetOnlineDisplayList(uint32_t maxDisplays, uint32_t *onlineDisplays,
                                uint32_t *displayCount) {
    return SLSGetActiveDisplayList(maxDisplays, onlineDisplays, displayCount);
}

int32_t SLGetDisplaysWithRect(SLRect rect, uint32_t maxDisplays,
                              uint32_t *displays,
                              uint32_t *matchingDisplayCount) {
    (void)rect;
    return SLSGetActiveDisplayList(maxDisplays, displays, matchingDisplayCount);
}

int32_t SLSGetDisplayBounds(uint32_t display, SLRect *rect) {
    (void)display;
    skylight_ensure_display();
    if (rect) {
        pthread_mutex_lock(&g_sl_lock);
        rect->origin.x = 0.0;
        rect->origin.y = 0.0;
        rect->size.width = (double)g_display.width;
        rect->size.height = (double)g_display.height;
        pthread_mutex_unlock(&g_sl_lock);
    }
    return 0;
}

SLRect SLDisplayBounds(uint32_t display) {
    SLRect r;
    memset(&r, 0, sizeof(r));
    SLSGetDisplayBounds(display, &r);
    return r;
}

int32_t SLSGetDockRectWithOrientation(uint32_t cid, SLRect *rect,
                                      int32_t *orientation, int32_t *reason) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    if (rect) {
        rect->origin.x = 0.0;
        rect->origin.y = (double)g_display.height;
        rect->size.width = (double)g_display.width;
        rect->size.height = 0.0;
    }
    pthread_mutex_unlock(&g_sl_lock);
    if (orientation) {
        *orientation = 2;
    }
    if (reason) {
        *reason = 0;
    }
    return 0;
}

int32_t SLSGetCurrentDisplayMode(uint32_t display, int32_t *modeNum) {
    (void)display;
    skylight_ensure_display();
    if (modeNum) {
        *modeNum = 0;
    }
    return 0;
}

static void sl_write_u32(uint8_t *dst, size_t off, uint32_t val) {
    memcpy(dst + off, &val, sizeof(val));
}

int32_t SLSGetDisplayModeDescriptionOfLength(uint32_t display, int32_t modeIndex,
                                             void *desc, uint32_t length) {
    (void)display;
    (void)modeIndex;
    skylight_ensure_display();
    if (!desc) {
        return 1000;
    }
    uint8_t buf[0xd4];
    memset(buf, 0, sizeof(buf));
    pthread_mutex_lock(&g_sl_lock);
    uint32_t w = (uint32_t)g_display.width;
    uint32_t h = (uint32_t)g_display.height;
    pthread_mutex_unlock(&g_sl_lock);

    sl_write_u32(buf, 0x00, 0U);
    sl_write_u32(buf, 0x04, 0x7U);
    sl_write_u32(buf, 0x08, w);
    sl_write_u32(buf, 0x0c, h);
    sl_write_u32(buf, 0x10, 4U);
    sl_write_u32(buf, 0x14, w * 4U);
    sl_write_u32(buf, 0x18, 32U);
    sl_write_u32(buf, 0x1c, 8U);
    sl_write_u32(buf, 0x20, 3U);
    sl_write_u32(buf, 0x24, 60U);
    sl_write_u32(buf, 0x28, w);
    sl_write_u32(buf, 0x2c, h);
    memcpy(buf + 0x30, "--------RRRRRRRRGGGGGGGGBBBBBBBB", 33);
    sl_write_u32(buf, 0xb4, 1U);
    sl_write_u32(buf, 0xb8, 0xd4U);
    sl_write_u32(buf, 0xbc, (60U << 16));
    sl_write_u32(buf, 0xc8, w);
    sl_write_u32(buf, 0xcc, h);
    float density = 1.0f;
    memcpy(buf + 0xd0, &density, sizeof(density));

    uint32_t copy_len = length < (uint32_t)sizeof(buf) ? length : (uint32_t)sizeof(buf);
    uint8_t *dst = (uint8_t *)desc;
    memcpy(dst, buf, copy_len);
    if (length == 0x84U) {
        dst[0x70] = 0;
        sl_write_u32(dst, 0x74, 1U);
        sl_write_u32(dst, 0x78, 0x84U);
        sl_write_u32(dst, 0x7c, (60U << 16));
        sl_write_u32(dst, 0x80, 0U);
    }
    return 0;
}

#endif

CFArrayRef SLDisplayCopyAllDisplayModes(uint32_t display, CFDictionaryRef options) {
    (void)display;
    (void)options;
    skylight_ensure_display();
    int32_t mode_id = 0;
    CFNumberRef mode_num = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &mode_id);
    if (!mode_num) {
        return CFArrayCreate(kCFAllocatorDefault, NULL, 0, &kCFTypeArrayCallBacks);
    }
    const void *vals[1] = {mode_num};
    CFArrayRef arr = CFArrayCreate(kCFAllocatorDefault, vals, 1, &kCFTypeArrayCallBacks);
    CFRelease(mode_num);
    return arr;
}

uint32_t SLDisplayModeGetIOFlags(const void *mode) {
    (void)mode;
    return (1U << 25) | 0x7U;
}

size_t SLDisplayModeGetPixelsWide(const void *mode) {
    (void)mode;
    skylight_ensure_display();
    return (size_t)g_display.width;
}

size_t SLDisplayModeGetPixelsHigh(const void *mode) {
    (void)mode;
    skylight_ensure_display();
    return (size_t)g_display.height;
}

float SLSDisplayGetCurrentHeadroom(uint32_t display) {
    (void)display;
    return 1.0f;
}

float SLSDisplayGetPotentialHeadroom(uint32_t display) {
    (void)display;
    return 1.0f;
}

float SLSDisplayGetReferenceHeadroom(uint32_t display) {
    (void)display;
    return 1.0f;
}

int32_t SLSCopyDisplayUUID(uint32_t display, CFUUIDRef *outUUID) {
    skylight_ensure_display();
    if (!outUUID) {
        return 1000;
    }
    CFUUIDBytes bytes = {
        0xa4, 0xda, 0x11, 0x7b, 0x20, 0x67, 0x44, 0x30,
        0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, (uint8_t)(display & 0xffU)
    };
    *outUUID = CFUUIDCreateFromUUIDBytes(kCFAllocatorDefault, bytes);
    return *outUUID ? 0 : 1000;
}

int32_t SLSGetDisplayDepth(uint32_t display, int32_t *outDepth) {
    (void)display;
    skylight_ensure_display();
    if (outDepth) {
        *outDepth = 4;
    }
    return 0;
}

static void *sl_create_srgb_colorspace(void) {
    typedef void *(*cg_cs_with_name_fn)(CFStringRef);
    typedef void *(*cg_cs_rgb_fn)(void);
    static cg_cs_with_name_fn p_with_name = NULL;
    static cg_cs_rgb_fn p_rgb = NULL;
    static int looked_up = 0;
    if (!looked_up) {
        looked_up = 1;
        p_with_name = (cg_cs_with_name_fn)dlsym(RTLD_DEFAULT, "CGColorSpaceCreateWithName");
        p_rgb = (cg_cs_rgb_fn)dlsym(RTLD_DEFAULT, "CGColorSpaceCreateDeviceRGB");
    }
    void *cs = NULL;
    if (p_with_name) {
        cs = p_with_name(CFSTR("kCGColorSpaceSRGB"));
    }
    if (!cs && p_rgb) {
        cs = p_rgb();
    }
    return cs;
}

int32_t SLSCopyDisplayColorSpace(uint32_t display, void **outColorSpace) {
    (void)display;
    skylight_ensure_display();
    if (!outColorSpace) {
        return 1000;
    }
    void *cs = sl_create_srgb_colorspace();
    *outColorSpace = cs;
    return cs ? 0 : 1000;
}

void *SLDisplayCopyColorSpace(uint32_t display) {
    (void)display;
    skylight_ensure_display();
    return sl_create_srgb_colorspace();
}

int32_t SLSCopyWindowColorSpace(uint32_t cid, uint32_t wid, void **outColorSpace) {
    (void)cid;
    (void)wid;
    skylight_ensure_display();
    if (!outColorSpace) {
        return 1000;
    }
    void *cs = sl_create_srgb_colorspace();
    *outColorSpace = cs;
    return cs ? 0 : 1000;
}

static int sl_try_region_bounds(void *region, SLRect *out) {
    if (!region || !out) {
        return 0;
    }
    typedef int32_t (*cgs_get_region_bounds_fn)(void *, SLRect *);
    static cgs_get_region_bounds_fn fn = NULL;
    static int looked_up = 0;
    static int log_count = 0;
    if (!looked_up) {
        looked_up = 1;
        fn = (cgs_get_region_bounds_fn)dlsym(RTLD_DEFAULT, "CGSGetRegionBounds");
    }
    if (!fn) {
        return 0;
    }
    SLRect rb;
    memset(&rb, 0, sizeof(rb));
    int32_t rc = fn(region, &rb);
    if (log_count < 16) {
        ++log_count;
        SL_LOG_INFO("[skylight] CGSGetRegionBounds fn=%p rc=%d rect=(%.1f,%.1f,%.1f,%.1f)\n",
                (void *)fn, rc, rb.origin.x, rb.origin.y, rb.size.width, rb.size.height);
    }
    if (rc == 0 && rb.size.width >= 1.0 && rb.size.height >= 1.0) {
        *out = rb;
        return 1;
    }
    return 0;
}

static SLWindowEntry *sl_find_window_locked(uint32_t wid) {
    for (int i = 0; i < SL_MAX_WINDOWS; ++i) {
        if (g_windows[i].in_use && g_windows[i].wid == wid) {
            return &g_windows[i];
        }
    }
    return NULL;
}

SLPoint SLSCurrentInputPointerPosition(void) {
    pthread_mutex_lock(&g_sl_lock);
    SLPoint point = g_pointer;
    pthread_mutex_unlock(&g_sl_lock);
    return point;
}

static void sl_handle_input(AquaIpcMsg input) {
    if (input.op == AQUA_OP_APP_ACTIVATE) {
        aqua_appkit_set_active(input.arg0 != 0);
        return;
    }
    if (input.op == AQUA_OP_KEYBOARD_LAYOUT) {
        char layout[sizeof(input.text) + 1];
        memcpy(layout, input.text, sizeof(input.text));
        layout[sizeof(input.text)] = 0;
        aqua_appkit_set_keyboard_layout(layout);
        return;
    }
    pthread_mutex_lock(&g_sl_lock);
    g_pointer = (SLPoint){input.x, input.y};
    SLWindowEntry *window = sl_find_window_locked(input.wid);
    int found = window != NULL;
    SLRect bounds = found ? window->bounds : (SLRect){0};
    pthread_mutex_unlock(&g_sl_lock);
    if (found) {
        if (sl_native_event_path()) {
            double wx = input.x - bounds.origin.x;
            double wy = input.y - bounds.origin.y;
            if (sl_events_post_input(&input, wx, wy) &&
                (input.op != AQUA_OP_POINTER_MOTION || sl_events_button_down())) {
                aqua_appkit_schedule_repaint();
            }
        } else {
            double x = input.x - bounds.origin.x;
            double y = bounds.size.height - (input.y - bounds.origin.y);
            aqua_appkit_post_input(input, x, y);
        }
    }
}

#ifndef AQUA_RUST_SKYLIGHT
static void *sl_ipc_read(void *arg) {
    int fd = (int)(intptr_t)arg;
    AquaIpcMsg input;
    size_t used = 0;
    for (;;) {
        ssize_t size = recv(fd, (uint8_t *)&input + used, sizeof(input) - used, 0);
        if (size < 0 && errno == EINTR) {
            continue;
        }
        if (size <= 0) {
            break;
        }
        used += (size_t)size;
        if (used < sizeof(input)) {
            continue;
        }
        used = 0;
        if (input.magic != AQUA_IPC_MAGIC || input.pid != (uint32_t)getpid() ||
            input.op < AQUA_OP_POINTER_MOTION || input.op > AQUA_OP_KEYBOARD_LAYOUT) {
            continue;
        }
        sl_handle_input(input);
    }
    close(fd);
    return NULL;
}
#endif

static void sl_release_window_backing_locked(SLWindowEntry *win) {
    if (!win) {
        return;
    }
    int can_free = 1;
    if (win->cg_ctx) {
        CFIndex rc = CFGetRetainCount((CFTypeRef)win->cg_ctx);
        CFRelease((CFTypeRef)win->cg_ctx);
        can_free = (rc <= 1);
    }
    if (can_free && win->pixels) {
        if (win->shm_fd >= 0 && win->shm_size > 0U) {
            munmap(win->pixels, win->shm_size);
        } else {
            free(win->pixels);
        }
    }
    if (can_free && win->shm_fd >= 0) {
        close(win->shm_fd);
        win->shm_fd = -1;
    }
    win->pixels = NULL;
    win->stride = 0;
    win->buf_w = 0;
    win->buf_h = 0;
    win->shm_size = 0;
    win->cg_ctx = NULL;
}

static int32_t sl_create_window_impl(const char *caller, uint32_t cid,
                                     int backing_type, float x, float y,
                                     void *region, uint32_t *out_wid) {
    (void)backing_type;
    skylight_ensure_display();
    SLRect rbounds;
    double fx = (double)x;
    double fy = (double)y;
    int ww = 240;
    int wh = 320;
    if (sl_try_region_bounds(region, &rbounds)) {
        fx += rbounds.origin.x;
        fy += rbounds.origin.y;
        ww = (int)rbounds.size.width;
        wh = (int)rbounds.size.height;
    }
    int wx = (int)fx;
    int wy = (int)fy;

    pthread_mutex_lock(&g_sl_lock);
    if (wx < 0 || wx >= g_display.width) wx = 120;
    if (wy < 0 || wy >= g_display.height) wy = 120;

    SLWindowEntry *slot = NULL;
    for (int i = 0; i < SL_MAX_WINDOWS; ++i) {
        if (!g_windows[i].in_use) {
            slot = &g_windows[i];
            break;
        }
    }
    if (!slot) {
        pthread_mutex_unlock(&g_sl_lock);
        return 1000;
    }

    uint32_t wid = g_next_wid++;
    memset(slot, 0, sizeof(*slot));
    slot->in_use = 1;
    slot->wid = wid;
    slot->mapped = 0;
    slot->resolution = 1.0;
    slot->backing_type = (backing_type != 0) ? (int32_t)backing_type : 2;
    slot->level = 0;
    slot->opaque = 1U;
    slot->shm_fd = -1;
    slot->bounds.origin.x = (double)wx;
    slot->bounds.origin.y = (double)wy;
    slot->bounds.size.width = (double)ww;
    slot->bounds.size.height = (double)wh;
    slot->title[0] = '\0';
    pthread_mutex_unlock(&g_sl_lock);

    sl_ipc_send(AQUA_OP_CREATE, wid, wx, wy, (uint32_t)ww, (uint32_t)wh, 0, 0U, NULL);
    if (out_wid) {
        *out_wid = wid;
    }
    SL_LOG_INFO("[skylight] %s cid=0x%x wid=%u pos=(%d,%d) size=(%d,%d)\n",
            caller, cid, wid, wx, wy, ww, wh);
    return 0;
}

int32_t SLSNewWindowWithOpaqueShapeAndContext(
    uint32_t cid, int32_t backingType, void *region, void *opaqueShape,
    uint32_t options, uint64_t *tags, float x, float y, uint32_t maxTagSize,
    uint32_t *outWID, void *context) {
    (void)opaqueShape;
    (void)options;
    (void)tags;
    (void)maxTagSize;
    (void)context;
    return sl_create_window_impl("SLSNewWindowWithOpaqueShapeAndContext", cid,
                                 backingType, x, y, region, outWID);
}

int32_t SLSNewWindowWithOpaqueShape(
    uint32_t cid, int32_t backingType, void *region, void *opaqueShape,
    uint32_t options, uint64_t *tags, float x, float y, uint32_t maxTagSize,
    uint32_t *outWID) {
    (void)opaqueShape;
    (void)options;
    (void)tags;
    (void)maxTagSize;
    return sl_create_window_impl("SLSNewWindowWithOpaqueShape", cid,
                                 backingType, x, y, region, outWID);
}

int32_t SLSNewWindow(uint32_t cid, int32_t backingType, float x, float y,
                     void *region, uint32_t *outWID) {
    return sl_create_window_impl("SLSNewWindow", cid, backingType, x, y, region,
                                 outWID);
}

int32_t SLSOrderWindow(uint32_t cid, uint32_t wid, int32_t place,
                       uint32_t relativeToWindowID) {
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win) {
        win->mapped = (place != 0) ? 1 : 0;
    }
    pthread_mutex_unlock(&g_sl_lock);
    sl_ipc_send(AQUA_OP_ORDER, wid, 0, 0, relativeToWindowID, 0U, place, 0U, NULL);
    SL_LOG_INFO("[skylight] SLSOrderWindow cid=0x%x wid=%u place=%d\n",
            cid, wid, place);
    return 0;
}

int32_t SLSOrderFrontConditionally(uint32_t cid, uint32_t wid, uint64_t options) {
    (void)options;
    return SLSOrderWindow(cid, wid, 1, 0);
}

int32_t SLSSetWindowTitle(uint32_t cid, uint32_t wid, CFStringRef title) {
    char utf8[256];
    utf8[0] = '\0';
    if (title) {
        CFStringGetCString(title, utf8, sizeof(utf8), kCFStringEncodingUTF8);
    }
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win) {
        snprintf(win->title, sizeof(win->title), "%s", utf8);
    }
    pthread_mutex_unlock(&g_sl_lock);
    sl_ipc_send(AQUA_OP_TITLE, wid, 0, 0, 0U, 0U, 0, 0U, utf8);
    SL_LOG_INFO("[skylight] SLSSetWindowTitle cid=0x%x wid=%u title=\"%s\"\n",
            cid, wid, utf8);
    return 0;
}

int32_t SLSMoveWindow(uint32_t cid, uint32_t wid, const SLPoint *point) {
    int nx = point ? (int)point->x : 0;
    int ny = point ? (int)point->y : 0;
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win && point) {
        win->bounds.origin.x = point->x;
        win->bounds.origin.y = point->y;
    }
    pthread_mutex_unlock(&g_sl_lock);
    sl_ipc_send(AQUA_OP_MOVE, wid, nx, ny, 0U, 0U, 0, 0U, NULL);
    SL_LOG_INFO("[skylight] SLSMoveWindow cid=0x%x wid=%u (%d,%d)\n", cid, wid, nx, ny);
    return 0;
}

int32_t SLSGetWindowBounds(uint32_t cid, uint32_t wid, SLRect *bounds) {
    (void)cid;
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (bounds) {
        if (win) {
            *bounds = win->bounds;
        } else {
            bounds->origin.x = 0.0;
            bounds->origin.y = 0.0;
            bounds->size.width = 240.0;
            bounds->size.height = 320.0;
        }
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

static void *sl_objc_retain(void *obj) {
    if (!obj) {
        return NULL;
    }
    typedef void *(*retain_fn)(void *);
    static retain_fn p_retain = NULL;
    static int looked_up = 0;
    if (!looked_up) {
        looked_up = 1;
        p_retain = (retain_fn)dlsym(RTLD_DEFAULT, "objc_retain");
    }
    return p_retain ? p_retain(obj) : obj;
}

static void sl_objc_release(void *obj) {
    if (!obj) {
        return;
    }
    typedef void (*release_fn)(void *);
    static release_fn p_release = NULL;
    static int looked_up = 0;
    if (!looked_up) {
        looked_up = 1;
        p_release = (release_fn)dlsym(RTLD_DEFAULT, "objc_release");
    }
    if (p_release) {
        p_release(obj);
    }
}

int32_t SLSReleaseWindow(uint32_t cid, uint32_t wid) {
    void *ca_ctx = NULL;
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win) {
        ca_ctx = win->ca_context;
        win->ca_context = NULL;
        sl_release_window_backing_locked(win);
        memset(win, 0, sizeof(*win));
    }
    pthread_mutex_unlock(&g_sl_lock);
    sl_objc_release(ca_ctx);
    sl_ipc_send(AQUA_OP_RELEASE, wid, 0, 0, 0U, 0U, 0, 0U, NULL);
    SL_LOG_INFO("[skylight] SLSReleaseWindow cid=0x%x wid=%u\n", cid, wid);
    return 0;
}

static int32_t sl_set_window_shape_impl(const char *caller, uint32_t cid,
                                        uint32_t wid, float x_off, float y_off,
                                        void *region, int in_window_coords) {
    skylight_ensure_display();
    SLRect rb;
    int has_bounds = sl_try_region_bounds(region, &rb);
    SLRect final_rect = { .origin = { 0.0, 0.0 }, .size = { 0.0, 0.0 } };

    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win) {
        if (has_bounds) {
            win->bounds.size = rb.size;
            if (!in_window_coords) {
                win->bounds.origin.x = (double)x_off + rb.origin.x;
                win->bounds.origin.y = (double)y_off + rb.origin.y;
            }
        }
        final_rect = win->bounds;
    } else if (has_bounds) {
        final_rect = rb;
    }
    pthread_mutex_unlock(&g_sl_lock);

    if (has_bounds && final_rect.size.width >= 1.0 && final_rect.size.height >= 1.0) {
        sl_ipc_send(AQUA_OP_SHAPE, wid,
                    (int32_t)final_rect.origin.x,
                    (int32_t)final_rect.origin.y,
                    (uint32_t)final_rect.size.width,
                    (uint32_t)final_rect.size.height, 0, 0U, NULL);
    }
    SL_LOG_INFO("[skylight] %s cid=0x%x wid=%u has_bounds=%d rect=(%.1f,%.1f,%.1f,%.1f)\n",
            caller, cid, wid, has_bounds,
            final_rect.origin.x, final_rect.origin.y,
            final_rect.size.width, final_rect.size.height);
    return 0;
}

int32_t SLSSetWindowShapeWithWeighting(uint32_t cid, uint32_t wid,
                                       float x_off, float y_off,
                                       void *region, int32_t weighting) {
    (void)weighting;
    return sl_set_window_shape_impl("SLSSetWindowShapeWithWeighting",
                                    cid, wid, x_off, y_off, region, 0);
}

int32_t SLSSetWindowShape(uint32_t cid, uint32_t wid,
                          float x_off, float y_off, void *region) {
    return sl_set_window_shape_impl("SLSSetWindowShape",
                                    cid, wid, x_off, y_off, region, 0);
}

int32_t SLSSetWindowShapeInWindowCoordinates(uint32_t cid, uint32_t wid,
                                             float x_off, float y_off,
                                             void *region) {
    return sl_set_window_shape_impl("SLSSetWindowShapeInWindowCoordinates",
                                    cid, wid, x_off, y_off, region, 1);
}

int32_t SLSShapeWindowInWindowCoordinates(uint32_t cid, uint32_t wid,
                                          void *region, void *opaqueRegion,
                                          void *clipRegion, int32_t weighting) {
    (void)opaqueRegion;
    (void)clipRegion;
    (void)weighting;
    return sl_set_window_shape_impl("SLSShapeWindowInWindowCoordinates",
                                    cid, wid, 0.0f, 0.0f, region, 1);
}

int32_t SLSMoveWindowOnMatchingDisplayChangedSeed(uint32_t cid, uint32_t wid,
                                                  const SLPoint *point,
                                                  uint32_t seed) {
    (void)seed;
    return SLSMoveWindow(cid, wid, point);
}

int32_t SLSWindowIsOrderedIn(uint32_t cid, uint32_t wid, uint8_t *outOrderedIn) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (outOrderedIn) {
        *outOrderedIn = (win && win->mapped) ? 1U : 0U;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

int32_t SLSGetWindowType(uint32_t cid, uint32_t wid, int32_t *outType) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (outType) {
        *outType = win ? win->backing_type : 2;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

int32_t SLSGetWindowOpacity(uint32_t cid, uint32_t wid, uint8_t *outOpaque) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (outOpaque) {
        *outOpaque = win ? win->opaque : 1U;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

int32_t SLSSetWindowOpacity(uint32_t cid, uint32_t wid, uint8_t opaque) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win) {
        win->opaque = opaque ? 1U : 0U;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

int32_t SLSGetWindowLevel(uint32_t cid, uint32_t wid, int32_t *outLevel) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (outLevel) {
        *outLevel = win ? win->level : 0;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

int32_t SLSSetWindowLevel(uint32_t cid, uint32_t wid, int32_t level) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win) {
        win->level = level;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

void *SLWindowContextCreate(uint32_t cid, uint32_t wid, CFDictionaryRef options) {
    (void)options;
    skylight_ensure_display();

    typedef void *(*cg_bitmap_ctx_create_fn)(void *, size_t, size_t, size_t,
                                             size_t, void *, uint32_t);
    static cg_bitmap_ctx_create_fn p_bitmap_create = NULL;
    static int looked_up = 0;
    if (!looked_up) {
        looked_up = 1;
        p_bitmap_create = (cg_bitmap_ctx_create_fn)dlsym(RTLD_DEFAULT,
                                                         "CGBitmapContextCreate");
    }
    if (!p_bitmap_create) {
        SL_LOG_WARN("[skylight] SLWindowContextCreate: CGBitmapContextCreate missing\n");
        return NULL;
    }

    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    int w = win ? (int)win->bounds.size.width : 240;
    int h = win ? (int)win->bounds.size.height : 320;
    if (w < 1) w = 1;
    if (w > 4096) w = 4096;
    if (h < 1) h = 1;
    if (h > 4096) h = 4096;

    if (win && win->cg_ctx && win->buf_w == w && win->buf_h == h) {
        void *existing = win->cg_ctx;
        CFRetain((CFTypeRef)existing);
        pthread_mutex_unlock(&g_sl_lock);
        SL_LOG_DEBUG("[skylight] SLWindowContextCreate cid=0x%x wid=%u size=%dx%d ctx=%p (reuse)\n",
                cid, wid, w, h, existing);
        return existing;
    }

    size_t stride = (size_t)w * 4U;
    size_t shm_size = (size_t)h * stride;
    int shm_fd = -1;
    char shm_path[128];
    shm_path[0] = '\0';
    uint8_t *pixels = NULL;
    if (win) {
#ifdef AQUA_RUST_SKYLIGHT
        if (a4d_skylight_backing_path((uint32_t)getpid(), wid, shm_path, sizeof(shm_path))) {
            shm_fd = open(shm_path, O_RDWR | O_CREAT | O_TRUNC, 0666);
        }
#else
        snprintf(shm_path, sizeof(shm_path),
                 "/Volumes/SystemRoot/tmp/aqua-win-%u-%u.shm",
                 (uint32_t)getpid(), wid);
        shm_fd = open(shm_path, O_RDWR | O_CREAT | O_TRUNC, 0666);
#endif
        if (shm_fd >= 0) {
            fchmod(shm_fd, 0666);
            if (ftruncate(shm_fd, (off_t)shm_size) == 0) {
                void *mapped = mmap(NULL, shm_size, PROT_READ | PROT_WRITE,
                                    MAP_SHARED, shm_fd, 0);
                if (mapped != MAP_FAILED) {
                    pixels = (uint8_t *)mapped;
                    memset(pixels, 0, shm_size);
                }
            }
            if (!pixels) {
                close(shm_fd);
                shm_fd = -1;
            }
        }
    }
    if (!pixels) {
        pixels = (uint8_t *)calloc((size_t)h, stride);
    }
    if (!pixels) {
        pthread_mutex_unlock(&g_sl_lock);
        SL_LOG_WARN("[skylight] SLWindowContextCreate OOM %dx%d\n", w, h);
        return NULL;
    }

    void *cs = sl_create_srgb_colorspace();
    /* kCGImageAlphaPremultipliedFirst (2) | kCGBitmapByteOrder32Little (0x2000) = ARGB8888 */
    void *ctx = p_bitmap_create(pixels, (size_t)w, (size_t)h, 8U, stride, cs, 0x2002U);
    if (cs) {
        CFRelease((CFTypeRef)cs);
    }
    if (!ctx) {
        if (shm_fd >= 0) {
            munmap(pixels, shm_size);
            close(shm_fd);
        } else {
            free(pixels);
        }
        pthread_mutex_unlock(&g_sl_lock);
        SL_LOG_WARN("[skylight] SLWindowContextCreate CGBitmapContextCreate failed %dx%d\n", w, h);
        return NULL;
    }

    if (win) {
        sl_release_window_backing_locked(win);
        win->pixels = pixels;
        win->stride = stride;
        win->buf_w = w;
        win->buf_h = h;
        win->shm_fd = shm_fd;
        win->shm_size = (shm_fd >= 0) ? shm_size : 0U;
        if (shm_fd >= 0) {
            snprintf(win->shm_path, sizeof(win->shm_path), "%s", shm_path);
        } else {
            win->shm_path[0] = '\0';
        }
        win->cg_ctx = ctx;
        CFRetain((CFTypeRef)ctx);
    }
    pthread_mutex_unlock(&g_sl_lock);

    SL_LOG_DEBUG("[skylight] SLWindowContextCreate cid=0x%x wid=%u size=%dx%d ctx=%p shm_fd=%d\n",
            cid, wid, w, h, ctx, shm_fd);
    return ctx;
}

static void sl_render_ca_layer_if_present(uint32_t cid, uint32_t wid) {
    static __thread int tl_in_ca_render = 0;
    if (tl_in_ca_render) {
        return;
    }

    typedef void *(*sel_reg_fn)(const char *);
    typedef void (*cg_void_fn)(void *);
    static void *p_objc_msgSend = NULL;
    static sel_reg_fn p_sel_registerName = NULL;
    static cg_void_fn p_save = NULL;
    static cg_void_fn p_restore = NULL;
    static cg_void_fn p_flush = NULL;
    static void *sel_layer = NULL;
    static void *sel_is_flipped = NULL;
    static void *sel_render = NULL;
    static int looked_up = 0;
    if (!looked_up) {
        looked_up = 1;
        p_objc_msgSend = dlsym(RTLD_DEFAULT, "objc_msgSend");
        p_sel_registerName = (sel_reg_fn)dlsym(RTLD_DEFAULT, "sel_registerName");
        p_save = (cg_void_fn)dlsym(RTLD_DEFAULT, "CGContextSaveGState");
        p_restore = (cg_void_fn)dlsym(RTLD_DEFAULT, "CGContextRestoreGState");
        p_flush = (cg_void_fn)dlsym(RTLD_DEFAULT, "CGContextFlush");
        if (p_sel_registerName) {
            sel_layer = p_sel_registerName("layer");
            sel_is_flipped = p_sel_registerName("isGeometryFlipped");
            sel_render = p_sel_registerName("renderInContext:");
        }
    }
    if (!p_objc_msgSend || !sel_layer || !sel_render) {
        return;
    }

    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    void *ca_ctx = win ? win->ca_context : NULL;
    int w = win ? (int)win->bounds.size.width : 0;
    int h = win ? (int)win->bounds.size.height : 0;
    pthread_mutex_unlock(&g_sl_lock);
    if (!ca_ctx || w < 1 || h < 1) {
        return;
    }

    void *cg_ctx = SLWindowContextCreate(cid, wid, NULL);
    if (!cg_ctx) {
        return;
    }

    pthread_mutex_lock(&g_sl_lock);
    win = sl_find_window_locked(wid);
    if (win && win->pixels && win->buf_h > 0 && win->stride > 0U) {
        memset(win->pixels, 0, win->stride * (size_t)win->buf_h);
    }
    pthread_mutex_unlock(&g_sl_lock);

    tl_in_ca_render = 1;
    void *root_layer = ((void *(*)(void *, void *))p_objc_msgSend)(ca_ctx, sel_layer);
    if (root_layer) {
        uint8_t flipped = sel_is_flipped
            ? ((uint8_t (*)(void *, void *))p_objc_msgSend)(root_layer, sel_is_flipped)
            : 0U;
        SL_LOG_DEBUG("[skylight] CALayer renderInContext wid=%u ca_ctx=%p layer=%p flipped=%u size=%dx%d\n",
                wid, ca_ctx, root_layer, (unsigned int)flipped, w, h);
        if (p_save) {
            p_save(cg_ctx);
        }
        ((void (*)(void *, void *, void *))p_objc_msgSend)(root_layer, sel_render, cg_ctx);
        if (p_restore) {
            p_restore(cg_ctx);
        }
        if (p_flush) {
            p_flush(cg_ctx);
        }
    } else {
        SL_LOG_DEBUG("[skylight] CALayer renderInContext wid=%u ca_ctx=%p layer=NULL size=%dx%d\n",
                wid, ca_ctx, w, h);
    }
    tl_in_ca_render = 0;
    CFRelease((CFTypeRef)cg_ctx);
}

static int sl_dump_bgra_locked(uint32_t wid, int bw, int bh, const uint8_t *pixels,
                               char *out_path, size_t out_path_sz) {
    snprintf(out_path, out_path_sz, "/tmp/aqua-win-%u.bgra", wid);
    FILE *fp = fopen(out_path, "wb");
    if (!fp) {
        return 0;
    }
    uint32_t hdr[2] = {(uint32_t)bw, (uint32_t)bh};
    fwrite(hdr, sizeof(uint32_t), 2U, fp);
    fwrite(pixels, 1U, (size_t)bw * (size_t)bh * 4U, fp);
    fclose(fp);
    return 1;
}

static int32_t sl_flush_window_impl(const char *caller, uint32_t cid,
                                    uint32_t wid, void *dirtyRegion) {
    (void)dirtyRegion;
    skylight_ensure_display();
    sl_render_ca_layer_if_present(cid, wid);

    int bw = 0;
    int bh = 0;
    int32_t win_x = 0;
    int32_t win_y = 0;
    size_t win_stride = 0U;
    uint32_t seq = 0U;
    size_t total = 0U;
    size_t nonzero = 0U;
    uint32_t sample = 0U;
    char bgra_path[128];
    int dumped = 0;

    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win && win->pixels && win->buf_w > 0 && win->buf_h > 0) {
        bw = win->buf_w;
        bh = win->buf_h;
        win_x = (int32_t)win->bounds.origin.x;
        win_y = (int32_t)win->bounds.origin.y;
        win_stride = win->stride;
        total = (size_t)bw * (size_t)bh;
        const uint32_t *px = (const uint32_t *)win->pixels;
        for (size_t i = 0; i < total; ++i) {
            uint32_t v = px[i];
            if (v != 0U) {
                if (nonzero == 0U) {
                    sample = v;
                }
                ++nonzero;
            }
        }
        if (nonzero > 0U) {
            seq = ++win->flush_seq;
            if (win->shm_fd >= 0 && win->shm_size > 0U) {
                msync(win->pixels, win->shm_size, MS_SYNC);
            }
            dumped = sl_dump_bgra_locked(wid, bw, bh, win->pixels, bgra_path,
                                         sizeof(bgra_path));
        }
    }
    pthread_mutex_unlock(&g_sl_lock);

    if (nonzero > 0U) {
        sl_ipc_send(AQUA_OP_FLUSH, wid, win_x, win_y, (uint32_t)bw,
                    (uint32_t)bh, (int32_t)win_stride, seq, NULL);
    }

    SL_LOG_INFO("[skylight] %s cid=0x%x wid=%u size=%dx%d nonzero_px=%zu/%zu sample=0x%08x\n",
            caller, cid, wid, bw, bh, nonzero, total, sample);
    if (dumped) {
        SL_LOG_DEBUG("[skylight] dumped %s (%dx%d)\n", bgra_path, bw, bh);
    }
    return 0;
}

int32_t SLSFlushWindowContentRegion(uint32_t cid, uint32_t wid, void *dirtyRegion) {
    return sl_flush_window_impl("SLSFlushWindowContentRegion", cid, wid, dirtyRegion);
}

int32_t SLSFlushWindow(uint32_t cid, uint32_t wid, void *dirtyRegion) {
    return sl_flush_window_impl("SLSFlushWindow", cid, wid, dirtyRegion);
}

int32_t SLSSetWindowLayerContext(uint32_t cid, uint32_t wid, void *ca_context) {
    skylight_ensure_display();
    void *retained = sl_objc_retain(ca_context);
    void *old_ctx = NULL;
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win) {
        old_ctx = win->ca_context;
        win->ca_context = retained;
    }
    pthread_mutex_unlock(&g_sl_lock);
    if (!win && retained) {
        sl_objc_release(retained);
    }
    sl_objc_release(old_ctx);
    SL_LOG_INFO("[skylight] SLSSetWindowLayerContext cid=0x%x wid=%u ca_ctx=%p\n",
            cid, wid, ca_context);
    return 0;
}

int32_t SLSReenableUpdateTokenWithSeed(uint32_t cid, uint32_t token,
                                       uint32_t *outSeed) {
    skylight_ensure_display();
    if (outSeed) {
        *outSeed = 1U;
    }
    SL_LOG_DEBUG("[skylight] SLSReenableUpdateTokenWithSeed cid=0x%x token=%u\n",
            cid, token);
    // AppKit can reenable updates while it is still resizing the layer tree.
    aqua_appkit_schedule_repaint();
    return 0;
}

void aqua_repaint_layer_windows(void) {
    uint32_t wids[SL_MAX_WINDOWS];
    int count = 0;
    pthread_mutex_lock(&g_sl_lock);
    for (int i = 0; i < SL_MAX_WINDOWS; ++i) {
        if (g_windows[i].in_use && g_windows[i].ca_context) {
            wids[count++] = g_windows[i].wid;
        }
    }
    pthread_mutex_unlock(&g_sl_lock);
    uint32_t cid = SLSMainConnectionID();
    for (int i = 0; i < count; ++i) {
        sl_flush_window_impl("CALayer flush", cid, wids[i], NULL);
    }
}

int32_t SLSGetWindowResolution(uint32_t cid, uint32_t wid, double *outRes) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (outRes) {
        *outRes = (win && win->resolution > 0.0) ? win->resolution : 1.0;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

int32_t SLSSetWindowResolution(uint32_t cid, uint32_t wid, double res) {
    (void)cid;
    skylight_ensure_display();
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win && res > 0.0) {
        win->resolution = res;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

SLSize SLSGetWindowSize(uint32_t wid) {
    skylight_ensure_display();
    SLSize sz = {.width = 240.0, .height = 320.0};
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win) {
        sz = win->bounds.size;
    }
    pthread_mutex_unlock(&g_sl_lock);
    return sz;
}

static size_t sl_tag_byte_count(uint32_t max_tag_bits) {
    size_t nbytes = (size_t)(max_tag_bits / 8U);
    if (nbytes == 0U && max_tag_bits > 0U) {
        nbytes = 4U;
    }
    return nbytes > sizeof(((SLWindowEntry *)0)->tags) ? sizeof(((SLWindowEntry *)0)->tags) : nbytes;
}

int32_t SLSGetWindowTags(uint32_t cid, uint32_t wid, uint64_t *tags,
                         uint32_t maxTagSize) {
    (void)cid;
    skylight_ensure_display();
    size_t nbytes = sl_tag_byte_count(maxTagSize);
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (tags && nbytes > 0U) {
        if (win) {
            memcpy(tags, win->tags, nbytes);
        } else {
            memset(tags, 0, nbytes);
        }
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

int32_t SLSSetWindowTags(uint32_t cid, uint32_t wid, const uint64_t *tags,
                         uint32_t maxTagSize) {
    (void)cid;
    skylight_ensure_display();
    size_t nbytes = sl_tag_byte_count(maxTagSize);
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win && tags && nbytes > 0U) {
        uint8_t *dst = (uint8_t *)win->tags;
        const uint8_t *src = (const uint8_t *)tags;
        for (size_t i = 0; i < nbytes; ++i) {
            dst[i] |= src[i];
        }
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}

int32_t SLSClearWindowTags(uint32_t cid, uint32_t wid, const uint64_t *tags,
                           uint32_t maxTagSize) {
    (void)cid;
    skylight_ensure_display();
    size_t nbytes = sl_tag_byte_count(maxTagSize);
    pthread_mutex_lock(&g_sl_lock);
    SLWindowEntry *win = sl_find_window_locked(wid);
    if (win && tags && nbytes > 0U) {
        uint8_t *dst = (uint8_t *)win->tags;
        const uint8_t *src = (const uint8_t *)tags;
        for (size_t i = 0; i < nbytes; ++i) {
            dst[i] &= (uint8_t)(~src[i]);
        }
    }
    pthread_mutex_unlock(&g_sl_lock);
    return 0;
}
