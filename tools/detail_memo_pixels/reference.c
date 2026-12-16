// Execute pinned Reborn memo fragments with synthetic glyph rows. No GX needed.
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef int16_t s16;
typedef uint16_t u16;
typedef struct {
    struct { s16 x, y; } coords;
    struct { s16 y_min, y_max; } memo;
    bool visible;
} widget;
enum { THEME_DIALOG, THEME_BUTTON_TINY, THEME_CONTENT_ARROW_UP,
       THEME_CONTENT_ARROW_DOWN, THEME_ABOUT, APP_ENTRY_ICON_HEIGHT=48,
       FONT_MEMO=0, FA_LEFT=0, FA_CENTERED=1, WF_VISIBLE=1 };
typedef struct { int w, h; } texture;
static texture sizes[] = {{520,360}, {132,48}, {32,8}, {32,8}, {236,104}};
static texture *theme_gfx[] = {&sizes[0], &sizes[1], &sizes[2], &sizes[3], &sizes[4]};
static int unit, scroll_top, scroll_height, scroll_x, line_count;
static const char *string_about_gen = "synthetic rows";

static int font_get_y_spacing(int type) {
    if (type != FONT_MEMO) abort();
    return unit;
}

static void widget_memo(widget *w, s16 x, s16 y, s16 z, u16 width, u16 height,
                        const char *text, int align) {
    if (!text || width != 456 || z != 1 || (align != FA_LEFT && align != FA_CENTERED)) abort();
    int hf = font_get_y_spacing(FONT_MEMO);
    int count = line_count, ot, cl, oy = line_count * hf;
#include "memo_center.inc"
    w->coords.x = x;
    w->coords.y = y + ot;
    scroll_x = x;
    scroll_top = y;
    scroll_height = height;
#include "memo_limits.inc"
}

static void widget_set_flag(widget *w, int flag, bool set) {
    if (flag != WF_VISIBLE) abort();
    w->visible = set;
}

static void widget_image(widget *w, s16 x, s16 y, s16 z, const texture *asset,
                         const void *extra, bool focused, const void *callback) {
    if (z != 1 || asset->w != 32 || asset->h != 8 || extra || focused || callback) abort();
    w->coords.x = x;
    w->coords.y = y;
}

#include "memo_scroll.inc"
#include "memo_deco_scroll.inc"

static void widget_memo_deco(widget *w, s16 x, s16 y, s16 z, u16 width, u16 height,
                             const char *text, int align) {
#include "decorate.inc"
}

enum fixture { INVALID, INTERIOR, BOTTOM, NOTICE, ZIP, ABOUT, ARROWS };

static enum fixture scenario(const char *name) {
    if (!strcmp(name, "detail-interior-pixels")) return INTERIOR;
    if (!strcmp(name, "detail-bottom-pixels")) return BOTTOM;
    if (!strcmp(name, "notice-measured-pixels")) return NOTICE;
    if (!strcmp(name, "zip-confirmation-measured-pixels")) return ZIP;
    if (!strcmp(name, "about-crawl-measured-pixels")) return ABOUT;
    if (!strcmp(name, "memo-directional-arrows")) return ARROWS;
    return INVALID;
}

static widget *set_up(widget *slots, enum fixture scenario) {
    struct { widget *widgets; } scene = {slots}, *v = &scene;
    const char *desc = "synthetic rows";
    int yb, ym, hm;
    if (scenario == ABOUT) {
        int hmn, l, hf;
#include "about_viewport.inc"
        return &slots[2];
    }
    if (scenario == NOTICE || scenario == ZIP) {
        // Compare the common decorated memo at a supplied 180-px inner window.
        // This does not assert title metrics or full message dialog geometry.
        widget_memo_deco(&slots[3], 32, 0, 1, 456, 212, desc, FA_CENTERED);
        return &slots[4];
    }
#include "detail_viewport.inc"
    return &slots[6];
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    enum fixture selected = scenario(argv[1]);
    if (!selected) return 1;
    int width, a, b, fields, count = 0;
    for (;;) {
        enum fixture layout = selected;
        if (selected == ARROWS) {
            int kind;
            fields = scanf("%d %d %d %d %d %d", &kind, &width, &unit, &line_count, &a, &b);
            if (fields == EOF) break;
            if (fields != 6 || kind < 0 || kind > 2) return 1;
            layout = kind == 0 ? BOTTOM : kind == 1 ? NOTICE : ZIP;
            a = -a;
            b = -b;
        } else if (selected == INTERIOR) {
            line_count = 64;
            fields = scanf("%d %d %d %d", &width, &unit, &a, &b);
            if (fields == EOF) break;
            if (fields != 4) return 1;
        } else {
            fields = scanf("%d %d %d %d %d", &width, &unit, &line_count, &a, &b);
            if (fields == EOF) break;
            if (fields != 5) return 1;
            a = -a;
            b = -b;
        }
        if ((width != 640 && width != 852) || unit < 1 || unit > 151
            || line_count < 1 || line_count > 64 || abs(a) > 10000 || abs(b) > 10000)
            return 1;
        widget slots[11] = {0};
        widget *w = set_up(slots, layout);
        if (selected == ARROWS) {
            widget_scroll_memo_deco(w - 1, (s16)a);
            widget_scroll_memo_deco(w - 1, (s16)b);
            const widget *up = w - 1, *down = w + 1;
            const int origin = (width - sizes[0].w) / 2;
            const int x = up->visible ? up->coords.x : down->visible ? down->coords.x : -1;
            if (up->visible && down->visible && up->coords.x != down->coords.x) return 1;
            printf("%d %d %d %d %d %d %d %d\n", ++count, origin + scroll_x,
                   scroll_height, up->visible, down->visible, x < 0 ? -1 : origin + x,
                   up->visible ? up->coords.y - scroll_top : -1,
                   down->visible ? down->coords.y - scroll_top : -1);
            continue;
        }
        widget_scroll_memo(w, (s16)a);
        widget_scroll_memo(w, (s16)b);
        int first = -1, last = -1, y0 = 0, y1 = 0;
        for (int row = 0; row < line_count; ++row) {
            int y = w->coords.y + row * unit - scroll_top;
            if (y + unit <= 0 || y >= scroll_height) continue;
            if (first < 0) { first = row; y0 = y; }
            last = row;
            y1 = y;
        }
        printf("%d %d %d %d %d %d %d %d\n", ++count, (width - sizes[0].w)/2 + scroll_x,
               scroll_height, first, y0, last, y1, last - first + 1);
    }
    return ferror(stdin) || fflush(stdout) != 0;
}
