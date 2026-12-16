// Include the pinned dialog and navigation functions below. Replace draw,
// media and device I/O with fixed texture sizes, supplied input and status.
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
typedef uint8_t u8;
typedef int8_t s8;
typedef int16_t s16;
typedef uint16_t u16;
typedef uint32_t u32;
typedef int32_t s32;
typedef float f32;
#include "constants.h"

typedef struct { u16 w, h; } gfx_entity;
typedef struct {
    struct { gfx_entity *entity; f32 scale; struct { f32 x, y; } coords; } entity;
} gfx_queue_entry;
enum { WT_BUTTON, WT_MEMO };
typedef struct {
    struct { int x, y; } coords;
    struct { int y_max; } memo;
    struct { gfx_queue_entry gfx_entries[1]; } layers[3];
    u16 width, height;
    u32 flags;
    int type;
} widget;
typedef struct {
    widget *widgets;
    int x, y;
    int focus, widget_count;
} view;
typedef gfx_entity image;
static image *theme_gfx[] = { THEME_INPUTS };
enum { THEME_DIALOG, THEME_BUTTON_TINY, THEME_BUTTON_SMALL };
enum { BTN_TINY = THEME_BUTTON_TINY, BTN_SMALL = THEME_BUTTON_SMALL };
enum { PADS_LEFT = 1, PADS_RIGHT = 2, PADS_UP = 4, PADS_DOWN = 8,
       PADS_A = 16, PADS_B = 32, PADS_1 = 64 };
static struct { int progress_arc, edge_paging, new_badges, device; app_sort sort_order; } settings;
static struct { bool status[DEVICE_COUNT]; } ta_ae;
static bool extra_mounted[DEVICE_COUNT];
static int device_active, device_prefered, view_width;
static view dialog;
static int phase, target, command, apply, result_focus;
#include "navigation.h"

static view *new_dialog(int count, int x, int y) {
    static widget buttons[DLG_WIDGETS];
    if (count != DLG_WIDGETS) abort();
    dialog = (view){.widgets = buttons, .x = x, .y = y, .focus = -1, .widget_count = count};
    return &dialog;
}
static void button(widget *w, int x, int y, int size) {
    gfx_entity *tex = theme_gfx[size];
    *w = (widget){.coords = {x, y}, .width = tex->w, .height = tex->h,
                  .flags = FOCUS_FLAGS, .type = WT_BUTTON};
    w->layers[0].gfx_entries[0].entity.entity = tex;
}
#define widget_button(w, x, y, z, size, text) button(w, x, y, size)
#define view_new(count, sub, x, y, ...) ((void)(sub), new_dialog(count, x, y))
#define widget_label(w, x, y, z, text, width, ...) ((void)(text), (void)(width))
#define widget_image(...) ((void)0)
#define widget_button_set_caption(...) ((void)0)
#define dlg_sort_captions(...) ((void)0)
#define dlg_progress_captions(...) ((void)0)
#define dlg_edge_captions(...) ((void)0)
#define dlg_badge_captions(...) ((void)0)
#define caption_options NULL
#define caption_device NULL
#define caption_sort_by NULL
#define caption_progress NULL
#define caption_edges NULL
#define caption_badges NULL
#define view_plot(v, color, bd, ...) next_frame(v, bd)
#define dialog_fade(...) ((void)0)
#define app_entry_poll_status(...) ((void)0)
#define loader_signal_threads() ((void)0)
#define view_free(...) ((void)0)

// Translate semantic targets only. Do not convert or predict movement here.
static const int names[] = {5, 6, 7, 13, 14, 15, 12, 16, 11, 9, 10};
static int target_name(int i) {
    if (i < DLG_DEV_FIRST || i >= DLG_WIDGETS) abort();
    return i < DLG_SORT_FIRST ? dlg_devices[i - DLG_DEV_FIRST] : names[i - DLG_SORT_FIRST];
}
static void next_frame(view *v, u32 *buttons) {
    static const u32 keys[] = {0, PADS_LEFT, PADS_RIGHT, PADS_UP, PADS_DOWN, PADS_A};
    if (phase++ == 0) {
        *buttons = command == 6 ? 0 : keys[command];
        if (target < 0) return;
        for (int i = DLG_DEV_FIRST; i < DLG_WIDGETS; ++i) {
            if (target_name(i) != target) continue;
            if ((v->widgets[i].flags & FOCUS_FLAGS) == FOCUS_FLAGS)
                view_set_focus(v, i);
            else if (command == 5) *buttons = 0; // No target to click.
            return;
        }
        abort();
    }
    if (phase != 2) abort();
    result_focus = target_name(v->focus);
    if (apply) view_set_focus(v, DLG_OK);
    *buttons = apply ? PADS_A : PADS_B;
}

#include "options.h"
// Compare active hit targets, not disabled artwork or a rendered frame.
static void print_bounds(void) {
    for (int i = DLG_DEV_FIRST; i < DLG_WIDGETS; ++i) {
        if (target_name(i) != target) continue;
        widget *w = &dialog.widgets[i];
        if ((w->flags & FOCUS_FLAGS) != FOCUS_FLAGS) {
            puts("-1 -1 0 0 -1");
            return;
        }
        int slot = view_widget_at_xy(&dialog, w->coords.x + w->width / 2,
                                     w->coords.y + w->height / 2);
        printf("%d %d %d %d %d\n", dialog.x + w->coords.x, dialog.y + w->coords.y,
               w->width, w->height, target_name(slot));
        return;
    }
    abort();
}

int main(void) {
    int mask, sort, preferred;
    while (scanf("%d%d%d%d%d%d%d%d", &mask, &device_active, &sort, &target, &command,
                 &apply, &preferred, &view_width) == 8) {
        for (int i = 0; i < DEVICE_COUNT; ++i) ta_ae.status[i] = mask & (1 << i);
        phase = 0;
        app_entry_set_prefered(preferred);
        if (device_prefered != preferred) abort();
        app_entry_set_sort((app_sort)sort);
        dialog_options_result ret = show_options_dialog(NULL);
        if (phase != 2) abort();
        printf("%d %d %d %d %d %d %d %d ", mask, device_active, sort, target, command,
               apply, preferred, view_width);
        if (command == 6) {
            print_bounds();
        } else {
            if (ret.confirmed) app_entry_set_sort(ret.sort);
            printf("%d %d %d %d %d\n", result_focus, ret.device, ret.sort,
                   ret.confirmed, app_entry_get_sort());
        }
    }
    return ferror(stdin) || !feof(stdin) || ferror(stdout);
}
