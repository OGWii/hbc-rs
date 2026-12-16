// Use Reborn's exact memo bounds and scroll operation. Raster sinks observe
// which synthetic rows intersect the pinned scissor. No GX or assets needed.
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
    int height;
} widget;
enum { THEME_DIALOG, THEME_BUTTON_TINY, THEME_CONTENT_ARROW_UP,
       THEME_CONTENT_ARROW_DOWN, APP_ENTRY_ICON_HEIGHT=48, FA_LEFT=0 };
typedef struct { int w, h; } texture;
static texture sizes[] = {{520, 360}, {132, 48}, {32, 8}, {32, 8}};
static texture *theme_gfx[] = {&sizes[0], &sizes[1], &sizes[2], &sizes[3]};
static int unit, scroll_top, scroll_height, scroll_x;
static void widget_memo(widget *w, s16 x, s16 y, s16 z, u16 width, u16 height,
                        const char *text, int align) {
    if (!text || !width || z != 1 || align != FA_LEFT) abort();
    int oy = 64 * unit;
    w->coords.x = x;
    w->coords.y = y;
    w->height = height;
    scroll_x = x;
    scroll_top = y;
    scroll_height = height;
#include "memo_limits.inc"
}

static void widget_memo_deco(widget *w, s16 x, s16 y, s16 z, u16 width, u16 height,
                             const char *text, int align) {
#include "decorate.inc"
}
#include "memo_scroll.inc"

int main(int argc, char **argv) {
    if (argc != 2 || strcmp(argv[1], "detail-interior-pixels")) return 1;
    int width, a, b, fields, count = 0;
    const char *desc = "synthetic rows";
    while ((fields = scanf("%d %d %d %d", &width, &unit, &a, &b)) == 4) {
        struct { widget widgets[11]; } scene = {0}, *v = &scene;
        int yb, ym, hm;
#include "detail_viewport.inc"
        widget *w = &scene.widgets[6];
        widget_scroll_memo(w, a);
        widget_scroll_memo(w, b);
        int first = -1, last = -1, y0 = 0, y1 = 0;
        for (int row = 0; row < 64; ++row) {
            int y = w->coords.y + row * unit - scroll_top;
            if (y + unit <= 0 || y >= scroll_height) continue;
            if (first < 0) { first = row; y0 = y; }
            last = row;
            y1 = y;
        }
        printf("%d %d %d %d %d %d %d %d\n", ++count, (width - sizes[0].w)/2 + scroll_x,
               scroll_height, first, y0, last, y1, last - first + 1);
    }
    return fields != EOF || ferror(stdin) || fflush(stdout) != 0;
}
