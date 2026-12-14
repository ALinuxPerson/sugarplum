// Intel Big Sur WindowServer launch diagnostics. Preserve errno across all logging.
#define _DARWIN_C_SOURCE
#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOCFUnserialize.h>
#include <IOKit/IOKitLib.h>
#include <errno.h>
#include <mach/mach.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <os/log.h>
#include <servers/bootstrap.h>
#include <stdbool.h>
#include <xpc/xpc.h>
#include <unistd.h>

#define TRACE(...) do { int saved = errno; dprintf(2, "[ws] " __VA_ARGS__); errno = saved; } while (0)
#define HOOK(name) __attribute__((used, section("__DATA,__interpose"))) \
    static const struct { const void *replacement, *original; } hook_##name = { trace_##name, name }

static size_t trace_confstr(int key, char *buf, size_t len) {
    size_t result = confstr(key, buf, len);
    if (!result && key == _CS_DARWIN_USER_CACHE_DIR) {
        static const char cache[] = "/private/tmp/WindowServerCache/";
        TRACE("Darling returned no user cache directory, supplying %s\n", cache);
        if (buf && len) strlcpy(buf, cache, len);
        return sizeof(cache);
    }
    TRACE("confstr %#x -> %zu %s\n", key, result, result && len && buf ? buf : "");
    return result;
}
HOOK(confstr);

extern int sandbox_init_with_parameters(const char *, uint64_t, const char *const *, char **);
static int trace_sandbox_init_with_parameters(const char *profile, uint64_t flags,
                                               const char *const *params, char **error) {
    int result = sandbox_init_with_parameters(profile, flags, params, error);
    TRACE("sandbox %s -> %d errno=%d\n", profile, result, result ? errno : 0);
    return result;
}
HOOK(sandbox_init_with_parameters);

// Big Sur x86_64 WSInitialize tests EAX after passing four pointers and options.
// Inventory only. Pretending the session opened provides no HID events.
extern int IOHIDEventSystemOpen(void *, void *, void *, void *, uint32_t);
static int trace_IOHIDEventSystemOpen(void *system, void *callback, void *target,
                                      void *refcon, uint32_t options) {
    const char *skip = getenv("A4D_HARNESS_WS_SKIP_HID_OPEN");
    if (skip && !strcmp(skip, "1")) {
        TRACE("IOHIDEventSystemOpen synthetic success (no input)\n");
        return 1;
    }
    TRACE("IOHIDEventSystemOpen options=%#x\n", options);
    int result = IOHIDEventSystemOpen(system, callback, target, refcon, options);
    TRACE("IOHIDEventSystemOpen -> %d\n", result);
    return result;
}
HOOK(IOHIDEventSystemOpen);

// Big Sur GPUWranglerOpen tail-calls OpenWithTimeout(0), which polls forever.
// Request one 100 ms interval and let Apple's code handle the missing service.
extern void *GPUWranglerOpen(void);
extern void *GPUWranglerOpenWithTimeout(int64_t milliseconds);
static void *trace_GPUWranglerOpen(void) {
    const char *limit = getenv("A4D_HARNESS_WS_LIMIT_GPU_WAIT");
    void *handle = limit && !strcmp(limit, "1")
        ? GPUWranglerOpenWithTimeout(100) : GPUWranglerOpen();
    TRACE("GPUWranglerOpen -> %p\n", handle);
    return handle;
}
HOOK(GPUWranglerOpen);

// Reserve dead names for this probe only. Any unhandled Mach call fails
// immediately rather than reaching a real service or waiting for a reply.
static mach_port_t gpu_service, gpu_client;
__attribute__((constructor))
static void prepare_gpu_probe(void) {
    const char *fake = getenv("A4D_HARNESS_WS_FAKE_WRANGLER");
    if (!fake || strcmp(fake, "1")) return;
    if (mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_DEAD_NAME, &gpu_client) ||
        mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_DEAD_NAME, &gpu_service))
        TRACE("failed to reserve GPU probe port names\n");
}

#define FAKE_IOSURFACE_MAX 256
struct fake_iosurface {
    int in_use;
    uint32_t id;
    uint32_t seed;
    uint32_t width;
    uint32_t height;
    uint32_t bpr;
    uint32_t bpe;
    uint32_t pixfmt;
    uint64_t alloc;
    void *pixels;
    uint32_t *shared;
    uint8_t hdr[0x60];
};

static mach_port_t iosurf_service, iosurf_client;
static pthread_mutex_t iosurf_mu = PTHREAD_MUTEX_INITIALIZER;
static struct fake_iosurface fake_surfaces[FAKE_IOSURFACE_MAX];
static uint32_t iosurf_next_id = 1;

__attribute__((constructor))
static void prepare_iosurface_probe(void) {
    const char *fake = getenv("A4D_HARNESS_WS_FAKE_IOSURFACE");
    if (!fake || strcmp(fake, "1")) return;
    if (mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_DEAD_NAME, &iosurf_client) ||
        mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_DEAD_NAME, &iosurf_service))
        TRACE("failed to reserve IOSurface probe port names\n");
}

static int dict_val_eq_str(CFDictionaryRef dict, CFStringRef key, CFStringRef target) {
    CFTypeRef val = dict ? CFDictionaryGetValue(dict, key) : NULL;
    return val && CFGetTypeID(val) == CFStringGetTypeID() && CFEqual(val, target);
}

static uint32_t cf_dict_u32(CFDictionaryRef dict, CFStringRef key, uint32_t fallback) {
    CFTypeRef val = CFDictionaryGetValue(dict, key);
    if (!val || CFGetTypeID(val) != CFNumberGetTypeID())
        return fallback;
    int64_t n = 0;
    if (!CFNumberGetValue((CFNumberRef)val, kCFNumberSInt64Type, &n) || n <= 0)
        return fallback;
    return (uint32_t)n;
}

static void put_u16(uint8_t *dst, size_t off, uint16_t v) { memcpy(dst + off, &v, sizeof(v)); }
static void put_u32(uint8_t *dst, size_t off, uint32_t v) { memcpy(dst + off, &v, sizeof(v)); }
static void put_u64(uint8_t *dst, size_t off, uint64_t v) { memcpy(dst + off, &v, sizeof(v)); }

static struct fake_iosurface *find_fake_iosurface_locked(uint32_t id) {
    if (!id) return NULL;
    for (size_t i = 0; i < FAKE_IOSURFACE_MAX; i++) {
        if (fake_surfaces[i].in_use && fake_surfaces[i].id == id)
            return &fake_surfaces[i];
    }
    return NULL;
}

static uint8_t clamp_u8(unsigned v) { return v > 255U ? 255U : (uint8_t)v; }

static int sample_bgra_u32(const struct fake_iosurface *slot, uint32_t x, uint32_t y, uint32_t *out_px) {
    if (!slot || !slot->pixels || x >= slot->width || y >= slot->height)
        return 0;
    uint64_t off = (uint64_t)y * (uint64_t)slot->bpr + (uint64_t)x * 4ULL;
    if (off + 4ULL > slot->alloc)
        return 0;
    memcpy(out_px, (const uint8_t *)slot->pixels + off, sizeof(*out_px));
    return 1;
}

static void dump_iosurface_ppm_locked(const struct fake_iosurface *slot, const char *path, int composite_gray) {
    size_t row_bytes = (size_t)slot->width * 3U;
    uint8_t *rgb = (uint8_t *)malloc(row_bytes);
    if (!rgb) {
        TRACE("synthetic IOSurface dump malloc(%zu) failed for %s\n", row_bytes, path);
        return;
    }
    FILE *fp = fopen(path, "wb");
    if (!fp) {
        int err = errno;
        TRACE("synthetic IOSurface dump fopen(%s) failed errno=%d (%s)\n", path, err, strerror(err));
        free(rgb);
        return;
    }
    fprintf(fp, "P6\n%u %u\n255\n", slot->width, slot->height);
    const uint8_t *base = (const uint8_t *)slot->pixels;
    size_t wrote_rows = 0;
    for (uint32_t y = 0; y < slot->height; y++) {
        uint64_t row_off = (uint64_t)y * (uint64_t)slot->bpr;
        uint64_t avail = row_off < slot->alloc ? slot->alloc - row_off : 0ULL;
        uint64_t max_w = avail / 4ULL;
        uint32_t safe_w = (uint64_t)slot->width < max_w ? slot->width : (uint32_t)max_w;
        const uint8_t *row = base + row_off;
        for (uint32_t x = 0; x < safe_w; x++) {
            uint8_t b = row[(size_t)x * 4U + 0U];
            uint8_t g = row[(size_t)x * 4U + 1U];
            uint8_t r = row[(size_t)x * 4U + 2U];
            uint8_t a = row[(size_t)x * 4U + 3U];
            if (composite_gray) {
                unsigned bg = ((255U - (unsigned)a) * 220U) / 255U;
                rgb[(size_t)x * 3U + 0U] = clamp_u8((unsigned)r + bg);
                rgb[(size_t)x * 3U + 1U] = clamp_u8((unsigned)g + bg);
                rgb[(size_t)x * 3U + 2U] = clamp_u8((unsigned)b + bg);
            } else {
                rgb[(size_t)x * 3U + 0U] = r;
                rgb[(size_t)x * 3U + 1U] = g;
                rgb[(size_t)x * 3U + 2U] = b;
            }
        }
        for (uint32_t x = safe_w; x < slot->width; x++) {
            uint8_t fill = composite_gray ? 220U : 0U;
            rgb[(size_t)x * 3U + 0U] = fill;
            rgb[(size_t)x * 3U + 1U] = fill;
            rgb[(size_t)x * 3U + 2U] = fill;
        }
        if (fwrite(rgb, 1, row_bytes, fp) != row_bytes)
            break;
        wrote_rows++;
    }
    int f_err = ferror(fp);
    fclose(fp);
    free(rgb);
    TRACE("synthetic IOSurface dumped id=%u %ux%u comp=%d path=%s rows=%zu/%u err=%d\n",
          slot->id, slot->width, slot->height, composite_gray, path, wrote_rows, slot->height, f_err);
}

static void log_fake_iosurface_pixels_locked(const char *op, const struct fake_iosurface *slot) {
    if (!slot || !slot->pixels || !slot->width || !slot->height || !slot->bpr || !slot->alloc)
        return;
    const uint8_t *base = (const uint8_t *)slot->pixels;
    if (slot->bpe == 4) {
        size_t nonzero_px = 0;
        uint32_t first_x = 0, first_y = 0, first_val = 0;
        int has_first = 0;
        for (uint32_t y = 0; y < slot->height; y++) {
            uint64_t row_off = (uint64_t)y * (uint64_t)slot->bpr;
            if (row_off >= slot->alloc)
                break;
            uint64_t avail = slot->alloc - row_off;
            uint64_t max_w = avail / 4ULL;
            uint32_t w = (uint64_t)slot->width < max_w ? slot->width : (uint32_t)max_w;
            const uint8_t *row = base + row_off;
            for (uint32_t x = 0; x < w; x++) {
                uint32_t px = 0;
                memcpy(&px, row + (size_t)x * 4, sizeof(px));
                if (px != 0) {
                    if (!has_first) {
                        first_x = x;
                        first_y = y;
                        first_val = px;
                        has_first = 1;
                    }
                    nonzero_px++;
                }
            }
        }
        TRACE("synthetic IOSurface %s id=%u %ux%u bpe=%u nonzero_px=%zu first=(%u,%u,0x%08x)\n",
              op, slot->id, slot->width, slot->height, slot->bpe, nonzero_px, first_x, first_y, first_val);
        if (nonzero_px > 0) {
            static const uint32_t pts[][2] = {
                {120U, 90U}, {280U, 90U}, {120U, 190U}, {280U, 190U},
                {80U, 50U}, {240U, 50U}, {80U, 150U}, {240U, 150U},
            };
            for (size_t i = 0; i < sizeof(pts) / sizeof(pts[0]); i++) {
                uint32_t px = 0;
                if (sample_bgra_u32(slot, pts[i][0], pts[i][1], &px)) {
                    TRACE("synthetic IOSurface %s id=%u sample(%u,%u)=0x%08x\n",
                          op, slot->id, pts[i][0], pts[i][1], px);
                }
            }
            if (!strcmp(op, "release")) {
                const char *dir = getenv("A4D_HARNESS_WS_DUMP_IOSURFACE_DIR");
                if (dir && *dir != '\0' && slot->width <= 4096U && slot->height <= 4096U) {
                    char path[1024];
                    snprintf(path, sizeof(path), "%s/iosurface-%u-%ux%u.ppm",
                             dir, slot->id, slot->width, slot->height);
                    dump_iosurface_ppm_locked(slot, path, 0);
                    snprintf(path, sizeof(path), "%s/iosurface-%u-%ux%u-comp.ppm",
                             dir, slot->id, slot->width, slot->height);
                    dump_iosurface_ppm_locked(slot, path, 1);
                }
            }
        }
        return;
    }

    size_t nonzero_bytes = 0;
    uint64_t first_off = 0;
    uint8_t first_byte = 0;
    int has_first = 0;
    uint32_t bpe = slot->bpe ? slot->bpe : 1U;
    for (uint32_t y = 0; y < slot->height; y++) {
        uint64_t row_off = (uint64_t)y * (uint64_t)slot->bpr;
        if (row_off >= slot->alloc)
            break;
        uint64_t avail = slot->alloc - row_off;
        uint64_t row_bytes = (uint64_t)slot->width * (uint64_t)bpe;
        if (row_bytes > avail)
            row_bytes = avail;
        const uint8_t *row = base + row_off;
        for (uint64_t i = 0; i < row_bytes; i++) {
            if (row[i] != 0) {
                if (!has_first) {
                    first_off = row_off + i;
                    first_byte = row[i];
                    has_first = 1;
                }
                nonzero_bytes++;
            }
        }
    }
    TRACE("synthetic IOSurface %s id=%u %ux%u bpe=%u nonzero_bytes=%zu first_off=%llu val=%#x\n",
          op, slot->id, slot->width, slot->height, slot->bpe, nonzero_bytes,
          (unsigned long long)first_off, (unsigned)first_byte);
}

static kern_return_t handle_fake_iosurface_method(uint32_t selector,
    const uint64_t *in, uint32_t count, const void *data, size_t size,
    uint64_t *out, uint32_t *outCount, void *outData, size_t *outSize) {
    switch (selector) {
    case 0xd: {
        if (!outData || !outSize || *outSize < 24)
            return kIOReturnBadArgument;
        uint8_t *buf = (uint8_t *)outData;
        memset(buf, 0, 24);
        put_u32(buf, 0x00, 15U);    // bpr alignment - 1 (16-byte aligned)
        put_u32(buf, 0x04, 0U);     // width alignment - 1 (1-pixel aligned)
        put_u32(buf, 0x08, 16384U); // maxWidth
        put_u32(buf, 0x0c, 16384U); // maxHeight
        put_u32(buf, 0x10, 65536U); // maxBPR
        put_u16(buf, 0x16, 1U);     // version = 1
        *outSize = 24;
        TRACE("synthetic IOSurface get_limits rc=0\n");
        return KERN_SUCCESS;
    }
    case 0x0: {
        if (!data || size == 0 || !outData || !outSize || *outSize < 0x60)
            return kIOReturnBadArgument;
        CFTypeRef obj = IOCFUnserializeWithSize((const char *)data, size, kCFAllocatorDefault, 0, NULL);
        if (!obj || CFGetTypeID(obj) != CFDictionaryGetTypeID()) {
            if (obj) CFRelease(obj);
            return kIOReturnBadArgument;
        }
        CFDictionaryRef dict = (CFDictionaryRef)obj;
        uint32_t width = cf_dict_u32(dict, CFSTR("IOSurfaceWidth"), 1);
        uint32_t height = cf_dict_u32(dict, CFSTR("IOSurfaceHeight"), 1);
        uint32_t bpe = cf_dict_u32(dict, CFSTR("IOSurfaceBytesPerElement"), 4);
        uint32_t min_bpr = width * bpe;
        uint32_t bpr = cf_dict_u32(dict, CFSTR("IOSurfaceBytesPerRow"), (min_bpr + 15U) & ~15U);
        if (bpr < min_bpr) bpr = min_bpr;
        uint64_t min_alloc = (uint64_t)bpr * (uint64_t)height;
        uint64_t alloc = cf_dict_u32(dict, CFSTR("IOSurfaceAllocSize"),
                                     min_alloc > UINT32_MAX ? UINT32_MAX : (uint32_t)min_alloc);
        if (alloc < min_alloc) alloc = min_alloc;
        uint32_t pixfmt = cf_dict_u32(dict, CFSTR("IOSurfacePixelFormat"), 0x42475241U);
        CFRelease(obj);

        alloc = (alloc + 4095ULL) & ~4095ULL;
        if (alloc == 0) alloc = 4096ULL;
        if (alloc > (256ULL * 1024 * 1024))
            return kIOReturnNoMemory;

        void *pixels = NULL;
        if (posix_memalign(&pixels, 4096, (size_t)alloc) != 0 || !pixels)
            return kIOReturnNoMemory;
        memset(pixels, 0, (size_t)alloc);

        uint32_t *shared = (uint32_t *)calloc(64, sizeof(uint32_t));
        if (!shared) {
            free(pixels);
            return kIOReturnNoMemory;
        }

        pthread_mutex_lock(&iosurf_mu);
        struct fake_iosurface *slot = NULL;
        for (size_t i = 0; i < FAKE_IOSURFACE_MAX; i++) {
            if (!fake_surfaces[i].in_use) {
                slot = &fake_surfaces[i];
                break;
            }
        }
        if (!slot) {
            pthread_mutex_unlock(&iosurf_mu);
            free(shared);
            free(pixels);
            return kIOReturnNoResources;
        }
        memset(slot, 0, sizeof(*slot));
        slot->in_use = 1;
        slot->id = iosurf_next_id++;
        if (iosurf_next_id == 0) iosurf_next_id = 1;
        slot->seed = 1;
        slot->width = width;
        slot->height = height;
        slot->bpr = bpr;
        slot->bpe = bpe;
        slot->pixfmt = pixfmt;
        slot->alloc = alloc;
        slot->pixels = pixels;
        slot->shared = shared;
        put_u64(slot->hdr, 0x00, (uint64_t)(uintptr_t)pixels);
        put_u64(slot->hdr, 0x08, (uint64_t)(uintptr_t)shared);
        put_u32(slot->hdr, 0x18, slot->id);
        put_u32(slot->hdr, 0x1c, (uint32_t)alloc);
        put_u32(slot->hdr, 0x20, width);
        put_u32(slot->hdr, 0x24, height);
        put_u32(slot->hdr, 0x28, bpr);
        put_u32(slot->hdr, 0x2c, 0U);
        put_u32(slot->hdr, 0x30, pixfmt);
        put_u32(slot->hdr, 0x38, 0U);
        put_u16(slot->hdr, 0x40, (uint16_t)bpe);
        slot->hdr[0x42] = 1U;
        slot->hdr[0x43] = 1U;
        put_u32(slot->hdr, 0x48, slot->seed);
        put_u32(slot->hdr, 0x50, 0U);
        memset(outData, 0, *outSize);
        memcpy(outData, slot->hdr, 0x60);
        uint32_t id = slot->id;
        pthread_mutex_unlock(&iosurf_mu);

        TRACE("synthetic IOSurface create id=%u %ux%u bpr=%u bpe=%u fmt=%#x alloc=%llu addr=%p\n",
              id, width, height, bpr, bpe, pixfmt, (unsigned long long)alloc, pixels);
        return KERN_SUCCESS;
    }
    case 0x1: {
        uint32_t id = (count >= 1 && in) ? (uint32_t)in[0] : 0U;
        pthread_mutex_lock(&iosurf_mu);
        struct fake_iosurface *slot = find_fake_iosurface_locked(id);
        if (slot) {
            log_fake_iosurface_pixels_locked("release", slot);
            free(slot->pixels);
            free(slot->shared);
            memset(slot, 0, sizeof(*slot));
        }
        pthread_mutex_unlock(&iosurf_mu);
        return KERN_SUCCESS;
    }
    case 0x2: {
        if (!data || size < 8 || !outData || !outSize || *outSize < 0x60)
            return kIOReturnBadArgument;
        uint32_t id = 0;
        memcpy(&id, data, sizeof(id));
        pthread_mutex_lock(&iosurf_mu);
        struct fake_iosurface *slot = find_fake_iosurface_locked(id);
        if (!slot) {
            pthread_mutex_unlock(&iosurf_mu);
            return kIOReturnNotFound;
        }
        memset(outData, 0, *outSize);
        memcpy(outData, slot->hdr, 0x60);
        pthread_mutex_unlock(&iosurf_mu);
        return KERN_SUCCESS;
    }
    case 0x3: {
        if (!data || size < 8)
            return kIOReturnBadArgument;
        uint32_t id = 0, options = 0;
        memcpy(&id, data, sizeof(id));
        memcpy(&options, (const uint8_t *)data + 4, sizeof(options));
        pthread_mutex_lock(&iosurf_mu);
        struct fake_iosurface *slot = find_fake_iosurface_locked(id);
        if (!slot) {
            pthread_mutex_unlock(&iosurf_mu);
            return kIOReturnNotFound;
        }
        if (!(options & 1U)) {
            slot->seed++;
            put_u32(slot->hdr, 0x48, slot->seed);
        }
        if (outData && outSize && *outSize >= 4) {
            put_u32((uint8_t *)outData, 0, slot->seed);
            *outSize = 4;
        }
        log_fake_iosurface_pixels_locked("unlock", slot);
        pthread_mutex_unlock(&iosurf_mu);
        return KERN_SUCCESS;
    }
    case 0x9: {
        if (data && size >= 4) {
            uint32_t id = 0;
            memcpy(&id, data, sizeof(id));
            pthread_mutex_lock(&iosurf_mu);
            struct fake_iosurface *slot = find_fake_iosurface_locked(id);
            if (slot && slot->shared) {
                slot->shared[6]++;
                if (outData && outSize && *outSize >= 4) {
                    put_u32((uint8_t *)outData, 0, slot->shared[6]);
                    *outSize = 4;
                }
            }
            pthread_mutex_unlock(&iosurf_mu);
        }
        return KERN_SUCCESS;
    }
    case 0xa:
        TRACE("synthetic IOSurface copy_value\n");
        return kIOReturnNotFound;
    case 0xb:
    case 0xe:
    case 0xf:
        return KERN_SUCCESS;
    case 0x14:
    case 0x20:
        if (out && outCount && *outCount >= 1) {
            out[0] = 0;
            *outCount = 1;
        }
        return KERN_SUCCESS;
    default:
        TRACE("synthetic IOSurface unhandled selector=%#x inputs=%u bytes=%zu outputs=%u bytes=%zu\n",
              selector, count, size, outCount ? *outCount : 0U, outSize ? *outSize : 0UL);
        return kIOReturnUnsupported;
    }
}

static CFMutableDictionaryRef trace_IOServiceMatching(const char *name) {
    TRACE("IOServiceMatching %s\n", name);
    return IOServiceMatching(name);
}
HOOK(IOServiceMatching);

static CFMutableDictionaryRef trace_IOServiceNameMatching(const char *name) {
    TRACE("IOServiceNameMatching %s\n", name);
    return IOServiceNameMatching(name);
}
HOOK(IOServiceNameMatching);

static io_service_t trace_IOServiceGetMatchingService(mach_port_t main, CFDictionaryRef match) {
    // Matching consumes the dictionary. Inspect its class/name before forwarding.
    if (iosurf_service && match &&
        (dict_val_eq_str(match, CFSTR(kIONameMatchKey), CFSTR("IOSurfaceRoot")) ||
         dict_val_eq_str(match, CFSTR(kIOProviderClassKey), CFSTR("IOSurfaceRoot")))) {
        CFRelease(match);
        mach_port_mod_refs(mach_task_self(), iosurf_service, MACH_PORT_RIGHT_DEAD_NAME, 1);
        TRACE("synthetic IOSurfaceRoot service=%u\n", iosurf_service);
        return iosurf_service;
    }
    int fake = gpu_service && dict_val_eq_str(match, CFSTR(kIOProviderClassKey), CFSTR("AppleGPUWrangler"));
    io_service_t service = IOServiceGetMatchingService(main, match);
    if (fake && !service) {
        TRACE("synthetic AppleGPUWrangler service=%u\n", gpu_service);
        return gpu_service;
    }
    TRACE("IOServiceGetMatchingService -> %u\n", service);
    return service;
}
HOOK(IOServiceGetMatchingService);

static kern_return_t trace_IOServiceGetMatchingServices(mach_port_t main, CFDictionaryRef match,
                                                        io_iterator_t *iterator) {
    kern_return_t rc = IOServiceGetMatchingServices(main, match, iterator);
    TRACE("IOServiceGetMatchingServices rc=%#x iterator=%u\n", rc, rc ? 0 : *iterator);
    return rc;
}
HOOK(IOServiceGetMatchingServices);

static io_object_t trace_IOIteratorNext(io_iterator_t iterator) {
    io_object_t obj = IOIteratorNext(iterator);
    TRACE("IOIteratorNext iterator=%u -> %u\n", iterator, obj);
    return obj;
}
HOOK(IOIteratorNext);

static kern_return_t trace_IOServiceOpen(io_service_t service, task_port_t task,
                                         uint32_t type, io_connect_t *port) {
    if (service && service == gpu_service) {
        if (type != 0) return kIOReturnUnsupported;
        TRACE("synthetic IOServiceOpen type=%u client=%u\n", type, gpu_client);
        *port = gpu_client;
        return gpu_client ? KERN_SUCCESS : KERN_FAILURE;
    }
    if (service && service == iosurf_service) {
        if (type != 0) return kIOReturnUnsupported;
        if (iosurf_client)
            mach_port_mod_refs(mach_task_self(), iosurf_client, MACH_PORT_RIGHT_DEAD_NAME, 1);
        TRACE("synthetic IOSurfaceRoot IOServiceOpen type=%u client=%u\n", type, iosurf_client);
        *port = iosurf_client;
        return iosurf_client ? KERN_SUCCESS : KERN_FAILURE;
    }
    kern_return_t rc = IOServiceOpen(service, task, type, port);
    TRACE("IOServiceOpen service=%u type=%u rc=%#x port=%u\n", service, type, rc, rc ? 0 : *port);
    return rc;
}
HOOK(IOServiceOpen);

static kern_return_t trace_IOServiceAddInterestNotification(IONotificationPortRef notify,
    io_service_t service, const io_name_t interest, IOServiceInterestCallback callback,
    void *context, io_object_t *notification) {
    if (service && service == gpu_service && !strcmp(interest, kIOGeneralInterest)) {
        // Model a static GPU configuration. No change callbacks are delivered.
        kern_return_t rc = mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_DEAD_NAME,
                                              notification);
        TRACE("synthetic GPUWrangler %s rc=%#x\n", interest, rc);
        return rc;
    }
    kern_return_t rc = IOServiceAddInterestNotification(notify, service, interest, callback,
                                                       context, notification);
    TRACE("IOServiceAddInterestNotification service=%u %s rc=%#x\n", service, interest, rc);
    return rc;
}
HOOK(IOServiceAddInterestNotification);

static kern_return_t trace_IOConnectCallMethod(mach_port_t port, uint32_t selector,
    const uint64_t *in, uint32_t count, const void *data, size_t size,
    uint64_t *out, uint32_t *outCount, void *outData, size_t *outSize) {
    // Failed waits can retry millions of times. Report the first call and
    // powers of two for consecutive repeats on each thread.
    static _Thread_local uint32_t last_port, last_selector;
    static _Thread_local uint64_t calls;
    if (last_port != port || last_selector != selector) {
        last_port = port;
        last_selector = selector;
        calls = 0;
    }
    ++calls;
    int log_call = !(calls & (calls - 1));
    if (log_call)
        TRACE("IOConnectCallMethod calls=%llu port=%u selector=%#x inputs=%u bytes=%zu outputs=%u bytes=%zu\n",
              calls, port, selector, count, size, outCount ? *outCount : 0, outSize ? *outSize : 0);
    if (port && port == gpu_client) {
        // GPUWranglerOpenWithTimeout in 20G1443 passes one in-place word.
        const uint32_t version = 0x47570002;
        if (selector == 0xa0000001 && !count && !outCount && data && data == outData &&
            size == sizeof(version) && outSize && *outSize == size &&
            !memcmp(data, &version, size)) {
            TRACE("synthetic GPUWrangler handshake %#x\n", version);
            return KERN_SUCCESS;
        }
        // GPUWranglerWaitForPublish retries until success or its deadline.
        if (selector == 0xa0000004 && !count && data && size == 8 && !outData && !outCount)
            return KERN_SUCCESS;
        return kIOReturnUnsupported;
    }
    if (port && port == iosurf_client)
        return handle_fake_iosurface_method(selector, in, count, data, size, out, outCount, outData, outSize);
    kern_return_t rc = IOConnectCallMethod(port, selector, in, count, data, size, out, outCount, outData, outSize);
    if (log_call)
        TRACE("IOConnectCallMethod calls=%llu port=%u selector=%#x rc=%#x outputs=%u bytes=%zu\n",
              calls, port, selector, rc, outCount ? *outCount : 0, outSize ? *outSize : 0);
    return rc;
}
HOOK(IOConnectCallMethod);

static xpc_connection_t trace_xpc_connection_create_mach_service(const char *name,
    dispatch_queue_t queue, uint64_t flags) {
    TRACE("XPC %s flags=%llu\n", name, flags);
    return xpc_connection_create_mach_service(name, queue, flags);
}
HOOK(xpc_connection_create_mach_service);

#define BOOTSTRAP(name) \
    static kern_return_t trace_##name(mach_port_t bp, const name_t service, mach_port_t *port) { \
        TRACE(#name " %s\n", service); \
        kern_return_t rc = name(bp, service, port); \
        TRACE(#name " %s rc=%#x port=%u\n", service, rc, rc ? 0 : *port); \
        return rc; \
    } \
    HOOK(name)
BOOTSTRAP(bootstrap_look_up);
BOOTSTRAP(bootstrap_check_in);

extern kern_return_t bootstrap_look_up2(mach_port_t bp, const name_t service,
                                        mach_port_t *port, pid_t target_pid, uint64_t flags);
static kern_return_t trace_bootstrap_look_up2(mach_port_t bp, const name_t service,
                                              mach_port_t *port, pid_t target_pid, uint64_t flags) {
    kern_return_t rc = bootstrap_look_up2(bp, service, port, target_pid, flags);
    TRACE("bootstrap_look_up2 %s pid=%d flags=%#llx rc=%#x port=%u\n",
          service, (int)target_pid, (unsigned long long)flags, rc, rc ? 0 : *port);
    return rc;
}
HOOK(bootstrap_look_up2);

static kern_return_t trace_mach_port_construct(ipc_space_t task,
                                               mach_port_options_ptr_t options,
                                               mach_port_context_t context,
                                               mach_port_name_t *name) {
    const char *strip = getenv("A4D_HARNESS_WS_STRIP_TG_TRACKING");
    if (strip && !strcmp(strip, "1") && options && (options->flags & MPO_TG_BLOCK_TRACKING)) {
        mach_port_options_t copy = *options;
        copy.flags &= ~(uint32_t)MPO_TG_BLOCK_TRACKING;
        copy.work_interval_port = MACH_PORT_NULL;
        kern_return_t rc = mach_port_construct(task, &copy, context, name);
        TRACE("mach_port_construct stripped MPO_TG_BLOCK_TRACKING (%#x -> %#x) rc=%#x port=%u\n",
              (unsigned)options->flags, (unsigned)copy.flags, rc, rc ? 0 : (name ? *name : 0));
        return rc;
    }
    kern_return_t rc = mach_port_construct(task, options, context, name);
    if (rc != KERN_SUCCESS) {
        TRACE("mach_port_construct flags=%#x rc=%#x\n",
              options ? (unsigned)options->flags : 0U, rc);
    }
    return rc;
}
HOOK(mach_port_construct);

extern kern_return_t mk_timer_arm(mach_port_name_t name, uint64_t expire_time);
extern kern_return_t mk_timer_arm_leeway(mach_port_name_t name, uint64_t mk_timer_flags,
                                         uint64_t mk_timer_expire_time, uint64_t mk_timer_leeway);
static kern_return_t trace_mk_timer_arm_leeway(mach_port_name_t name, uint64_t mk_timer_flags,
                                               uint64_t mk_timer_expire_time, uint64_t mk_timer_leeway) {
    static _Thread_local uint64_t calls;
    const char *fix = getenv("A4D_HARNESS_WS_FIX_MK_TIMER");
    if (fix && !strcmp(fix, "1")) {
        ++calls;
        kern_return_t rc = mk_timer_arm(name, mk_timer_expire_time);
        if (!(calls & (calls - 1))) {
            TRACE("mk_timer_arm_leeway->mk_timer_arm calls=%llu port=%u flags=%llu expire=%llu arm_rc=%#x\n",
                  calls, (unsigned)name, (unsigned long long)mk_timer_flags,
                  (unsigned long long)mk_timer_expire_time, rc);
        }
        return rc;
    }
    return mk_timer_arm_leeway(name, mk_timer_flags, mk_timer_expire_time, mk_timer_leeway);
}
HOOK(mk_timer_arm_leeway);

typedef struct __SecTask *SecTaskRef;
extern CFTypeRef SecTaskCopyValueForEntitlement(SecTaskRef task, CFStringRef entitlement, CFErrorRef *error);
static CFTypeRef trace_SecTaskCopyValueForEntitlement(SecTaskRef task, CFStringRef entitlement, CFErrorRef *error) {
    char name[256] = "(null)";
    if (entitlement && !CFStringGetCString(entitlement, name, sizeof(name), kCFStringEncodingUTF8))
        strlcpy(name, "(non-utf8)", sizeof(name));
    const char *allow = getenv("A4D_HARNESS_WS_ALLOW_SESSION");
    if (allow && !strcmp(allow, "1") && entitlement &&
        CFEqual(entitlement, CFSTR("com.apple.private.sessionmanager"))) {
        TRACE("SecTaskCopyValueForEntitlement %s -> synthetic true (probe only)\n", name);
        if (error) *error = NULL;
        return CFRetain(kCFBooleanTrue);
    }
    CFTypeRef val = SecTaskCopyValueForEntitlement(task, entitlement, error);
    TRACE("SecTaskCopyValueForEntitlement %s -> %p\n", name, val);
    return val;
}
HOOK(SecTaskCopyValueForEntitlement);

static _Thread_local int in_os_log;

static int oslog_tracing_enabled(void) {
    const char *v = getenv("A4D_HARNESS_WS_LOG_OSLOG");
    return v && !strcmp(v, "1");
}

static bool trace_os_log_type_enabled(os_log_t oslog, os_log_type_t type) {
    if (!oslog)
        return false;
    if (oslog_tracing_enabled() && type != OS_LOG_TYPE_DEBUG)
        return true;
    return os_log_type_enabled(oslog, type);
}
HOOK(os_log_type_enabled);

#define OSLOG_HOOK(name) \
    static void trace_##name(void *dso, os_log_t log, os_log_type_t type, \
                             const char *format, uint8_t *buf, uint32_t size) { \
        static _Thread_local const char *last_fmt; \
        static _Thread_local os_log_type_t last_type; \
        static _Thread_local uint64_t calls; \
        if (oslog_tracing_enabled() && !in_os_log && format) { \
            if (last_fmt != format || last_type != type) { \
                last_fmt = format; \
                last_type = type; \
                calls = 0; \
            } \
            ++calls; \
            if (!(calls & (calls - 1))) { \
                in_os_log = 1; \
                TRACE(#name " calls=%llu type=%#x %s\n", calls, (unsigned)type, format); \
                in_os_log = 0; \
            } \
        } \
        if (log) \
            name(dso, log, type, format, buf, size); \
    } \
    HOOK(name)
OSLOG_HOOK(_os_log_impl);
OSLOG_HOOK(_os_log_error_impl);
OSLOG_HOOK(_os_log_fault_impl);

#include <execinfo.h>
static void trace_exit(int status) {
    void *frames[16];
    TRACE("exit %d\n", status);
    backtrace_symbols_fd(frames, backtrace(frames, 16), 2);
    exit(status);
}
HOOK(exit);

static void trace__exit(int status) {
    TRACE("_exit %d caller=%p\n", status, __builtin_return_address(0));
    _exit(status);
}
HOOK(_exit);
