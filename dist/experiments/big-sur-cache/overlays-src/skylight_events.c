/*
 * Native SkyLight/CGEvent delivery for the Wayland bridge.
 *
 * Provides the CGEvent CF type, the event queue behind SLEventCreateNextEvent,
 * the Mach port returned by SLSGetEventPort (which HIToolbox attaches to the
 * main run loop), and translation of compositor input into CGEvents.
 */

#include <CoreFoundation/CoreFoundation.h>
#include <dlfcn.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "aqua_keymap.h"
#include "skylight_events.h"
#include "skylight_log.h"

#define SL_EXPORT __attribute__((visibility("default")))
#define SL_HIDDEN __attribute__((visibility("hidden")))

#define SL_EVENT_FIELDS 256
#define SL_EVENT_UNI_MAX 32
#define SL_WAKE_MSG_ID 0x41515545

typedef struct {
    double x;
    double y;
} SLEvPoint;

/* ---- CF runtime glue (private CoreFoundation SPI, version 0 class) ---- */

typedef struct {
    uintptr_t _cfisa;
    uint8_t _cfinfo[4];
    uint32_t _rc;
} SLCFRuntimeBase;

typedef struct {
    CFIndex version;
    const char *className;
    void (*init)(CFTypeRef cf);
    CFTypeRef (*copy)(CFAllocatorRef allocator, CFTypeRef cf);
    void (*finalize)(CFTypeRef cf);
    Boolean (*equal)(CFTypeRef cf1, CFTypeRef cf2);
    CFHashCode (*hash)(CFTypeRef cf);
    CFStringRef (*copyFormattingDesc)(CFTypeRef cf, CFDictionaryRef options);
    CFStringRef (*copyDebugDesc)(CFTypeRef cf);
} SLCFRuntimeClass;

extern CFTypeID _CFRuntimeRegisterClass(const SLCFRuntimeClass *cls);
extern CFTypeRef _CFRuntimeCreateInstance(CFAllocatorRef allocator, CFTypeID typeID,
                                          CFIndex extraBytes, unsigned char *category);

typedef struct {
    SLCFRuntimeBase base;
    uint32_t type;
    SLEvPoint location;
    SLEvPoint window_location;
    uint64_t flags;
    uint64_t timestamp;
    int64_t ints[SL_EVENT_FIELDS];
    uint8_t has_int[SL_EVENT_FIELDS / 8];
    double dbls[SL_EVENT_FIELDS];
    uint8_t has_dbl[SL_EVENT_FIELDS / 8];
    uint16_t unicode[SL_EVENT_UNI_MAX];
    uint32_t unicode_len;
} SLEvent;

#define SL_EVENT_DATA_OFFSET sizeof(SLCFRuntimeBase)
#define SL_EVENT_DATA_SIZE (sizeof(SLEvent) - SL_EVENT_DATA_OFFSET)

static CFTypeID g_event_type_id;
static pthread_once_t g_event_once = PTHREAD_ONCE_INIT;

static CFStringRef sl_event_debug_desc(CFTypeRef cf) {
    const SLEvent *e = (const SLEvent *)cf;
    return CFStringCreateWithFormat(kCFAllocatorDefault, NULL, CFSTR("<CGEvent %p type=%u flags=0x%llx>"),
                                    cf, e->type, (unsigned long long)e->flags);
}

static void sl_event_register(void) {
    static const SLCFRuntimeClass cls = {
        .version = 0,
        .className = "CGEvent",
        .copyDebugDesc = sl_event_debug_desc,
    };
    g_event_type_id = _CFRuntimeRegisterClass(&cls);
}

static CFTypeID sl_event_type_id(void) {
    pthread_once(&g_event_once, sl_event_register);
    return g_event_type_id;
}

static uint64_t sl_now_ns(void) {
    static mach_timebase_info_data_t tb;
    if (tb.denom == 0) {
        mach_timebase_info_data_t local;
        mach_timebase_info(&local);
        tb = local;
    }
    return mach_absolute_time() * tb.numer / tb.denom;
}

static SLEvent *sl_event_alloc(void) {
    CFTypeID id = sl_event_type_id();
    if (id == 0) {
        return NULL;
    }
    SLEvent *e = (SLEvent *)_CFRuntimeCreateInstance(kCFAllocatorDefault, id, (CFIndex)SL_EVENT_DATA_SIZE, NULL);
    if (e) {
        memset((uint8_t *)e + SL_EVENT_DATA_OFFSET, 0, SL_EVENT_DATA_SIZE);
        e->timestamp = sl_now_ns();
    }
    return e;
}

static int sl_has(const uint8_t *bits, uint32_t f) { return (bits[f >> 3] >> (f & 7)) & 1; }
static void sl_setbit(uint8_t *bits, uint32_t f) { bits[f >> 3] |= (uint8_t)(1U << (f & 7)); }
static void sl_clrbit(uint8_t *bits, uint32_t f) { bits[f >> 3] &= (uint8_t)~(1U << (f & 7)); }

static void sl_event_set_int(SLEvent *e, uint32_t f, int64_t v) {
    if (f >= SL_EVENT_FIELDS) return;
    e->ints[f] = v;
    sl_setbit(e->has_int, f);
    sl_clrbit(e->has_dbl, f);
}

static void sl_event_set_dbl(SLEvent *e, uint32_t f, double v) {
    if (f >= SL_EVENT_FIELDS) return;
    e->dbls[f] = v;
    sl_setbit(e->has_dbl, f);
    sl_clrbit(e->has_int, f);
}

/* ---- Public SkyLight event accessors ---- */

SL_EXPORT CFTypeID SLEventGetTypeID(void) { return sl_event_type_id(); }

SL_EXPORT uint32_t SLEventGetType(SLEvent *e) { return e ? e->type : 0; }
SL_EXPORT void SLEventSetType(SLEvent *e, uint32_t type) { if (e) e->type = type; }

SL_EXPORT SLEvPoint SLEventGetLocation(SLEvent *e) {
    return e ? e->location : (SLEvPoint){0, 0};
}
SL_EXPORT void SLEventSetLocation(SLEvent *e, SLEvPoint p) { if (e) e->location = p; }

SL_EXPORT SLEvPoint SLEventGetUnflippedLocation(SLEvent *e) {
    if (!e) return (SLEvPoint){0, 0};
    return (SLEvPoint){e->location.x, sl_display_height() - e->location.y};
}

SL_EXPORT SLEvPoint SLEventGetWindowLocation(SLEvent *e) {
    return e ? e->window_location : (SLEvPoint){0, 0};
}
SL_EXPORT void SLEventSetWindowLocation(SLEvent *e, SLEvPoint p) { if (e) e->window_location = p; }

SL_EXPORT uint64_t SLEventGetFlags(SLEvent *e) { return e ? e->flags : 0; }
SL_EXPORT void SLEventSetFlags(SLEvent *e, uint64_t flags) { if (e) e->flags = flags; }

SL_EXPORT uint64_t SLEventGetTimestamp(SLEvent *e) { return e ? e->timestamp : 0; }
SL_EXPORT void SLEventSetTimestamp(SLEvent *e, uint64_t ts) { if (e) e->timestamp = ts; }

SL_EXPORT int64_t SLEventGetIntegerValueField(SLEvent *e, uint32_t f) {
    if (!e || f >= SL_EVENT_FIELDS) return 0;
    if (sl_has(e->has_int, f)) return e->ints[f];
    if (sl_has(e->has_dbl, f)) return (int64_t)e->dbls[f];
    return 0;
}
SL_EXPORT void SLEventSetIntegerValueField(SLEvent *e, uint32_t f, int64_t v) {
    if (e) sl_event_set_int(e, f, v);
}

SL_EXPORT double SLEventGetDoubleValueField(SLEvent *e, uint32_t f) {
    if (!e || f >= SL_EVENT_FIELDS) return 0.0;
    if (sl_has(e->has_dbl, f)) return e->dbls[f];
    if (sl_has(e->has_int, f)) return (double)e->ints[f];
    return 0.0;
}
SL_EXPORT void SLEventSetDoubleValueField(SLEvent *e, uint32_t f, double v) {
    if (e) sl_event_set_dbl(e, f, v);
}

SL_EXPORT SLEvent *SLEventCreate(void *source) {
    (void)source;
    return sl_event_alloc();
}

SL_EXPORT SLEvent *SLEventCreateCopy(SLEvent *src) {
    if (!src) return NULL;
    SLEvent *e = sl_event_alloc();
    if (e) {
        memcpy((uint8_t *)e + SL_EVENT_DATA_OFFSET, (const uint8_t *)src + SL_EVENT_DATA_OFFSET,
               SL_EVENT_DATA_SIZE);
    }
    return e;
}

SL_EXPORT SLEvent *SLEventCreateMouseEvent(void *source, uint32_t type, SLEvPoint pos, uint32_t button) {
    (void)source;
    SLEvent *e = sl_event_alloc();
    if (e) {
        e->type = type;
        e->location = pos;
        sl_event_set_int(e, 3, (int64_t)button);
    }
    return e;
}

SL_EXPORT SLEvent *SLEventCreateKeyboardEvent(void *source, uint16_t keycode, bool down) {
    (void)source;
    SLEvent *e = sl_event_alloc();
    if (e) {
        e->type = down ? 10 : 11;
        sl_event_set_int(e, 9, (int64_t)keycode);
    }
    return e;
}

SL_EXPORT void SLEventKeyboardGetUnicodeString(SLEvent *e, unsigned long max, unsigned long *actual,
                                               uint16_t *buf) {
    unsigned long len = e ? e->unicode_len : 0;
    if (actual) *actual = len;
    if (e && buf) {
        unsigned long n = len < max ? len : max;
        memcpy(buf, e->unicode, n * sizeof(uint16_t));
    }
}

SL_EXPORT void SLEventKeyboardSetUnicodeString(SLEvent *e, unsigned long len, const uint16_t *s) {
    if (!e) return;
    unsigned long n = len < SL_EVENT_UNI_MAX ? len : SL_EVENT_UNI_MAX;
    if (!s) n = 0;
    if (n) memcpy(e->unicode, s, n * sizeof(uint16_t));
    e->unicode_len = (uint32_t)n;
}

SL_EXPORT void SLEventPost(uint32_t tap, SLEvent *e) { (void)tap; (void)e; }
SL_EXPORT CFTypeRef SLEventCopyIOHIDEvent(SLEvent *e) { (void)e; return NULL; }
SL_EXPORT void *SLEventGetEventRecord(SLEvent *e) { (void)e; return NULL; }

/* ---- Event queue and Mach port ---- */

static pthread_mutex_t g_q_lock = PTHREAD_MUTEX_INITIALIZER;
#ifdef AQUA_RUST_SKYLIGHT
extern bool a4d_skylight_queue_push(SLEvent *event);
extern bool a4d_skylight_queue_attached(void);
extern void a4d_skylight_queue_wake_failed(void);
#else
typedef struct sl_node {
    SLEvent *event;
    struct sl_node *next;
} sl_node_t;

static sl_node_t *g_q_head;
static sl_node_t *g_q_tail;
static unsigned g_q_depth;
static int g_wake_pending;
#endif
static mach_port_t g_event_port = MACH_PORT_NULL;
static uint32_t g_buttons_down;

static void sl_send_wake(mach_port_t port) {
    mach_msg_header_t h;
    memset(&h, 0, sizeof(h));
    h.msgh_bits = MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, 0);
    h.msgh_size = sizeof(h);
    h.msgh_remote_port = port;
    h.msgh_local_port = MACH_PORT_NULL;
    h.msgh_id = SL_WAKE_MSG_ID;
    kern_return_t kr = mach_msg(&h, MACH_SEND_MSG | MACH_SEND_TIMEOUT, sizeof(h), 0, MACH_PORT_NULL, 0,
                                MACH_PORT_NULL);
    if (kr != KERN_SUCCESS && kr != MACH_SEND_TIMED_OUT) {
        SL_LOG_WARN("[skylight] event wake send failed kr=0x%x\n", kr);
#ifdef AQUA_RUST_SKYLIGHT
        a4d_skylight_queue_wake_failed();
#else
        pthread_mutex_lock(&g_q_lock);
        g_wake_pending = 0;
        pthread_mutex_unlock(&g_q_lock);
#endif
    }
}

SL_EXPORT int32_t SLSGetEventPort(int32_t cid, mach_port_t *out) {
    if (!out) return 1000;
    pthread_mutex_lock(&g_q_lock);
    int created = 0;
    if (g_event_port == MACH_PORT_NULL) {
        mach_port_t port = MACH_PORT_NULL;
        kern_return_t kr = mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &port);
        if (kr == KERN_SUCCESS && port != MACH_PORT_NULL) {
            kr = mach_port_insert_right(mach_task_self(), port, port, MACH_MSG_TYPE_MAKE_SEND);
            if (kr == KERN_SUCCESS) {
                g_event_port = port;
                created = 1;
            } else {
                mach_port_mod_refs(mach_task_self(), port, MACH_PORT_RIGHT_RECEIVE, -1);
            }
        }
    }
    mach_port_t port = g_event_port;
#ifdef AQUA_RUST_SKYLIGHT
    int wake = created && a4d_skylight_queue_attached();
#else
    int wake = created && g_q_head != NULL;
    if (wake) g_wake_pending = 1;
#endif
    pthread_mutex_unlock(&g_q_lock);
    if (port == MACH_PORT_NULL) return 1000;
    if (created) {
        SL_LOG_INFO("[skylight] SLSGetEventPort cid=0x%x port=0x%x\n", (unsigned)cid, port);
    }
    *out = port;
    if (wake) sl_send_wake(port);
    return 0;
}

#ifdef AQUA_RUST_SKYLIGHT
static void sl_queue_push(SLEvent *e) {
    pthread_mutex_lock(&g_q_lock);
    int need_wake = a4d_skylight_queue_push(e);
    mach_port_t port = g_event_port;
    pthread_mutex_unlock(&g_q_lock);
    if (need_wake && port != MACH_PORT_NULL) sl_send_wake(port);
}
#else
static void sl_queue_push(SLEvent *e) {
    sl_node_t *n = (sl_node_t *)malloc(sizeof(*n));
    if (!n) {
        CFRelease(e);
        return;
    }
    n->event = e;
    n->next = NULL;
    pthread_mutex_lock(&g_q_lock);
    if (g_q_tail) g_q_tail->next = n; else g_q_head = n;
    g_q_tail = n;
    g_q_depth++;
    unsigned depth = g_q_depth;
    int need_wake = !g_wake_pending;
    g_wake_pending = 1;
    mach_port_t port = g_event_port;
    pthread_mutex_unlock(&g_q_lock);
    if (depth >= 512 && depth % 512 == 0) {
        SL_LOG_WARN("[skylight] native event queue depth=%u (reader not draining)\n", depth);
    }
    if (need_wake && port != MACH_PORT_NULL) sl_send_wake(port);
}

SL_EXPORT SLEvent *SLEventCreateNextEvent(int32_t cid) {
    (void)cid;
    pthread_mutex_lock(&g_q_lock);
    sl_node_t *n = g_q_head;
    SLEvent *e = NULL;
    if (n) {
        g_q_head = n->next;
        if (!g_q_head) g_q_tail = NULL;
        g_q_depth--;
        e = n->event;
    } else {
        g_wake_pending = 0;
    }
    pthread_mutex_unlock(&g_q_lock);
    free(n);
    return e;
}

#endif

SL_EXPORT bool SLEventSourceButtonState(int32_t state_id, uint32_t button) {
    (void)state_id;
    pthread_mutex_lock(&g_q_lock);
    uint32_t down = g_buttons_down;
    pthread_mutex_unlock(&g_q_lock);
    return button < 32 && ((down >> button) & 1U);
}

/* ---- Key translation (uchr) ---- */

typedef int32_t (*uckeytranslate_fn)(const void *layout, uint16_t key, uint16_t action, uint32_t mods,
                                      uint32_t kbtype, uint32_t options, uint32_t *dead,
                                      unsigned long max, unsigned long *actual, uint16_t *buf);

static pthread_mutex_t g_uchr_lock = PTHREAD_MUTEX_INITIALIZER;
static CFDataRef g_uchr;
static uint32_t g_dead_state;

static CFDataRef sl_copy_uchr(void) {
    pthread_mutex_lock(&g_uchr_lock);
    CFDataRef d = g_uchr;
    if (d) CFRetain(d);
    pthread_mutex_unlock(&g_uchr_lock);
    return d;
}

static void sl_set_uchr(CFDataRef data) {
    if (data) CFRetain(data);
    pthread_mutex_lock(&g_uchr_lock);
    CFDataRef old = g_uchr;
    g_uchr = data;
    g_dead_state = 0;
    pthread_mutex_unlock(&g_uchr_lock);
    if (old) CFRelease(old);
}

/* Returns the number of UTF-16 units written, or -1 if translation failed. */
static int sl_translate_key(unsigned keycode, uint64_t cgflags, int down, uint16_t *buf, unsigned max) {
    static uckeytranslate_fn fn;
    static int looked_up;
    if (!looked_up) {
        fn = (uckeytranslate_fn)dlsym(RTLD_DEFAULT, "UCKeyTranslate");
        looked_up = 1;
    }
    if (!fn) return -1;
    CFDataRef data = sl_copy_uchr();
    if (!data) return -1;
    uint32_t carbon = 0;
    if (cgflags & AQUA_FLAG_COMMAND) carbon |= 0x100;
    if (cgflags & AQUA_FLAG_SHIFT) carbon |= 0x200;
    if (cgflags & AQUA_FLAG_CAPS) carbon |= 0x400;
    if (cgflags & AQUA_FLAG_OPTION) carbon |= 0x800;
    if (cgflags & AQUA_FLAG_CONTROL) carbon |= 0x1000;
    unsigned long len = 0;
    int32_t rc;
    if (down) {
        pthread_mutex_lock(&g_uchr_lock);
        rc = fn(CFDataGetBytePtr(data), (uint16_t)keycode, 0, (carbon >> 8) & 0xFF, 40, 0, &g_dead_state,
                max, &len, buf);
        pthread_mutex_unlock(&g_uchr_lock);
    } else {
        uint32_t scratch = 0;
        rc = fn(CFDataGetBytePtr(data), (uint16_t)keycode, 1, (carbon >> 8) & 0xFF, 40, 1, &scratch, max,
                &len, buf);
    }
    CFRelease(data);
    if (rc != 0) return -1;
    return (int)len;
}

static size_t sl_utf16_to_utf8(const uint16_t *s, unsigned n, char *out, size_t cap) {
    size_t o = 0;
    for (unsigned i = 0; i < n && o + 5 < cap; i++) {
        uint32_t c = s[i];
        if (c >= 0xD800 && c < 0xDC00 && i + 1 < n && s[i + 1] >= 0xDC00 && s[i + 1] < 0xE000) {
            c = 0x10000 + ((c - 0xD800) << 10) + (s[i + 1] - 0xDC00);
            i++;
        }
        if (c < 0x80) {
            out[o++] = (char)c;
        } else if (c < 0x800) {
            out[o++] = (char)(0xC0 | (c >> 6));
            out[o++] = (char)(0x80 | (c & 0x3F));
        } else if (c < 0x10000) {
            out[o++] = (char)(0xE0 | (c >> 12));
            out[o++] = (char)(0x80 | ((c >> 6) & 0x3F));
            out[o++] = (char)(0x80 | (c & 0x3F));
        } else {
            out[o++] = (char)(0xF0 | (c >> 18));
            out[o++] = (char)(0x80 | ((c >> 12) & 0x3F));
            out[o++] = (char)(0x80 | ((c >> 6) & 0x3F));
            out[o++] = (char)(0x80 | (c & 0x3F));
        }
    }
    out[o] = 0;
    return o;
}

/* ---- Input state (reader thread only) ---- */

#define SL_KEYTABLE_COUNT (sizeof(keys) / sizeof(keys[0]))
#define SL_KEYBOARD_TYPE 40

static uint8_t g_mod_down[SL_KEYTABLE_COUNT];
static int g_caps_on;
static int g_left_down, g_right_down;
static int64_t g_event_number;
static int64_t g_left_event_number, g_right_event_number;
static int64_t g_left_click_state, g_right_click_state;
static struct {
    int valid;
    int button;
    uint64_t ts;
    double x, y;
    int64_t count;
} g_last_down;

static uint64_t sl_modifier_flags(void) {
    uint64_t f = g_caps_on ? AQUA_FLAG_CAPS : 0;
    for (size_t i = 0; i < SL_KEYTABLE_COUNT; i++) {
        if (g_mod_down[i]) f |= keys[i].devbits;
    }
    return f;
}

static void sl_set_buttons(void) {
    uint32_t down = (g_left_down ? 1U : 0U) | (g_right_down ? 2U : 0U);
    pthread_mutex_lock(&g_q_lock);
    g_buttons_down = down;
    pthread_mutex_unlock(&g_q_lock);
}

static void sl_fill_common(SLEvent *e, const AquaIpcMsg *in, double wx, double wy) {
    e->location = (SLEvPoint){(double)in->x, (double)in->y};
    e->window_location = (SLEvPoint){wx, wy};
    sl_event_set_int(e, 51, in->wid);
    sl_event_set_int(e, 91, in->wid);
    sl_event_set_int(e, 92, in->wid);
    sl_event_set_int(e, 40, (int64_t)getpid());
}

static SLEvent *sl_build_mouse(const AquaIpcMsg *in, double wx, double wy) {
    uint32_t type;
    int button = 0;
    int64_t number = 0;
    int64_t click = 0;
    uint64_t now = sl_now_ns();
    if (in->op == AQUA_OP_POINTER_MOTION) {
        type = g_left_down ? 6 : g_right_down ? 7 : 5;
        button = g_right_down && !g_left_down ? 1 : 0;
        number = g_left_down ? g_left_event_number : g_right_down ? g_right_event_number : 0;
    } else if (in->w == 0x110 || in->w == 0x111) {
        button = in->w == 0x111;
        int down = in->arg0 != 0;
        if (button) g_right_down = down; else g_left_down = down;
        if (down) {
            int64_t count = 1;
            if (g_last_down.valid && g_last_down.button == button &&
                now - g_last_down.ts <= 500000000ULL &&
                (double)in->x - g_last_down.x < 4.0 && g_last_down.x - (double)in->x < 4.0 &&
                (double)in->y - g_last_down.y < 4.0 && g_last_down.y - (double)in->y < 4.0) {
                count = g_last_down.count + 1;
            }
            g_last_down.valid = 1;
            g_last_down.button = button;
            g_last_down.ts = now;
            g_last_down.x = in->x;
            g_last_down.y = in->y;
            g_last_down.count = count;
            if (button) {
                g_right_event_number = ++g_event_number;
                g_right_click_state = count;
            } else {
                g_left_event_number = ++g_event_number;
                g_left_click_state = count;
            }
        }
        number = button ? g_right_event_number : g_left_event_number;
        click = button ? g_right_click_state : g_left_click_state;
        type = button ? (down ? 3 : 4) : (down ? 1 : 2);
        sl_set_buttons();
    } else {
        return NULL;
    }
    SLEvent *e = sl_event_alloc();
    if (!e) return NULL;
    e->type = type;
    e->timestamp = now;
    sl_fill_common(e, in, wx, wy);
    e->flags = sl_modifier_flags() | 0x100;
    sl_event_set_int(e, 0, number);
    sl_event_set_int(e, 1, click);
    sl_event_set_dbl(e, 2, (g_left_down || g_right_down) ? 1.0 : 0.0);
    sl_event_set_int(e, 3, button);
    return e;
}

static SLEvent *sl_build_key(const AquaIpcMsg *in, double wx, double wy, char *chars, size_t chars_cap) {
    chars[0] = 0;
    /* Smithay reports XKB keycodes, which are evdev + 8. */
    if (in->w < 8 || in->w - 8 >= SL_KEYTABLE_COUNT) return NULL;
    unsigned code = in->w - 8;
    const AquaKey *key = &keys[code];
    if (!key->valid) return NULL;
    int down = in->arg0 != 0;
    uint32_t type = down ? 10 : 11;
    int is_caps = key->modifier == 0 && key->mac_code == 57;
    if (key->modifier) {
        g_mod_down[code] = down ? 1 : 0;
        type = 12;
    } else if (is_caps) {
        if (down) g_caps_on = !g_caps_on;
        type = 12;
    }
    uint64_t flags = sl_modifier_flags() | 0x100;
    uint16_t buf[SL_EVENT_UNI_MAX];
    unsigned n = 0;
    if (type != 12) {
        flags |= key->cgflags;
        int len = sl_translate_key(key->mac_code, flags, down, buf, SL_EVENT_UNI_MAX);
        if (len >= 0) {
            n = (unsigned)len;
        } else {
            uint16_t ch = ((flags & AQUA_FLAG_SHIFT) != 0) != ((flags & AQUA_FLAG_CAPS) != 0 &&
                          key->plain >= 'a' && key->plain <= 'z')
                              ? key->shifted : key->plain;
            if (ch) {
                buf[0] = ch;
                n = 1;
            }
        }
    }
    SLEvent *e = sl_event_alloc();
    if (!e) return NULL;
    e->type = type;
    sl_fill_common(e, in, wx, wy);
    e->flags = flags;
    sl_event_set_int(e, 8, 0);
    sl_event_set_int(e, 9, key->mac_code);
    sl_event_set_int(e, 10, SL_KEYBOARD_TYPE);
    if (n) {
        SLEventKeyboardSetUnicodeString(e, n, buf);
        sl_event_set_int(e, 77, buf[0] < 0x80 ? buf[0] : 0);
        sl_utf16_to_utf8(buf, n, chars, chars_cap);
    }
    return e;
}

SL_HIDDEN int sl_events_post_input(const AquaIpcMsg *in, double wx, double wy) {
    SLEvent *e;
    char chars[160];
    chars[0] = 0;
    if (in->op == AQUA_OP_KEYBOARD_KEY) {
        e = sl_build_key(in, wx, wy, chars, sizeof(chars));
    } else {
        e = sl_build_mouse(in, wx, wy);
    }
    if (!e) return 0;
    if (in->op != AQUA_OP_POINTER_MOTION) {
        SL_LOG_DEBUG("[skylight] native input type=%u wid=%u code=%u flags=0x%llx chars=%s point=(%.0f,%.0f)\n",
                e->type, in->wid, in->w, (unsigned long long)e->flags, chars, wx, wy);
    }
    sl_queue_push(e);
    return 1;
}

SL_HIDDEN int sl_events_button_down(void) { return g_left_down || g_right_down; }

/* ---- Keyboard layout selection (main thread only) ---- */

static const struct {
    const char *xkb;
    const char *id;
} k_layout_map[] = {
    {"us", "US"}, {"us:dvorak", "Dvorak"}, {"us:colemak", "Colemak"},
    {"us:intl", "USInternational-PC"}, {"gb", "British"}, {"de", "German"},
    {"de:nodeadkeys", "German"}, {"fr", "French"}, {"es", "Spanish-ISO"},
    {"it", "Italian-Pro"}, {"pt", "Portuguese"}, {"br", "Brazilian-ABNT2"},
    {"ch", "SwissGerman"}, {"ch:fr", "SwissFrench"}, {"be", "Belgian"},
    {"nl", "Dutch"}, {"se", "Swedish-Pro"}, {"no", "Norwegian"}, {"dk", "Danish"},
    {"fi", "Finnish"}, {"pl", "PolishPro"}, {"cz", "Czech"}, {"hu", "Hungarian"},
    {"ru", "Russian"},
};

static void sl_cfstr_to_buf(CFTypeRef s, char *out, size_t cap) {
    out[0] = 0;
    if (s && CFGetTypeID(s) == CFStringGetTypeID()) {
        if (!CFStringGetCString((CFStringRef)s, out, (CFIndex)cap, kCFStringEncodingUTF8)) out[0] = 0;
    }
}

SL_HIDDEN void sl_events_apply_keyboard_layout(const char *xkb) {
    typedef CFArrayRef (*list_fn)(CFDictionaryRef, Boolean);
    typedef int32_t (*status_fn)(CFTypeRef);
    typedef CFTypeRef (*copy_fn)(void);
    typedef CFTypeRef (*prop_fn)(CFTypeRef, CFStringRef);
    list_fn create_list = (list_fn)dlsym(RTLD_DEFAULT, "TISCreateInputSourceList");
    status_fn enable = (status_fn)dlsym(RTLD_DEFAULT, "TISEnableInputSource");
    status_fn select = (status_fn)dlsym(RTLD_DEFAULT, "TISSelectInputSource");
    copy_fn copy_current = (copy_fn)dlsym(RTLD_DEFAULT, "TISCopyCurrentKeyboardLayoutInputSource");
    prop_fn get_prop = (prop_fn)dlsym(RTLD_DEFAULT, "TISGetInputSourceProperty");
    CFStringRef *id_key = (CFStringRef *)dlsym(RTLD_DEFAULT, "kTISPropertyInputSourceID");
    CFStringRef *uchr_key = (CFStringRef *)dlsym(RTLD_DEFAULT, "kTISPropertyUnicodeKeyLayoutData");
    char wanted[128] = "";
    char current[128] = "";
    const char *wanted_suffix = NULL;
    for (size_t i = 0; i < sizeof(k_layout_map) / sizeof(k_layout_map[0]); i++) {
        if (!strcmp(xkb, k_layout_map[i].xkb)) {
            wanted_suffix = k_layout_map[i].id;
            break;
        }
    }
    if (wanted_suffix) snprintf(wanted, sizeof(wanted), "com.apple.keylayout.%s", wanted_suffix);
    if (!create_list || !get_prop || !copy_current || !id_key || !uchr_key || !*id_key || !*uchr_key) {
        SL_LOG_WARN("[skylight] keyboard layout xkb=%s TIS unavailable; US fallback\n", xkb);
        sl_set_uchr(NULL);
        return;
    }
    if (!wanted_suffix) {
        SL_LOG_WARN("[skylight] keyboard layout xkb=%s unknown; using current layout\n", xkb);
    }
    CFTypeRef found = NULL;
    CFArrayRef list = NULL;
    if (wanted_suffix) {
        CFStringRef want = CFStringCreateWithCString(kCFAllocatorDefault, wanted, kCFStringEncodingUTF8);
        CFDictionaryRef props = CFDictionaryCreate(kCFAllocatorDefault, (const void **)id_key,
                                                   (const void **)&want, 1, &kCFTypeDictionaryKeyCallBacks,
                                                   &kCFTypeDictionaryValueCallBacks);
        list = create_list(props, true);
        CFRelease(props);
        CFRelease(want);
        if (list && CFArrayGetCount(list) > 0) found = CFArrayGetValueAtIndex(list, 0);
        if (found) {
            int32_t e_status = enable ? enable(found) : -1;
            int32_t s_status = select ? select(found) : -1;
            SL_LOG_INFO("[skylight] TISEnableInputSource=%d TISSelectInputSource=%d for %s\n",
                    (int)e_status, (int)s_status, wanted);
        } else {
            SL_LOG_WARN("[skylight] TIS input source %s not found\n", wanted);
        }
    }
    CFTypeRef cur = copy_current();
    sl_cfstr_to_buf(cur ? get_prop(cur, *id_key) : NULL, current, sizeof(current));
    CFTypeRef data = cur ? get_prop(cur, *uchr_key) : NULL;
    if (found && wanted[0] && strcmp(wanted, current) != 0) {
        SL_LOG_WARN("[skylight] keyboard layout select failed; translating with %s\n", wanted);
        CFTypeRef fdata = get_prop(found, *uchr_key);
        if (fdata) data = fdata;
    }
    CFDataRef uchr = (data && CFGetTypeID(data) == CFDataGetTypeID()) ? (CFDataRef)data : NULL;
    sl_set_uchr(uchr);
    SL_LOG_INFO("[skylight] keyboard layout xkb=%s wanted=%s current=%s uchr=%ld\n", xkb,
            wanted[0] ? wanted : "(none)", current, uchr ? (long)CFDataGetLength(uchr) : -1L);
    if (cur) CFRelease(cur);
    if (list) CFRelease(list);
}
