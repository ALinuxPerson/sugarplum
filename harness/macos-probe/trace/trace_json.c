// sugarplum-trace: JSON buffer and CoreFoundation -> JSON encoder.
#include "trace.h"

#include <CoreGraphics/CoreGraphics.h>
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void jb_init(jbuf *b) {
    b->buf = b->inl;
    b->len = 0;
    b->cap = sizeof(b->inl);
    b->oom = false;
    b->inl[0] = 0;
}

void jb_free(jbuf *b) {
    if (b->buf != b->inl) {
        free(b->buf);
    }
    b->buf = b->inl;
    b->cap = sizeof(b->inl);
    b->len = 0;
}

static bool jb_reserve(jbuf *b, size_t extra) {
    if (b->oom) {
        return false;
    }
    if (b->len + extra + 1 <= b->cap) {
        return true;
    }
    size_t ncap = b->cap * 2;
    while (ncap < b->len + extra + 1) {
        ncap *= 2;
    }
    char *nb = (char *)malloc(ncap);
    if (!nb) {
        b->oom = true;
        return false;
    }
    memcpy(nb, b->buf, b->len);
    if (b->buf != b->inl) {
        free(b->buf);
    }
    b->buf = nb;
    b->cap = ncap;
    return true;
}

void jb_raw(jbuf *b, const char *s) {
    size_t n = strlen(s);
    if (!jb_reserve(b, n)) {
        return;
    }
    memcpy(b->buf + b->len, s, n);
    b->len += n;
    b->buf[b->len] = 0;
}

void jb_printf(jbuf *b, const char *fmt, ...) {
    char tmp[512];
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(tmp, sizeof(tmp), fmt, ap);
    va_end(ap);
    if (n < 0) {
        return;
    }
    if ((size_t)n < sizeof(tmp)) {
        jb_raw(b, tmp);
        return;
    }
    char *big = (char *)malloc((size_t)n + 1);
    if (!big) {
        b->oom = true;
        return;
    }
    va_start(ap, fmt);
    vsnprintf(big, (size_t)n + 1, fmt, ap);
    va_end(ap);
    jb_raw(b, big);
    free(big);
}

void jb_str(jbuf *b, const char *s) {
    if (!s) {
        jb_raw(b, "null");
        return;
    }
    jb_raw(b, "\"");
    for (const unsigned char *p = (const unsigned char *)s; *p; ++p) {
        switch (*p) {
        case '"': jb_raw(b, "\\\""); break;
        case '\\': jb_raw(b, "\\\\"); break;
        case '\n': jb_raw(b, "\\n"); break;
        case '\r': jb_raw(b, "\\r"); break;
        case '\t': jb_raw(b, "\\t"); break;
        default:
            if (*p < 0x20) {
                jb_printf(b, "\\u%04x", *p);
            } else {
                char one[2] = {(char)*p, 0};
                jb_raw(b, one);
            }
        }
    }
    jb_raw(b, "\"");
}

void jb_double(jbuf *b, double v) {
    if (isfinite(v)) {
        jb_printf(b, "%.17g", v);
    } else {
        jb_str(b, isnan(v) ? "nan" : (v < 0 ? "-inf" : "inf"));
    }
}

void jb_hex(jbuf *b, uint64_t v) { jb_printf(b, "\"0x%llx\"", (unsigned long long)v); }

static void jb_cfstring(jbuf *b, CFStringRef s) {
    CFIndex max = CFStringGetMaximumSizeForEncoding(CFStringGetLength(s), kCFStringEncodingUTF8) + 1;
    char *tmp = (char *)malloc((size_t)max);
    if (!tmp) {
        b->oom = true;
        return;
    }
    if (CFStringGetCString(s, tmp, max, kCFStringEncodingUTF8)) {
        jb_str(b, tmp);
    } else {
        jb_str(b, "<unencodable>");
    }
    free(tmp);
}

void jb_cf_description(jbuf *b, CFTypeRef cf) {
    if (!cf) {
        jb_raw(b, "null");
        return;
    }
    CFStringRef d = CFCopyDescription(cf);
    if (!d) {
        jb_raw(b, "null");
        return;
    }
    jb_cfstring(b, d);
    CFRelease(d);
}

static void jb_color(jbuf *b, CGColorRef c) {
    size_t n = CGColorGetNumberOfComponents(c);
    const CGFloat *comp = CGColorGetComponents(c);
    jb_raw(b, "{\"cgcolor\":{\"space\":");
    CGColorSpaceRef sp = CGColorGetColorSpace(c);
    CFStringRef name = sp ? CGColorSpaceCopyName(sp) : NULL;
    if (name) {
        jb_cfstring(b, name);
        CFRelease(name);
    } else {
        jb_raw(b, "null");
    }
    jb_raw(b, ",\"components\":[");
    for (size_t i = 0; i < n; ++i) {
        if (i) {
            jb_raw(b, ",");
        }
        jb_double(b, comp[i]);
    }
    jb_printf(b, "],\"alpha\":");
    jb_double(b, CGColorGetAlpha(c));
    jb_raw(b, "}}");
}

static void jb_data(jbuf *b, CFDataRef d, const char *key) {
    CFIndex n = CFDataGetLength(d);
    const uint8_t *p = CFDataGetBytePtr(d);
    // menuBarMenuTitlesArray entries are CGRects: four little-endian doubles.
    if (n == 32 && key && strstr(key, "Titles")) {
        double r[4];
        memcpy(r, p, 32);
        jb_raw(b, "{\"rect\":{\"x\":");
        jb_double(b, r[0]);
        jb_raw(b, ",\"y\":");
        jb_double(b, r[1]);
        jb_raw(b, ",\"w\":");
        jb_double(b, r[2]);
        jb_raw(b, ",\"h\":");
        jb_double(b, r[3]);
        jb_raw(b, "}}");
        return;
    }
    jb_printf(b, "{\"data\":{\"len\":%ld,\"hex\":\"", (long)n);
    CFIndex lim = n > 128 ? 128 : n;
    for (CFIndex i = 0; i < lim; ++i) {
        jb_printf(b, "%02x", p[i]);
    }
    jb_raw(b, "\"}}");
}

typedef struct {
    jbuf *b;
    int depth;
    int n;
} dict_ctx;

static void dict_apply(const void *k, const void *v, void *ctxp) {
    dict_ctx *ctx = (dict_ctx *)ctxp;
    if (ctx->n++) {
        jb_raw(ctx->b, ",");
    }
    char keybuf[256] = "?";
    if (k && CFGetTypeID(k) == CFStringGetTypeID()) {
        if (!CFStringGetCString((CFStringRef)k, keybuf, sizeof(keybuf), kCFStringEncodingUTF8)) {
            strcpy(keybuf, "<long-key>");
        }
    } else if (k) {
        CFStringRef d = CFCopyDescription((CFTypeRef)k);
        if (d) {
            CFStringGetCString(d, keybuf, sizeof(keybuf), kCFStringEncodingUTF8);
            CFRelease(d);
        }
    }
    jb_str(ctx->b, keybuf);
    jb_raw(ctx->b, ":");
    jb_cf(ctx->b, (CFTypeRef)v, keybuf, ctx->depth + 1);
}

void jb_cf(jbuf *b, CFTypeRef cf, const char *key, int depth) {
    if (!cf) {
        jb_raw(b, "null");
        return;
    }
    if (depth > 10) {
        jb_str(b, "<max-depth>");
        return;
    }
    CFTypeID t = CFGetTypeID(cf);
    if (t == CFStringGetTypeID()) {
        jb_cfstring(b, (CFStringRef)cf);
    } else if (t == CFNumberGetTypeID()) {
        CFNumberRef n = (CFNumberRef)cf;
        if (CFNumberIsFloatType(n)) {
            double d = 0;
            CFNumberGetValue(n, kCFNumberDoubleType, &d);
            jb_double(b, d);
        } else {
            long long v = 0;
            CFNumberGetValue(n, kCFNumberLongLongType, &v);
            jb_printf(b, "%lld", v);
        }
    } else if (t == CFBooleanGetTypeID()) {
        jb_raw(b, CFBooleanGetValue((CFBooleanRef)cf) ? "true" : "false");
    } else if (t == CFDataGetTypeID()) {
        jb_data(b, (CFDataRef)cf, key);
    } else if (t == CFArrayGetTypeID()) {
        CFArrayRef a = (CFArrayRef)cf;
        CFIndex n = CFArrayGetCount(a);
        jb_raw(b, "[");
        for (CFIndex i = 0; i < n; ++i) {
            if (i) {
                jb_raw(b, ",");
            }
            jb_cf(b, CFArrayGetValueAtIndex(a, i), key, depth + 1);
        }
        jb_raw(b, "]");
    } else if (t == CFDictionaryGetTypeID()) {
        dict_ctx ctx = {b, depth, 0};
        jb_raw(b, "{");
        CFDictionaryApplyFunction((CFDictionaryRef)cf, dict_apply, &ctx);
        jb_raw(b, "}");
    } else if (t == CGColorGetTypeID()) {
        jb_color(b, (CGColorRef)cf);
    } else {
        CFStringRef tn = CFCopyTypeIDDescription(t);
        jb_raw(b, "{\"type\":");
        if (tn) {
            jb_cfstring(b, tn);
            CFRelease(tn);
        } else {
            jb_raw(b, "null");
        }
        jb_raw(b, ",\"desc\":");
        jb_cf_description(b, cf);
        jb_raw(b, "}");
    }
}
