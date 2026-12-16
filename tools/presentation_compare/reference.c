// Test the pinned calculations. Replace only the clock and graphics sinks.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "transfer_arc.h"

typedef uint8_t u8;
typedef int8_t s8;
typedef int16_t s16;
typedef uint32_t u32;
typedef struct { u32 c1, c2, c3, c4; } gradient;
typedef struct { gradient gradient; } entity;
typedef struct { struct { entity *entity; } entity; } entry;
typedef struct { struct { entry gfx_entries[1]; } layers[1]; } widget;
typedef struct { widget widgets[1]; } view;
static const int view_width = 640, view_height = 480, TEX_LAYER_CURSOR = 0;
static view layer;
static entity tint;

static view *view_new(int count, view *parent, int a, int b, int c, int d) {
    if (count != 1 || !parent || a || b || c || d) abort();
    return &layer;
}

static void widget_gradient(widget *w, int x, int y, int z, int width, int height,
                            u32 c1, u32 c2, u32 c3, u32 c4) {
    if (x > 0 || y > 0 || z != TEX_LAYER_CURSOR + 1 ||
        x + width < view_width || y + height < view_height) abort();
    tint.gradient = (gradient){c1, c2, c3, c4};
    w->layers[0].gfx_entries[0].entity.entity = &tint;
}

static void view_plot(view *v, int mode, void *a, void *b, void *c) {
    gradient g = v->widgets[0].layers[0].gfx_entries[0].entity.entity->gradient;
    if (mode || a || b || c || g.c1 > 255 || g.c1 != g.c2 || g.c1 != g.c3 ||
        g.c1 != g.c4 || putchar(g.c1) == EOF) abort();
}

#include "fades.inc"

static void render_arc(unsigned done, unsigned total, unsigned now_ms) {
    unsigned char pixels[TRANSFER_ARC_SIZE * TRANSFER_ARC_SIZE * 4];
#define gettime() now_ms
#define ticks_to_millisecs(t) (t)
#include "arc_phase.inc"
    transfer_arc_render(pixels, filled, start);
    if (fwrite(pixels, sizeof(pixels), 1, stdout) != 1) abort();
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    if (!strcmp(argv[1], "black-fades")) {
        view current = {0}, *v_current = &current;
#include "fade_calls.inc"
    } else if (!strcmp(argv[1], "transfer-arc")) {
        unsigned done, total, ms;
        int fields;
        while ((fields = scanf("%u %u %u", &done, &total, &ms)) == 3)
            render_arc(done, total, ms);
        if (fields != EOF || ferror(stdin)) return 1;
    } else return 1;
    return fflush(stdout) != 0;
}
