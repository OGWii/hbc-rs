/* Observe pre-GX geometry only. Supply the requested view and load flags. */
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
typedef int16_t s16;
typedef float f32;
typedef struct { int w,h,id; } gfx_entity;
typedef struct {
    struct { f32 x,y,rad; const gfx_entity *art; } entity;
    struct { int x,y,w,h; } scissor;
} gfx_queue_entry;
typedef int cursor_type;
typedef struct { gfx_entity *tex[2]; int hotspot_x,hotspot_y; } cursor;
enum { CUR_STD, CUR_DRAG, CUR_MAX, COL_DEFAULT = 0, WF_ENABLED = 1, WF_VISIBLE = 2 };
@CURSOR_LAYER@
#define ASSET(name, ...) static gfx_entity name = { __VA_ARGS__ }
ASSET(cursor_shade, @CURSOR_SHADE@, 0);
ASSET(cursor_pic, @CURSOR_PIC@, 1);
ASSET(cursor_drag_shade, @CURSOR_DRAG_SHADE@, 2);
ASSET(cursor_drag, @CURSOR_DRAG@, 3);
ASSET(arrow_left, @ARROW_LEFT@, 0);
ASSET(arrow_right, @ARROW_RIGHT@, 0);
ASSET(gecko, @GECKO@, 0);
ASSET(lan, @LAN@, 0);
ASSET(throbber, @THROBBER@, 0);
ASSET(background, 640, 480, 0);
ASSET(logo, 320, 64, 0);
#undef ASSET
enum { THEME_ARROW_LEFT, THEME_ARROW_RIGHT, THEME_GECKO, THEME_GECKO_ACTIVE,
       THEME_LAN, THEME_LAN_ACTIVE, THEME_THROBBER, THEME_BACKGROUND, THEME_LOGO,
       THEME_ARROW_LEFT_FOCUS, THEME_ARROW_RIGHT_FOCUS };
static gfx_entity *theme_gfx[] = {&arrow_left,&arrow_right,&gecko,&gecko,&lan,&lan,
    &throbber,&background,&logo,&arrow_left,&arrow_right};
static cursor cursors[CUR_MAX];
#define tex_from_png(asset,unused,w,h) (&asset)
#define cursor_shade_png cursor_shade
#define cursor_pic_png cursor_pic
#define cursor_drag_shade_png cursor_drag_shade
#define cursor_drag_png cursor_drag
static int view_width,view_height;
static gfx_queue_entry entry_bg,entry_logo,entry_throbber;
static bool gecko_active,lan_active;
typedef struct {
    struct { int x,y; const gfx_entity *art; bool active; } widgets[4];
    int widget_count;
} view;
static view view_slots = { .widget_count = 4 }, *v_browser = &view_slots;
static bool inited_widgets;
#define widget_image(slot,X,Y,layer,art_primary,...) do { \
    (slot)->x = (X); (slot)->y = (Y); (slot)->art = (art_primary); \
} while (0)
#define widget_set_flag(slot,flag,on) do { if ((flag)==WF_ENABLED) (slot)->active = (on); } while (0)
#define widget_free(slot) ((void)(slot))
#define loader_gecko_initialized() gecko_active
#define loader_tcp_initializing() false
#define loader_tcp_initialized() lan_active
static void gfx_qe_entity(gfx_queue_entry *q, const gfx_entity *art, f32 x, f32 y,
                          int layer, uint32_t color) {
    (void)layer;
    (void)color;
    q->entity.x = x;
    q->entity.y = y;
    q->entity.art = art;
}
@CURSOR_INIT@
@CURSOR_QUEUE@
@BROWSER_SETUP@
@VIEW_SETUP@
static void network_update(void) {
    int frame = 1;
    #define widget_toggle_flag(slot,flag) ((void)(slot))
    @NETWORK_UPDATE@
}
static void emit_art(int x, int y, const gfx_entity *art) {
    printf(" %d %d %d %d", x,y,art->w,art->h);
}
static void emit_float(f32 v) {
    u32 bits;
    memcpy(&bits,&v,sizeof(v));
    printf(" %08x",bits);
}
static int rect_end(int start,int length,int limit) {
    if (length < 1 || start >= limit || start + length <= 0) return 0;
    return start + length > limit ? limit : start + length;
}
int main(void) {
    int ident,kind,wide,a,b,c,d,tw,th;
    cursors_init();
    while (scanf("%d %d %d %d %d %d %d %d %d",&ident,&kind,&wide,&a,&b,&c,&d,&tw,&th)==9) {
        if (wide) { @WIDE@ } else { @STANDARD@ }
        printf("%d %d",ident,kind);
        switch (kind) {
        case 0: {
            struct { int fbWidth,efbHeight; } mode={tw,th}, *vmode=&mode;
            float px_width,px_height;
            @PIXEL_SCALE@
            /* Clip input to the viewport before applying Reborn's unrounded
               projection. GX register rounding and display are not under test. */
            int x=a<0?0:a, y=b<0?0:b;
            int w=rect_end(a,c,view_width)-x, h=rect_end(b,d,view_height)-y;
            if (w <= 0 || h <= 0) printf(" none");
            else {
                emit_float(x*px_width); emit_float(y*px_height);
                emit_float(w*px_width); emit_float(h*px_height);
            }
            break;
        }
        case 1:
            browser_theme_reinit();
            printf(" %d %d",view_width,view_height);
            emit_art(v_browser->widgets[1].x,v_browser->widgets[1].y,v_browser->widgets[1].art);
            break;
        case 2: {
            gfx_queue_entry q[2];
            cursors_queue(q,c,a,b,0);
            for (int i=0;i<2;++i) {
                printf(" %d",q[i].entity.art->id);
                emit_art((int)q[i].entity.x,(int)q[i].entity.y,q[i].entity.art);
            }
            break;
        }
        case 3:
            browser_theme_reinit();
            lan_active=a; gecko_active=b;
            network_update();
            for (int i=2;i<4;++i) {
                printf(" %d",v_browser->widgets[i].active);
                emit_art(v_browser->widgets[i].x,v_browser->widgets[i].y,v_browser->widgets[i].art);
            }
            break;
        case 4:
            view_theme_reinit();
            emit_art((int)entry_throbber.entity.x,(int)entry_throbber.entity.y,entry_throbber.entity.art);
            break;
        default:
            return 2;
        }
        putchar('\n');
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
