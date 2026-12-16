// Only synthetic logical inputs. No controllers, storage, GX or network.
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef int8_t s8;
typedef uint8_t u8;
typedef int16_t s16;
typedef uint16_t u16;
typedef int32_t s32;
typedef uint32_t u32;
enum { WF_VISIBLE=1, WF_ENABLED=2, WF_FOCUSABLE=4, WF_FOCUSED=64,
       FOCUS_FLAGS=WF_VISIBLE|WF_ENABLED|WF_FOCUSABLE,
       WT_MEMO=1, CUR_STD=0, CUR_DRAG=1,
       PADS_UP=1, PADS_DOWN=2, BTN_TINY=0, BA_PREV=1, BA_NEXT };
typedef struct { s16 x, y; } position;
typedef struct {
    u32 flags;
    position coords;
    struct { s16 y_min, y_max; } memo;
    int width, height, type, cur;
} widget;
typedef struct {
    s8 focus;
    u8 widget_count;
    position coords;
    widget *widgets;
    widget storage[64];
    bool drag, drag_moved;
    int drag_btn, drag_widget, drag_start_x, drag_start_y, drag_x, drag_y;
} view;

static bool cursor_enabled = true;
static int ir_x, ir_y, sticky;
typedef struct { int index; } app_entry;
static u32 entry_count;
static app_entry *entries[5];
static view created;
#include "browser_constants.inc"

static bool controls_ir(s32 *x, s32 *y, void *unused) {
    if (unused) abort();
    *x = ir_x;
    *y = ir_y;
    return true;
}
static int controls_sticky(void) { return sticky; }
static view *view_new(int count, void *parent, int x, int y, int z, int buttons) {
    if (parent || x || y || z || buttons || count >= 64) abort();
    created = (view){.focus=-1, .widget_count=count};
    created.widgets = created.storage;
    return &created;
}
static void browser_theme_reinit(void) { if (!v_browser) abort(); }
#include "functions.inc"

static void widget_button(widget *w, int x, int y, int z, int btn, const char *caption) {
    if (x < 0 || y < 0 || z != 1 || btn != BTN_TINY || !caption) abort();
    w->flags = FOCUS_FLAGS;
}
static void set_detail(view *v) {
    const char *caption_delete = "Delete", *caption_load = "Load", *caption_back = "Back";
    int x = 5, yb = 300;
    v->widgets = v->storage;
    v->focus = -1;
    v->widget_count = 11;
    // The included source also advances past each button using this width.
    enum { THEME_BUTTON_TINY };
    int gap = 3;
    struct {int w;} button = {10}, *theme_gfx[] = { &button };
#include "button_setup.inc"
}
static void set_memo(widget *w, int max, int unit) {
    int oy = (3 + max) * unit, height = 3 * unit;
    w->coords.y = 70;
    w->height = height;
    w->width = 500;
    w->type = WT_MEMO;
    w->cur = CUR_DRAG;
#include "limits.inc"
}
static const char *message_text[3] = {"Ready.", "Caf\xc3\xa9\n\xe8\xa8\xad\xe5\xae\x9a", ""};
enum { DLGMT_INFO, DLGMT_CONFIRM, DLGMT_WARNING, DLGMT_ERROR,
       THEME_DLG_INFO, THEME_DLG_CONFIRM, THEME_DLG_WARNING, THEME_DLG_ERROR, THEME_DIALOG,
       FA_CENTERED=0 };
typedef struct { int kind, w; } gfx_entity;
static gfx_entity notice_icons[] = {
    [THEME_DLG_INFO] = {0, 32}, [THEME_DLG_CONFIRM] = {-1, 32},
    [THEME_DLG_WARNING] = {1, 32}, [THEME_DLG_ERROR] = {2, 32},
    [THEME_DIALOG] = {-1, 400},
};
static gfx_entity *theme_gfx[] = {
    &notice_icons[0], &notice_icons[1], &notice_icons[2], &notice_icons[3],
    &notice_icons[4], &notice_icons[5], &notice_icons[6], &notice_icons[7],
    &notice_icons[8],
};
static const char *observed_text;
static void widget_memo_deco(widget *w, int x, int y, int z, int width, int height,
                             const char *text, int align) {
    if (!w || x != 32 || y < 0 || z != 1 || width <= 0 || height <= 0 || align != FA_CENTERED)
        abort();
    observed_text = text;
}

static int notice_fields(int kind, int sample, int ordinal) {
    view item = {0}, *v = &item;
    v->widgets = v->storage;
    const char *caption_info = "Information", *caption_confirm = "Confirmation";
    const char *caption_warning = "Warning", *caption_error = "Error";
    const char *caption = NULL, *text = message_text[sample];
    gfx_entity *icon = NULL;
    int ym = 55, hm = 160;
    int type = (int[]){ DLGMT_INFO, DLGMT_WARNING, DLGMT_ERROR }[kind];
    observed_text = NULL;
#include "notice_fields.inc"
    if (!caption || !icon || !observed_text) abort();
    size_t n = strlen(observed_text);
    if (n > 16) abort();
    printf("%d %d %zu", ordinal, icon->kind, n);
    for (size_t i = 0; i < 16; ++i) printf(" %d", i < n ? (unsigned char)observed_text[i] : 0);
    putchar('\n');
    return 0;
}

static void notice_scroll(view *v, unsigned bd, int fhw) {
    int mm;
    sticky = 0;
#include "notice_scroll.inc"
    widget_scroll_memo(&v->widgets[4], mm);
}

static int scroll(view *v_current, int sticky_value, unsigned bd, int fhw) {
    int mm;
    sticky = sticky_value;
#include "detail_inputs.inc"
    return widget_scroll_memo(&v_current->widgets[6], mm);
}
static void drag(view *v, unsigned bd, unsigned bh, unsigned bu) {
    s32 x, y;
    controls_ir(&x, &y, NULL);
    int w = view_widget_at_ir(v), ct = CUR_STD;
#include "drag.inc"
    (void)ct;
}

static void page(int action, int entry_count) {
    switch (action) {
#include "page.inc"
    default: abort();
    }
}
static int page_test(int count, int next, int ordinal) {
    view *v = browser_init();
    top_offset = 0;
    v->widget_count = AE_OFFSET + ROWS;
    view_set_focus(v, AE_OFFSET);
    for (int n = 0; n < next; ++n) {
        if (n < 2)
            page(BA_NEXT, count);
        else
            page(BA_PREV, count);
    }
    int on_page = count - top_offset;
    for (int i = AE_OFFSET; i < (int) v->widget_count && i - AE_OFFSET < on_page; ++i)
        v->widgets[i].flags = FOCUS_FLAGS;
    view_set_focus_next(v);
    printf("%d %d %d %d\n", ordinal, top_offset, top_offset + v->focus - AE_OFFSET,
           columns_current);
    return 0;
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    const char *c = argv[1];
    int ordinal = 0, a, b, d, e, f, fields;
    if (!strcmp(c, "app-start")) {
        while ((fields = scanf("%d", &a)) == 1) {
            if (a || !browser_init()) abort();
            printf("%d %d %d %d\n", ++ordinal, top_offset, columns_current, ROWS);
        }
    } else if (!strcmp(c, "app-buttons")) {
        while ((fields = scanf("%d %d", &a, &b)) == 2)
            page_test(a, b, ++ordinal);
    } else if (!strcmp(c, "app-pointer")) {
        while ((fields = scanf("%d %d", &a, &b)) == 2) {
            view scene = {.focus = -1, .widget_count = AE_OFFSET + 5, .coords = {20, 30}};
            view *v = &scene;
            v->widgets = v->storage;
            app_entry fixtures[5];
            entry_count = 5;
            v_browser = v;
            for (int i = 0; i < 5; ++i) {
                fixtures[i].index = i;
                entries[i] = &fixtures[i];
                widget *item = &v->widgets[AE_OFFSET + i];
                item->coords = (position){5, 12 * i};
                item->flags = FOCUS_FLAGS;
                item->width = 12;
                item->height = 6;
            }
            ir_x = 30;
            ir_y = 33 + 12 * a;
            int w = view_widget_at_ir(v);
            if (w >= 0) {
#include "focus_hit.inc"
            }
            app_entry *selected = browser_sel();
            printf("%d %d %d %d\n", ++ordinal, w < 0 ? -1 : w - AE_OFFSET,
                   selected ? selected->index : -1, b && selected != NULL);
        }
    } else if (!strcmp(c, "detail-focus")) {
        while ((fields = scanf("%d %d %d", &a, &b, &d)) == 3) {
            view v = {0};
            set_detail(&v);
            for (int n = 0; n < b; ++n) {
                if (a) view_set_focus_next(&v); else view_set_focus_prev(&v);
            }
            int middle = v.focus;
            for (int n = 0; n < d; ++n) {
                if (a) view_set_focus_prev(&v); else view_set_focus_next(&v);
            }
            printf("%d %d %d\n", ++ordinal, middle, v.focus);
        }
    } else if (!strcmp(c, "detail-memo")) {
        while ((fields = scanf("%d %d %d %d %d", &a, &b, &d, &e, &f)) == 5) {
            view v = {0};
            v.widgets = v.storage;
            widget *w = &v.widgets[6];
            set_memo(w, b, a);
            widget_scroll_memo(w, -d * a);
            int old = w->coords.y;
            unsigned bd = !f ? (e < 0 ? PADS_DOWN : e > 0 ? PADS_UP : 0) : 0;
            int changed = scroll(&v, f ? e * a * 8 : 0, bd, a);
            int moved = f == 2 && changed ? (old > w->coords.y ? -1 : 1) : 0;
            printf("%d %d %d %d\n", ++ordinal, (w->memo.y_max - w->memo.y_min) / a,
                   (w->memo.y_max - w->coords.y) / a, moved);
        }
    } else if (!strcmp(c, "detail-drag")) {
        while ((fields = scanf("%d %d %d %d", &a, &b, &d, &e)) == 4) {
            view v = {.widget_count = 11, .drag_btn = 1};
            v.widgets = v.storage;
            widget *w = &v.widgets[6];
            set_memo(w, b, a);
            widget_scroll_memo(w, -d * a);
            ir_x = 50;
            ir_y = 71;
            drag(&v, 1, 0, 0);
            ir_y += e * a * 32;
            drag(&v, 0, 1, 0);
            scroll(&v, 0, 0, a);
            int held_scroll = (w->memo.y_max - w->coords.y) / a;
            drag(&v, 0, 0, 1);
            scroll(&v, 0, 0, a);
            printf("%d %d %d %d\n", ++ordinal, v.drag_widget, held_scroll,
                   (w->memo.y_max - w->coords.y) / a);
        }
    } else if (!strcmp(c, "notice-content")) {
        while ((fields = scanf("%d %d", &a, &b)) == 2)
            notice_fields(a, b, ++ordinal);
    } else if (!strcmp(c, "notice-memo")) {
        while ((fields = scanf("%d %d %d %d", &a, &b, &d, &e)) == 4) {
            view v = {0};
            v.widgets = v.storage;
            widget *w = &v.widgets[4];
            set_memo(w, b, a);
            widget_scroll_memo(w, -d * a);
            notice_scroll(&v, e < 0 ? PADS_UP : e > 0 ? PADS_DOWN : 0, a);
            printf("%d %d %d\n", ++ordinal, (w->memo.y_max - w->memo.y_min) / a,
                   (w->memo.y_max - w->coords.y) / a);
        }
    } else return 1;
    return fields != EOF || ferror(stdin) || fflush(stdout) != 0;
}
