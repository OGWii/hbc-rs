/* Test-only host adapter for the pinned Reborn catalog and browser bodies.
 * The widget callbacks record page membership and focus, not rendered pixels.
 * Only the generated, harmless fixtures in compare_reborn_catalog.py are valid.
 */
#define _DARWIN_C_SOURCE
#define _DEFAULT_SOURCE
#include <assert.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <math.h>
#include <mxml.h>
#include <png.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
typedef int8_t s8;
typedef int16_t s16;
typedef struct { int w, h; struct { u8 *pixels; } texture; } gfx_entity;
typedef enum { APP_RUN_UNCHANGED } app_run_state;

#include "catalog_types.h"

static settings_t settings;
static int device_active = -1;
static const struct { const char *name; } devices[] = {{"sd"}};

/* A badge request is outside this test. Fail instead of simulating a result. */
#define app_run_status(...) (abort(), APP_RUN_UNCHANGED)
#define app_run_status_one(...) (abort(), APP_RUN_UNCHANGED)
#define dev_inserted(...) (abort(), false)
#define app_run_begin(...) abort()
#define app_run_end(...) abort()

static void *pmemalign(size_t alignment, size_t size) {
    void *p = NULL;
    if (posix_memalign(&p, alignment, size) != 0) abort();
    return p;
}

#define pmalloc(n) pmemalign(32, (n))
#define pstrdup(s) strdup(s)
#define gprintf(...) fprintf(stderr, __VA_ARGS__)
#define CHKBUFACC(p, start, n) assert((p) >= (start) && (p) < (start) + (n))
#define GFXT_RGBA8 1
static void gfx_gen_tex(gfx_entity *entity, int width, int height, u8 *pixels, int format) {
    assert(format == GFXT_RGBA8);
    *entity = (gfx_entity){width, height, {pixels}};
}

static unsigned opened, closed, seen;
static DIR *count_open(const char *path) {
    DIR *dir = opendir(path);
    if (!dir) abort();
    opened++;
    return dir;
}
static struct dirent *count_next(DIR *dir) {
    errno = 0;
    struct dirent *entry = readdir(dir);
    if (!entry && errno) abort();
    if (entry && strcmp(entry->d_name, ".") && strcmp(entry->d_name, "..")) seen++;
    return entry;
}
static void count_close(DIR *dir) {
    if (closedir(dir)) abort();
    closed++;
}
#define opendir count_open
#define readdir count_next
#define closedir count_close

/* Only observe callbacks that the real browser_gen_view produces. */
typedef struct { u32 flags; struct { int x, y; } coords; app_entry *app; } widget;
typedef struct { int focus; widget widgets[AE_OFFSET + 2 * MAX_COLUMNS * ROWS]; } view;
static view model = {.focus = -1};
static view *v_browser = &model;
static int view_width = 640;
static bool widescreen;
static unsigned frames, publications;
enum { THEME_APP_ENTRY, THEME_GRID_APP_ENTRY };
static gfx_entity list = {.w = 544, .h = 68}, grid = {.w = 144, .h = 68};
static gfx_entity *theme_gfx[] = {&list, &grid};
static void widget_free(widget *w) { *w = (widget){0}; }
static void widget_app_entry(widget *w, int x, int y, int z, app_entry *entry) {
    assert(z == 0 && entry);
    *w = (widget){WF_VISIBLE, {x, y}, entry};
}
#define widget_grid_app_entry widget_app_entry
#define view_plot(...) (++frames)
#define devnet_note_app_list(...) (++publications)
#ifndef M_TWOPI
#define M_TWOPI (2 * M_PI)
#endif

/* Keep original C warnings visible. Only the unmodified vendor bodies mix
 * signed indices or omit use of a parameter. Our adapter retains -Werror. */
#pragma GCC diagnostic push
#pragma GCC diagnostic warning "-Wunused-parameter"
#pragma GCC diagnostic warning "-Wsign-compare"
#include "catalog_logic.h"
#pragma GCC diagnostic pop

static void hex(const void *value, size_t size) {
    if (!value || !size) putchar('-');
    else for (size_t i = 0; i < size; i++) printf("%02x", ((const u8 *)value)[i]);
}

static void metadata(const char *folder, const meta_info *m) {
    printf("M %s ", folder);
    if (m->release_date) {
        struct tm utc;
        if (!gmtime_r(&m->release_date, &utc)) abort();
        long long key = (utc.tm_year + 1900LL) * 10000000000LL +
            (utc.tm_mon + 1LL) * 100000000LL + utc.tm_mday * 1000000LL +
            utc.tm_hour * 10000LL + utc.tm_min * 100LL + utc.tm_sec;
        printf("%lld ", key);
    } else printf("- ");
    if (m->has_sort_id) printf("%d ", m->sort_id);
    else printf("- ");
    printf("%d %d ", m->ahb_access, m->no_ios_reload);
    const char *fields[] = {m->name, m->coder, m->version, m->short_description, m->long_description};
    for (size_t i = 0; i < sizeof(fields) / sizeof(fields[0]); i++) {
        hex(fields[i], fields[i] ? strlen(fields[i]) : 0);
        putchar(' ');
    }
    assert((m->args && !m->args[m->argslen]) || (!m->args && !m->argslen));
    hex(m->args, m->argslen);
    putchar('\n');
}

static void snapshot(void) {
    printf("S %u %u %u %u\n", opened, seen, closed, entry_count_all);
    for (unsigned i = 0; i < entry_count_all; i++) {
        app_entry *app = entries_all[i];
        printf("E %s %d %u %d %d\n", app->dirname, app->type, app->size,
               app->meta != NULL, app->icon != NULL);
        if (app->meta) metadata(app->dirname, app->meta);
        if (app->icon) {
            printf("I %s ", app->dirname);
            hex(app->icon->texture.pixels, app->icon->w * app->icon->h * 4);
            putchar('\n');
        }
    }
}

static void browser_row(char kind, unsigned sort, unsigned width, const char *folder) {
    app_entry *selected = browser_sel();
    unsigned base = AE_OFFSET + (first_set ? 0 : MAX_COLUMNS * ROWS);
    unsigned i = model.focus - base;
    assert(i < (unsigned)columns_current * ROWS && (model.widgets[model.focus].flags & WF_FOCUSED));
    assert(model.widgets[model.focus].app == selected);
    printf("%c %u %u %s %s %u %u %d %d %d %u %d %d", kind, sort, width, folder,
           selected ? selected->dirname : "-", top_offset + i, top_offset,
           columns_current, ROWS, columns_current * ROWS, entry_count,
           !!(model.widgets[0].flags & WF_VISIBLE), !!(model.widgets[1].flags & WF_VISIBLE));
    for (int j = 0; j < columns_current * ROWS; j++) {
        app_entry *app = model.widgets[base + j].app;
        if (app) printf(" %s", app->dirname);
    }
    putchar('\n');
}

int main(void) {
    /* Isolate the host C library's year-zero range from the target. */
    struct tm year_zero = {.tm_year = -1900, .tm_mon = 1, .tm_mday = 1, .tm_hour = 1};
    fprintf(stderr, "host-calendar:%lld\n", (long long)mktime(&year_zero));
    app_path = "apps";
    app_entry_load_all();
    snapshot();
    unsigned sort, width;
    char folder[64];
    while (scanf("%u %u %63s", &sort, &width, folder) == 3) {
        app_entry_set_sort((app_sort)sort);
        if (!width) {
            if (folder[0] == 'i') app_entry_filter(APP_FILTER_ICONSONLY);
            else app_entry_filter(current_filter);
            printf("O %u %u %s %u", sort, width, folder, entry_count);
            for (unsigned i = 0; i < entry_count; i++) printf(" %s", entries[i]->dirname);
            putchar('\n');
            continue;
        }
        app_entry_filter(current_filter);
        app_entry *app = app_entry_find(folder);
        columns_new = 1;
        view_width = width == 4 ? 852 : 640;
        widescreen = width == 4;
        browser_gen_view(BA_ADD, app);
        if (width != 1) browser_switch_mode();
        browser_row('B', sort, width, folder);

        columns_new = width;
        browser_gen_view(BA_REFRESH, app);
        browser_row('D', sort, width, folder);
    }
    if (!feof(stdin) || ferror(stdin) || ferror(stdout) || !publications ||
        frames != publications * TRANS_STEPS) abort();
    app_entries_free();
    return fflush(stdout) == EOF;
}
