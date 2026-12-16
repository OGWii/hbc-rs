/* Observe original settled widgets, with inert draw and format adapters. */
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
typedef int8_t s8;
typedef int16_t s16;
typedef int32_t s32;
typedef float f32;
#ifndef M_TWOPI
#define M_TWOPI (2 * M_PI)
#endif
typedef struct { int x, y, z; } coords;
typedef struct { int w, h; } gfx_entity;
typedef struct { int idx; bool icon; } app_entry;
typedef struct {
    coords coords;
    int width, height, index, type, flags;
    struct { int y_max; } memo;
    bool icon;
} widget;
typedef struct { widget *widgets; int widget_count, focus; } view;
typedef enum { BA_REMOVE, BA_ADD, BA_REFRESH, BA_RELOAD, BA_NEXT, BA_PREV } browser_action;
enum { WF_VISIBLE = 1, WF_ENABLED = 2, WT_MEMO = 3 };
@BROWSER_CONSTANTS@
@ICON_CONSTANTS@
static bool first_set, inited_widgets;
static u16 top_offset;
static int columns_current, columns_new, view_width;
static widget slots[AE_OFFSET + MAX_COLUMNS * ROWS * 2];
static view scene, *v_browser = &scene;
static app_entry descriptions[60];
static app_entry *entries[60];
static u16 entry_count;
static gfx_entity list = { @LIST@ }, grid = { @GRID@ }, arrow = { @ARROW@ }, indicator = { @INDICATOR@ };
enum { THEME_APP_ENTRY, THEME_GRID_APP_ENTRY, THEME_ARROW_LEFT, THEME_ARROW_RIGHT,
       THEME_GECKO_ACTIVE, THEME_LAN_ACTIVE, THEME_GECKO, THEME_LAN,
       THEME_ARROW_LEFT_FOCUS, THEME_ARROW_RIGHT_FOCUS };
static gfx_entity *theme_gfx[] = {&list, &grid, &arrow, &arrow, &indicator,
    &indicator, &indicator, &indicator, &arrow, &arrow};
static void widget_free(widget *w) { memset(w, 0, sizeof *w); }
#define widget_image(slot,X,Y,Z,art,...) do { *(slot) = (widget) {     .coords = {(X),(Y),(Z)}, .width = (art)->w, .height = (art)->h, .index = -1 }; } while (0)
static void widget_set_flag(widget *w, int mask, bool val) {
    w->flags = val ? w->flags | mask : w->flags & ~mask;
}
static void widget_card(widget *w, s16 x, s16 y, s16 z, const app_entry *e,
                        gfx_entity *art) {
    *w = (widget) { .coords = {x,y,z}, .width = art->w, .height = art->h,
                    .index = e->idx, .icon = e->icon, .flags = WF_VISIBLE };
}
#define widget_app_entry(w,x,y,z,e) widget_card(w,x,y,z,e,&list)
#define widget_grid_app_entry(w,x,y,z,e) widget_card(w,x,y,z,e,&grid)
static void view_set_focus(view *v, int f) { v->focus = f; }
#define view_plot(...) ((void)0)
#define devnet_note_app_list(...) ((void)0)
@BROWSER_THEME@
@BROWSER_OFFSET@
@BROWSER_GEN@
@WIDGET_HIT@
static void browser(int wide, int cols, int count, int selected, int sparse,
                    int x, int y) {
    view_width = wide ? @WIDE@ : @STANDARD@;
    memset(slots, 0, sizeof slots);
    scene = (view) { .widgets = slots, .widget_count = AE_OFFSET + MAX_COLUMNS * ROWS * 2, .focus = -1 };
    inited_widgets = false;
    first_set = true;
    top_offset = 0;
    columns_current = columns_new = cols;
    entry_count = count;
    for (int i=0; i<count; ++i) {
        descriptions[i] = (app_entry) { i, sparse ? i % 3 == 0 : true };
        entries[i] = &descriptions[i];
    }
    browser_theme_reinit();
    browser_gen_view(BA_RELOAD, count ? entries[selected] : NULL);
    int start = AE_OFFSET + MAX_COLUMNS * ROWS;
    for (int i=0; i<scene.widget_count; ++i) {
        widget *w = &scene.widgets[i];
        if (!(w->flags & WF_VISIBLE) || !w->width || !w->height) continue;
        int id = i < 2 ? i - 2 : w->index;
        printf(" %d,%d,%d,%d,%d,%d", id,w->coords.x,w->coords.y,w->width,w->height,
               i == scene.focus && i >= start);
        if (i >= start && w->icon) {
            int x = w->coords.x + (cols > 1 ? GRID_APP_ENTRY_ICON_X : APP_ENTRY_ICON_X);
            printf(",%d,%d,%d,%d", x,w->coords.y + APP_ENTRY_ICON_Y,
                   APP_ENTRY_ICON_WIDTH,APP_ENTRY_ICON_HEIGHT);
        }
    }
    /* Input parity here means hit regions of visible cards and page art. The
       main view can also return a hidden widget before dispatch filters it. */
    for (int i=0; i<scene.widget_count; ++i) {
        if (!(scene.widgets[i].flags & WF_VISIBLE)) scene.widgets[i].width = 0;
    }
    int hit = view_widget_at_xy(&scene,x,y);
    printf(" hit:%d", hit < 0 ? -3 : (hit < 2 ? hit - 2 : scene.widgets[hit].index));
}

typedef struct { struct { u32 c1, c2, c3, c4; } gradient; } fade_gradient;
typedef struct {
    struct {
        struct {
            fade_gradient *entity;
        } entity;
    } gfx_entries[1];
} fade_layer;
typedef struct { fade_layer layers[1]; } fade_widget;
#define widget fade_widget
@FADE_CLAMP@
@FADE_WIDGET@
#undef widget
static void fade(int out, int sample) {
    int steps = out ? @OUT_STEPS@ : @IN_STEPS@;
    int step = out ? @OUT_STEP@ : @IN_STEP@;
    u32 value = out ? @OUT_START@ : @IN_START@;
    fade_widget w = {0};
    fade_gradient entity = { { value, value, value, value } };
    w.layers[0].gfx_entries[0].entity.entity = &entity;
    if (sample >= steps) { printf(" %d none",steps); return; }
    for (int i=0; i<=sample; ++i) widget_fade_gradient(&w,step);
    printf(" %d %u",steps,entity.gradient.c1);
}
int main(void) {
    int id, kind, a,b,c,d,e,f,g;
    while (scanf("%d %d %d %d %d %d %d %d %d",&id,&kind,&a,&b,&c,&d,&e,&f,&g) == 9) {
        printf("%d %d",id,kind);
        if (kind < 4) browser(a,b,c,d,e,f,g);
        else if (kind == 4) fade(a,b);
        else return 2;
        putchar('\n');
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
