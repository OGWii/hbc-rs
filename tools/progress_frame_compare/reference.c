/* Record the C geometry and queued gradient, not a rendered framebuffer. */
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
typedef uint8_t u8;
typedef int8_t s8;
typedef int16_t s16;
typedef uint16_t u16;
typedef uint32_t u32;
enum { TEX_LAYER_DIALOGS = 0, FA_RIGHT, FA_EM_CENTERED, FONT_LABEL, COL_DEFAULT, GFXE_GRADIENT };
@DIALOG_CONSTANTS@
typedef struct {
    int type,w,h;
    struct { u32 c1,c2,c3,c4; } gradient;
} gfx_entity;
typedef struct { int x,y; gfx_entity *source; } gfx_queue_entry;
typedef struct {
    struct { int max; gfx_entity *gradient; } progress;
    struct { gfx_queue_entry gfx_entries[1]; } layers[3];
} widget;
typedef struct { struct { int x,y; } coords; widget widgets[1]; } view;
typedef struct { u32 ul,ur,lr,ll; } theme_gradient_t;
typedef struct { u32 rgba[4]; } mxml_node_t;
enum { MXML_DESCEND_FIRST };
static mxml_node_t *mxmlFindElement(mxml_node_t *a,mxml_node_t *b,const char *e,
                                    void *unused1,void *unused2,int mode) {
    (void)b; (void)e; (void)unused1; (void)unused2; (void)mode;
    return a;
}
static bool _get_color(mxml_node_t *node, const char *corner, u32 *color) {
    if (corner[0] == 'u') *color = node->rgba[corner[6] == 'l' ? 0 : 1];
    else *color = node->rgba[corner[6] == 'l' ? 2 : 3];
    return true;
}
@XML_GRADIENT@
static struct { theme_gradient_t progress; } theme;
static gfx_entity art={.w=@ART_W@,.h=@ART_H@}, bar;
enum { THEME_PROGRESS };
static gfx_entity *theme_gfx[] = {&art};
static int view_width,view_height=480;
static view active;
static char current[5];
static void gfx_qe_entity(gfx_queue_entry *q,gfx_entity *g,int x,int y,int z,u32 color) {
    (void)z; (void)color;
    *q=(gfx_queue_entry){x,y,g};
}
#define font_plot_string(q,c,f,s,...) snprintf(current,sizeof current,"%s",s)
@GFX_GRADIENT@
/* The host requires bounded formatting. For values 0..100 the original
   five-byte buffer holds the four printable bytes and its terminator. */
#undef sprintf
#define sprintf(buffer,fmt,...) snprintf(buffer, sizeof buffer, fmt, __VA_ARGS__)
@SET_PROGRESS@
#undef sprintf
static view *view_new(int count,const view *parent,int x,int y,int z,int flags) {
    (void)count; (void)parent; (void)z; (void)flags;
    active=(view){.coords={x,y}};
    return &active;
}
static void widget_progress(widget *w,int x,int y,int z,const char *caption,const char *note,u32 max) {
    (void)x; (void)y; (void)z; (void)caption; (void)note;
    w->progress.max=max;
    w->progress.gradient=&bar;
}
#define view_plot(...) ((void)c)
@DIALOG_PROGRESS@
@DIALOG_FADE@
int main(void) {
    int id,p,variant,width,stage;
    while (scanf("%d %d %d %d %d",&id,&p,&variant,&width,&stage)==5) {
        @DEFAULT_GRADIENT@
        if (variant) {
            mxml_node_t input={{0x135799ff,0xa13521ff,0x0b6b28a9,0xc149b3fa}};
            if (!_get_gradient(&input,"progress_gradient",&theme.progress)) return 2;
        }
        view_width=width;
        view *v=dialog_progress(NULL,"test","",100);
        dialog_fade(v,true);
        widget_set_progress(&v->widgets[0],p);
        gfx_queue_entry q=v->widgets[0].layers[0].gfx_entries[0];
        printf("%d %d %d %d %d %d %d %s",id,width,stage,v->coords.x,v->coords.y,
               art.w,art.h,current + (p==0 || p < 10 ? 2 : (p < 100 ? 1 : 0)));
        if (q.source->w)
            printf(" %d %d %d %d %08x %08x %08x %08x",v->coords.x+q.x,v->coords.y+q.y,
                   q.source->w,q.source->h,q.source->gradient.c1,q.source->gradient.c2,
                   q.source->gradient.c3,q.source->gradient.c4);
        else printf(" none");
        putchar('\n');
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
