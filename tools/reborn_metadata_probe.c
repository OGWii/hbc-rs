/* Host adapter for the pinned Reborn XML readers. No network or title I/O. */
#define _DARWIN_C_SOURCE
#define _DEFAULT_SOURCE
#include <mxml.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef uint32_t u32;
typedef unsigned long long u64;
#define gprintf(...) ((void)0)
#define pmalloc malloc
#define pstrdup strdup
#include "metadata_logic.h"

static void text(const char *s) {
    putchar(' ');
    if (!s || !*s) putchar('-');
    else for (; *s; s++) printf("%02x", (unsigned char)*s);
}

static void font(const theme_font_t *f) {
    printf(" %d", f->size);
    if (f->color == NO_COLOR) printf(" -");
    else printf(" %08x", f->color);
    text(f->file);
}

static void read_theme(char *body) {
    theme_xml_init();
    if (!load_theme_xml(body)) {
        puts(" missing");
        return;
    }
    printf(" ok %u", (unsigned)theme.langs);
    text(theme.description);
    printf(" %08x %08x %08x %08x", theme.progress.ul, theme.progress.ur,
           theme.progress.lr, theme.progress.ll);
    printf(" %08x %08x %08x %08x", theme.badge_new.fill, theme.badge_new.text,
           theme.badge_updated.fill, theme.badge_updated.text);
    font(&theme.default_font);
    free(theme.description);
    free(theme.default_font.file);
    for (int i = 0; i < FONT_MAX; i++) {
        font(&theme.fonts[i]);
        free(theme.fonts[i].file);
    }
    putchar('\n');
}

static void read_update(char *body) {
    update_info *entry = update_parse(body);
    if (!entry) {
        puts(" missing");
        return;
    }
    printf(" ok %llu", entry->date);
    text(entry->version);
    text(entry->notes);
    text(entry->uri);
    text(entry->hash);
    putchar('\n');
    /* The pinned update_free releases only version, notes, URI and the struct. */
    free(entry->hash);
    entry->hash = NULL;
    update_free(entry);
}

int main(int argc, char **argv) {
    if (argc != 2 || (strcmp(argv[1], "theme") && strcmp(argv[1], "update"))) return 2;
    char line[32], contents[16385];
    unsigned index = 0;
    while (fgets(line, sizeof(line), stdin)) {
        unsigned long size = strtoul(line, NULL, 10);
        if (!size || size >= sizeof(contents) || fread(contents, 1, size, stdin) != size) return 3;
        contents[size] = 0;
        printf("%u", index++);
        if (!strcmp(argv[1], "theme")) read_theme(contents);
        else read_update(contents);
    }
    return !index || ferror(stdin) || ferror(stdout) || fflush(stdout) == EOF;
}
