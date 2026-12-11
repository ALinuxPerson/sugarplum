#ifndef SKYLIGHT_EVENTS_H
#define SKYLIGHT_EVENTS_H

#include "wayland_appkit.h"

/* Internal helpers (hidden visibility) for the native SkyLight event path. */

/* Reader thread: convert a compositor input message into a CGEvent and queue
 * it for SLEventCreateNextEvent. (wx, wy) is the window-relative top-left
 * origin location. Returns 1 if an event was queued. */
int sl_events_post_input(const AquaIpcMsg *input, double wx, double wy);

/* Non-zero while a mouse button is held (reader thread state). */
int sl_events_button_down(void);

/* Main thread: select the TIS layout for an xkb layout name and cache its
 * 'uchr' data for key translation. */
void sl_events_apply_keyboard_layout(const char *xkb);

/* Provided by skylight_compat.c: virtual display height in points. */
double sl_display_height(void);

#endif
