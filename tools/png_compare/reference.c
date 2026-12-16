/* Ordinary PNG fixtures only. Reborn texture and screenshot routines
 * come from the pinned source. The adapter never initializes GX or IOS. */
#include <assert.h>
#include <errno.h>
#include <png.h>
#include <setjmp.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <zlib.h>

typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
typedef struct { u16 w, h; struct { u8 *pixels; } texture; } gfx_entity;
#define GFXT_RGBA8 0
#define CHKBUFACC(p, base, len) assert((p) >= (base) && (p) < (base) + (len))
#define gprintf(...) ((void)0)
static void *pmalloc(size_t len) {
    void *p = malloc(len);
    if (!p) abort();
    return p;
}
static void *pmemalign(size_t alignment, size_t size) {
    void *pixels = NULL;
    if (posix_memalign(&pixels, alignment, size)) abort();
    return pixels;
}
static void gfx_gen_tex(gfx_entity *entity, u16 w, u16 h, u8 *pixels, int format) {
    assert(format == GFXT_RGBA8);
    entity->w = w;
    entity->h = h;
    entity->texture.pixels = pixels;
}
#include "pinned_png.h"

/* Observe portable RGBA channels with the same PNG library as Reborn.
 * Do not run Reborn's fixed tile loop on partial dimensions or on
 * grayscale data it does not expand to four-channel rows. */
static int normalized(FILE *source, unsigned width, unsigned height) {
    png_structp png = png_create_read_struct(PNG_LIBPNG_VER_STRING, NULL, NULL, NULL);
    if (!png) return 2;
    png_infop info = png_create_info_struct(png);
    if (!info || setjmp(png_jmpbuf(png))) abort();
    png_init_io(png, source);
    png_set_user_limits(png, 1024, 1024);
    png_read_info(png, info);
    if (png_get_image_width(png, info) != width || png_get_image_height(png, info) != height)
        abort();
    const int depth = png_get_bit_depth(png, info);
    const int color = png_get_color_type(png, info);
    const bool keyed = png_get_valid(png, info, PNG_INFO_tRNS);
    if (depth == 16) png_set_strip_16(png);
    if (color == PNG_COLOR_TYPE_PALETTE) png_set_palette_to_rgb(png);
    if (color == PNG_COLOR_TYPE_GRAY && depth < 8) png_set_expand_gray_1_2_4_to_8(png);
    if (keyed) png_set_tRNS_to_alpha(png);
    if (color == PNG_COLOR_TYPE_GRAY || color == PNG_COLOR_TYPE_GRAY_ALPHA) png_set_gray_to_rgb(png);
    if (!(color & PNG_COLOR_MASK_ALPHA) && !keyed) png_set_add_alpha(png, 255, PNG_FILLER_AFTER);
    png_set_interlace_handling(png);
    png_read_update_info(png, info);
    if (png_get_rowbytes(png, info) != width * 4 || png_get_channels(png, info) != 4) abort();
    u8 *const pixels = pmalloc(width * height * 4);
    png_bytepp rows = pmalloc(height * sizeof(*rows));
    for (unsigned y = 0; y < height; y++) rows[y] = pixels + y * width * 4;
    png_read_image(png, rows);
    png_read_end(png, info);
    png_destroy_read_struct(&png, &info, NULL);
    const size_t written = fwrite(pixels, 4, width * height, stdout);
    free(rows);
    free(pixels);
    return written != width * height;
}

int main(int argc, char **argv) {
    if (argc != 4) return 3;
    const unsigned w = strtoul(argv[2], NULL, 10), h = strtoul(argv[3], NULL, 10);
    if (!w || !h || w > 1024 || h > 1024) return 4;
    if (!strcmp(argv[1], "decode")) return normalized(stdin, w, h);
    if (!strcmp(argv[1], "encode")) {
        const size_t count = w * h;
        u32 *const buffer = pmalloc(count * 4);
        u8 *const src = (u8 *)buffer;
        if (fread(buffer, 4, count, stdin) != count || fgetc(stdin) != EOF || ferror(stdin))
            return 5;
        for (size_t i = 0; i < count; i++) {
            u8 *const pixel = src + i * 4;
            const u8 alpha = pixel[3];
            memmove(pixel + 1, pixel, 3);
            pixel[0] = alpha;
        }
        save_rgba_png(buffer, w, h);
        free(buffer);
        FILE *file = fopen("grab-000.png", "rb");
        if (!file) return 6;
        const int result = normalized(file, w, h);
        return fclose(file) || result;
    }
    if (!strcmp(argv[1], "tile")) {
        if (w % 4 || h % 4 || w > 16 || h > 16) return 7;
        u8 source[8192];
        const size_t len = fread(source, 1, sizeof(source), stdin);
        if (!len || !feof(stdin) || ferror(stdin)) return 8;
        gfx_entity *entity = tex_from_png(source, len, w, h);
        if (!entity) return 9;
        // The C allocator returns the owned, aligned pixels used by this view.
        assert(entity->w == w && entity->h == h);
        assert(entity->texture.pixels && (uintptr_t)entity->texture.pixels % 32 == 0);
        const int result = fwrite(entity->texture.pixels, 4, w * h, stdout) != w * h;
        tex_free(entity);
        return result;
    }
    return 10;
}
