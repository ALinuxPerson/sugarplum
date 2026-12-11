#ifndef AQUA_KEYMAP_H
#define AQUA_KEYMAP_H

/*
 * Shared Linux evdev -> Mac virtual keycode table (US ANSI text columns are
 * the fallback when no 'uchr' layout is available). Used by the direct
 * AppKit path (wayland_appkit.m) and the native SkyLight event path
 * (skylight_events.c). Plain C so both translation units can include it.
 */

#include <stdint.h>

/* CGEventFlags / NSEventModifierFlags generic masks. */
#define AQUA_FLAG_CAPS    0x00010000U
#define AQUA_FLAG_SHIFT   0x00020000U
#define AQUA_FLAG_CONTROL 0x00040000U
#define AQUA_FLAG_OPTION  0x00080000U
#define AQUA_FLAG_COMMAND 0x00100000U
#define AQUA_FLAG_KEYPAD  0x00200000U
#define AQUA_FLAG_FUNCTION 0x00800000U

#define AQUA_FN_UP     0xF700
#define AQUA_FN_DOWN   0xF701
#define AQUA_FN_LEFT   0xF702
#define AQUA_FN_RIGHT  0xF703
#define AQUA_FN_F1     0xF704
#define AQUA_FN_DELETE 0xF728
#define AQUA_FN_HOME   0xF729
#define AQUA_FN_END    0xF72B
#define AQUA_FN_PGUP   0xF72C
#define AQUA_FN_PGDN   0xF72D
#define AQUA_FN_HELP   0xF746

typedef struct {
    unsigned short mac_code;
    unsigned short plain;
    unsigned short shifted;
    uint32_t modifier;   /* generic modifier mask; 0 for ordinary keys */
    uint32_t devbits;    /* device-dependent CGEventFlags bits (modifiers) */
    uint32_t cgflags;    /* extra CGEventFlags for ordinary keys (keypad/fn) */
    uint8_t valid;
    uint8_t native_only; /* ignored by the direct path */
} AquaKey;

#define KEY(mac, plain, shifted) {mac, plain, shifted, 0, 0, 0, 1, 0}
#define KEYF(mac, plain, shifted, cg) {mac, plain, shifted, 0, 0, cg, 1, 0}
#define NKEY(mac, plain, shifted, cg) {mac, plain, shifted, 0, 0, cg, 1, 1}
#define MOD(mac, flag, dev) {mac, 0, 0, flag, dev, 0, 1, 0}

#define KP AQUA_FLAG_KEYPAD
#define ARROW (AQUA_FLAG_FUNCTION | AQUA_FLAG_KEYPAD)
#define FN AQUA_FLAG_FUNCTION

/* Indexed by Linux evdev code. Text follows the US ANSI layout. */
static const AquaKey keys[] = {
    [1] = KEY(53, 0x1b, 0x1b),
    [2] = KEY(18, '1', '!'), [3] = KEY(19, '2', '@'), [4] = KEY(20, '3', '#'),
    [5] = KEY(21, '4', '$'), [6] = KEY(23, '5', '%'), [7] = KEY(22, '6', '^'),
    [8] = KEY(26, '7', '&'), [9] = KEY(28, '8', '*'), [10] = KEY(25, '9', '('),
    [11] = KEY(29, '0', ')'), [12] = KEY(27, '-', '_'), [13] = KEY(24, '=', '+'),
    [14] = KEY(51, 0x7f, 0x7f), [15] = KEY(48, '\t', '\t'),
    [16] = KEY(12, 'q', 'Q'), [17] = KEY(13, 'w', 'W'), [18] = KEY(14, 'e', 'E'),
    [19] = KEY(15, 'r', 'R'), [20] = KEY(17, 't', 'T'), [21] = KEY(16, 'y', 'Y'),
    [22] = KEY(32, 'u', 'U'), [23] = KEY(34, 'i', 'I'), [24] = KEY(31, 'o', 'O'),
    [25] = KEY(35, 'p', 'P'), [26] = KEY(33, '[', '{'), [27] = KEY(30, ']', '}'),
    [28] = KEY(36, '\r', '\r'), [29] = MOD(59, AQUA_FLAG_CONTROL, 0x40001),
    [30] = KEY(0, 'a', 'A'), [31] = KEY(1, 's', 'S'), [32] = KEY(2, 'd', 'D'),
    [33] = KEY(3, 'f', 'F'), [34] = KEY(5, 'g', 'G'), [35] = KEY(4, 'h', 'H'),
    [36] = KEY(38, 'j', 'J'), [37] = KEY(40, 'k', 'K'), [38] = KEY(37, 'l', 'L'),
    [39] = KEY(41, ';', ':'), [40] = KEY(39, '\'', '"'), [41] = KEY(50, '`', '~'),
    [42] = MOD(56, AQUA_FLAG_SHIFT, 0x20002), [43] = KEY(42, '\\', '|'),
    [44] = KEY(6, 'z', 'Z'), [45] = KEY(7, 'x', 'X'), [46] = KEY(8, 'c', 'C'),
    [47] = KEY(9, 'v', 'V'), [48] = KEY(11, 'b', 'B'), [49] = KEY(45, 'n', 'N'),
    [50] = KEY(46, 'm', 'M'), [51] = KEY(43, ',', '<'), [52] = KEY(47, '.', '>'),
    [53] = KEY(44, '/', '?'), [54] = MOD(60, AQUA_FLAG_SHIFT, 0x20004),
    [55] = KEYF(67, '*', '*', KP), [56] = MOD(58, AQUA_FLAG_OPTION, 0x80020),
    [57] = KEY(49, ' ', ' '),
    [58] = NKEY(57, 0, 0, 0),
    [59] = NKEY(122, AQUA_FN_F1 + 0, AQUA_FN_F1 + 0, FN),
    [60] = NKEY(120, AQUA_FN_F1 + 1, AQUA_FN_F1 + 1, FN),
    [61] = NKEY(99, AQUA_FN_F1 + 2, AQUA_FN_F1 + 2, FN),
    [62] = NKEY(118, AQUA_FN_F1 + 3, AQUA_FN_F1 + 3, FN),
    [63] = NKEY(96, AQUA_FN_F1 + 4, AQUA_FN_F1 + 4, FN),
    [64] = NKEY(97, AQUA_FN_F1 + 5, AQUA_FN_F1 + 5, FN),
    [65] = NKEY(98, AQUA_FN_F1 + 6, AQUA_FN_F1 + 6, FN),
    [66] = NKEY(100, AQUA_FN_F1 + 7, AQUA_FN_F1 + 7, FN),
    [67] = NKEY(101, AQUA_FN_F1 + 8, AQUA_FN_F1 + 8, FN),
    [68] = NKEY(109, AQUA_FN_F1 + 9, AQUA_FN_F1 + 9, FN),
    [69] = NKEY(71, 0x1b, 0x1b, KP),
    [71] = KEYF(89, '7', '7', KP), [72] = KEYF(91, '8', '8', KP), [73] = KEYF(92, '9', '9', KP),
    [74] = KEYF(78, '-', '-', KP), [75] = KEYF(86, '4', '4', KP), [76] = KEYF(87, '5', '5', KP),
    [77] = KEYF(88, '6', '6', KP), [78] = KEYF(69, '+', '+', KP), [79] = KEYF(83, '1', '1', KP),
    [80] = KEYF(84, '2', '2', KP), [81] = KEYF(85, '3', '3', KP), [82] = KEYF(82, '0', '0', KP),
    [83] = KEYF(65, '.', '.', KP),
    [86] = NKEY(10, '<', '>', 0),
    [87] = NKEY(103, AQUA_FN_F1 + 10, AQUA_FN_F1 + 10, FN),
    [88] = NKEY(111, AQUA_FN_F1 + 11, AQUA_FN_F1 + 11, FN),
    [89] = NKEY(94, '_', '_', 0),
    [92] = NKEY(104, 0, 0, 0),
    [94] = NKEY(102, 0, 0, 0),
    [96] = KEYF(76, 0x03, 0x03, KP),
    [97] = MOD(62, AQUA_FLAG_CONTROL, 0x42000), [98] = KEYF(75, '/', '/', KP),
    [100] = MOD(61, AQUA_FLAG_OPTION, 0x80040),
    [102] = NKEY(115, AQUA_FN_HOME, AQUA_FN_HOME, FN),
    [103] = KEYF(126, AQUA_FN_UP, AQUA_FN_UP, ARROW),
    [104] = NKEY(116, AQUA_FN_PGUP, AQUA_FN_PGUP, FN),
    [105] = KEYF(123, AQUA_FN_LEFT, AQUA_FN_LEFT, ARROW),
    [106] = KEYF(124, AQUA_FN_RIGHT, AQUA_FN_RIGHT, ARROW),
    [107] = NKEY(119, AQUA_FN_END, AQUA_FN_END, FN),
    [108] = KEYF(125, AQUA_FN_DOWN, AQUA_FN_DOWN, ARROW),
    [109] = NKEY(121, AQUA_FN_PGDN, AQUA_FN_PGDN, FN),
    [110] = NKEY(114, AQUA_FN_HELP, AQUA_FN_HELP, FN),
    [111] = KEYF(117, AQUA_FN_DELETE, AQUA_FN_DELETE, FN),
    [117] = KEYF(81, '=', '=', KP),
    [124] = NKEY(93, '\\', '|', 0),
    [125] = MOD(55, AQUA_FLAG_COMMAND, 0x100008), [126] = MOD(54, AQUA_FLAG_COMMAND, 0x100010),
};

#undef KEY
#undef KEYF
#undef NKEY
#undef MOD
#undef KP
#undef ARROW
#undef FN

#endif
