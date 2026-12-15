/* Synthetic reports only. Use Reborn and libogc functions from pinned sources. */
#include <inttypes.h>
#include <math.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include "keymap.c"
#include "controls.h"
#include "sideways.h"
#include "browser_nav.h"

static WPADData sample;
static WPADData *wpads[] = {&sample};
static int pointer_owner;
static bool enabled, pending;
static sideways_remote sideways[4];
#define hbc_agent_sideways_remotes() enabled
#define hbc_agent_home_pending() pending
#include "pinned_controls.inc"
#include "keyboard_step.inc"

// Bit positions correspond to the ordered Input list in candidate.rs.
static unsigned actions(u32 bits) {
    const u32 masks[] = {PADS_UP, PADS_DOWN, PADS_LEFT, PADS_RIGHT, PADS_A, PADS_B,
                         PADS_1, PADS_2, PADS_MINUS, PADS_PLUS};
    unsigned result = 0;
    for (unsigned i = 0; i < sizeof masks / sizeof *masks; ++i)
        if (bits & masks[i])
            result |= 1u << i;
    return result | ((unsigned)home_requested(bits, bits) << 10);
}

int main(int argc, char **argv) {
    int row = 0, a, b, c, d, e, f, g, h, i, j;
    browser_repeat repeat = {0};
    if (argc != 2)
        return 2;
    while (scanf("%d%d%d%d%d%d%d%d%d%d", &a, &b, &c, &d, &e, &f, &g, &h, &i, &j) == 10) {
        printf("%d ", ++row);
        if (!strcmp(argv[1], "pad-remote-actions")) {
            printf("%u\n", actions((u32)a | ((u32)b << 16)));
        } else if (!strcmp(argv[1], "extension-actions")) {
            sample.exp.type = a;
            u32 mapped = wpad_button_transform(0, ((u32)b << 16) | (u32)c);
            printf("%u %u %u\n", actions(mapped), !!(mapped & PADS_NET_INIT),
                   !!(mapped & PADS_SCREENSHOT));
        } else if (!strcmp(argv[1], "ir-position")) {
            sample.ir.valid = 1;
            sample.ir.x = (float)a / 4;
            sample.ir.y = (float)b / 4;
            s32 x, y;
            if (!controls_ir(&x, &y, NULL))
                return 3;
            printf("%d %d\n", x, y);
        } else if (!strcmp(argv[1], "keyboard-actions")) {
            const int keys[] = {a, b, c, d, e, f};
            u8 held[KEYMAP_BYTES] = {0}, down[KEYMAP_BYTES] = {0};
            for (int n = 0; n < 3; ++n) {
                if (keys[n])
                    KEYMAP_SET(held, keys[n]);
                if (keys[n + 3])
                    KEYMAP_SET(down, keys[n + 3]);
            }
            keyboard_step(held, down);
            printf("%u %u %u %u\n", actions(key_held << 16), actions(key_down << 16),
                   actions(key_up << 16), KEYMAP_GET(down, KEYMAP_PRINT_SCREEN) && g);
        } else if (!strcmp(argv[1], "sideways-remote")) {
            enabled = b;
            WPADData report = {
                .err = c == 1 ? -1 : 0,
                .data_present = c == 2 ? WPAD_DATA_ACCEL : 0,
                .ir.valid = c == 3,
                .gforce = {d / 1000.f, e / 1000.f, f / 1000.f},
                .btns_d = (u32)g, .btns_h = (u32)h, .btns_u = (u32)i,
            };
            sideways_update(&sideways[a], c == 0 ? NULL : &report);
            printf("%u %u %u %u\n", hbc_agent_remote_buttons(a, g),
                   hbc_agent_remote_buttons(a, h), hbc_agent_remote_buttons(a, i),
                   hbc_agent_remote_buttons(a, WPAD_BUTTON_UP));
        } else if (!strcmp(argv[1], "browser-repeat")) {
            printf("%u\n", browser_repeat_step(&repeat, b, c, a));
        } else if (!strcmp(argv[1], "browser-edge")) {
            printf("%d\n", browser_edge_step(a, b, c, d, e));
        } else {
            return 4;
        }
    }
    return !row || !feof(stdin) || ferror(stdin) || ferror(stdout);
}
