#ifndef AQUA_SKYLIGHT_LOG_H
#define AQUA_SKYLIGHT_LOG_H

#include <stdio.h>

#ifdef AQUA_RUST_SKYLIGHT
#include <stdarg.h>
#include <stdint.h>

void a4d_skylight_log(uint8_t level, const char *message);

__attribute__((format(printf, 2, 3)))
static inline void sl_log(uint8_t level, const char *format, ...) {
    char message[1024];
    va_list args;
    va_start(args, format);
    int written = vsnprintf(message, sizeof(message), format, args);
    va_end(args);
    if (written >= 0) {
        a4d_skylight_log(level, message);
    }
}

#define SL_LOG_DEBUG(...) sl_log(0, __VA_ARGS__)
#define SL_LOG_INFO(...) sl_log(1, __VA_ARGS__)
#define SL_LOG_WARN(...) sl_log(2, __VA_ARGS__)
#else
#define SL_LOG_DEBUG(...) fprintf(stderr, __VA_ARGS__)
#define SL_LOG_INFO(...) fprintf(stderr, __VA_ARGS__)
#define SL_LOG_WARN(...) fprintf(stderr, __VA_ARGS__)
#endif

#endif
