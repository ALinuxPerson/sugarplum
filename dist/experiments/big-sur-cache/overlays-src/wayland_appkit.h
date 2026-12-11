#ifndef WAYLAND_APPKIT_H
#define WAYLAND_APPKIT_H

#include <stdint.h>

#define AQUA_IPC_MAGIC 0x41515541U
#define AQUA_OP_POINTER_MOTION 100U
#define AQUA_OP_POINTER_BUTTON 101U
#define AQUA_OP_KEYBOARD_KEY   102U
#define AQUA_OP_APP_ACTIVATE   103U
#define AQUA_OP_KEYBOARD_LAYOUT 104U

typedef struct {
    uint32_t magic;
    uint32_t op;
    uint32_t wid;
    uint32_t pid;
    int32_t x;
    int32_t y;
    uint32_t w;
    uint32_t h;
    int32_t arg0;
    uint32_t seq;
    char text[24];
} AquaIpcMsg;

_Static_assert(sizeof(AquaIpcMsg) == 64, "AquaIpcMsg must be 64 bytes");

void aqua_appkit_open_application(void);
void aqua_appkit_post_input(AquaIpcMsg input, double x, double y);
void aqua_appkit_set_active(int active);
void aqua_appkit_set_keyboard_layout(const char *xkb);
void aqua_appkit_schedule_repaint(void);
void aqua_repaint_layer_windows(void);

#endif
