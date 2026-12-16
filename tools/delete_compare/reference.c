// Pinned dialog outcome; all handlers below observe UI state only.
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>

enum { PADS_A = 1, PADS_B = 2, BA_REMOVE, BA_REFRESH, DLGMT_CONFIRM, DLGMT_ERROR,
       DLGB_YESNO, DLGB_OK };
typedef struct { int focus, widget_count; } view;
typedef struct { const char *dirname; } app_entry;

static view browser, detail, *v_current, *v_browser, *v_detail;
static app_entry application = {"demo"}, *app_sel;
static const char *text_delete = "Delete?", *text_error_delete = "%s";
static char charbuf[16];
static int event, requested;

static void dialog_fade(view *v, bool in) {
    if (v != &detail || in) abort();
}
static void view_free(view *v) {
    if (v != &detail) abort();
}
static void browser_gen_view(int action, app_entry *app) {
    if ((action != BA_REMOVE && action != BA_REFRESH) || app) abort();
}
static bool manage_run(view *v, const char *name, const void *unused,
                       int size, int kind) {
    if (v != &browser || name != application.dirname || unused || size || kind) abort();
    ++requested;
    return true;
}
static void app_entry_remove(app_entry *app) {
    if (app != &application || requested != 1) abort();
}
static bool view_back(const view *v, unsigned bu) {
    if (!v) abort();
    return (bu & PADS_B) != 0;
}
static void view_set_focus(view *v, int focus) {
    v->focus = focus;
}
static int show_message(view *parent, int type, int kind, const char *text,
                        int focus) {
    if (parent != &browser || type != DLGMT_CONFIRM || kind != DLGB_YESNO ||
        text != text_delete) abort();
    view modal = {6 + focus, 8}, *v = &modal;
    unsigned bd = PADS_A, bu = event == 1 || event == 2 ? PADS_B : 0;
    if (event == 2 || event == 4 || event == 5) view_set_focus(v, 6);
    if (event == 3) view_set_focus(v, 7);
    int res;
    for (;;) {
#include "decide.inc"
    return res;
}

int main(void) {
    int width, count, selected, fields, ordinal = 0;
    while ((fields = scanf("%d %d %d %d", &width, &count, &selected, &event)) == 4) {
        if (width < 1 || selected < 0 || selected >= count) abort();
        browser.focus = selected;
        detail.focus = 8;
        v_current = v_detail = &detail;
        v_browser = &browser;
        app_sel = &application;
        requested = 0;
        unsigned bd = PADS_A;
        do {
#include "close.inc"
        } while (false);
        if (v_detail || (app_sel == NULL) != (requested == 1)) abort();
        int focus = requested ? -1 : browser.focus;
        int page = requested ? -1 : browser.focus / (width * 5) * width * 5;
        printf("%d %d %d %d %d\n", ++ordinal, v_current == &browser, focus, page, requested);
    }
    return fields != EOF || ferror(stdin) || fflush(stdout) != 0;
}
