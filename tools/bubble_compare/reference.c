#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifndef M_TWOPI
#define M_TWOPI 6.28318530717958647692
#endif
#ifndef M_PI_4
#define M_PI_4 0.78539816339744830962
#endif
#define COL_DEFAULT 0xffffffff
/* Preserve the pinned C abs-on-float conversion without a compiler warning. */
#define abs(x) abs((int)(x))
typedef int32_t s32;
typedef uint32_t u32;

typedef float f32;
typedef struct { f32 x,y,z; } gfx_coordinates;
typedef struct { int w,h; } gfx_entity;
typedef struct {
    struct { gfx_coordinates coords; f32 scale,rad; u32 color; const gfx_entity *entity; } entity;
} gfx_queue_entry;
@CONFIG@
static int view_width, view_height, time_minute;
#define time(unused) (time_minute * 60)
static gfx_entity bubble_image = {64,64};
static void gfx_qe_entity(gfx_queue_entry *q, const gfx_entity *art, f32 x, f32 y,
                          int z, u32 color) {
    q->entity.coords=(gfx_coordinates){x,y+art->h,z};
    q->entity.scale=1.0f;
    q->entity.rad=0.0f;
    q->entity.entity=art;
    q->entity.color=color;
}
#define gfx_frame_push(queue,count) ((void)(queue),(void)(count))
@STATE@
@RAND@
@DENSITY@
@POP@
@UPDATE@
@POP_ALL@

/* Trace Reborn's scale and translation for the no-roll texture path.
   The test does not submit a GX matrix or render pixels. */
typedef f32 Mtx[2][3];
static void translate(Mtx m,float x,float y,float z) {
    (void)z;
    m[0][2] += x;
    m[1][2] += y;
}
#define guMtxIdentity(m) do { memset((m),0,sizeof(m)); (m)[0][0]=1; (m)[1][1]=1; } while (0)
#define guMtxTransApply(m,ignored,x,y,z) translate(m,x,y,z)
#define guMtxScale(m,x,y,z) do { (m)[0][0]=(x); (m)[1][1]=(y); } while (0)
#define guMtxConcat(a,b,m) do { (m)[0][0]*=(a)[0][0]; (m)[1][1]*=(a)[1][1]; \
    (m)[0][2]=(a)[0][0]*(b)[0][2]; (m)[1][2]=(a)[1][1]*(b)[1][2]; } while (0)
#define guMtxRotRad(m,axis,angle) abort()
static void geometry(const gfx_queue_entry *entry) {
    Mtx m,m2;
    const f32 wf=entry->entity.entity->w,hf=entry->entity.entity->h;
    const f32 xf=-view_width/2.f+entry->entity.coords.x,
              yf=view_height/2.f-entry->entity.coords.y,
              zf=0;
    @SCALE@
    const f32 w=wf*m[0][0],h=hf*m[1][1];
    printf(" %.3f %.3f %.3f %.3f",view_width/2.f+m[0][2],view_height/2.f-m[1][2]-h,w,h);
}
static void start(int width,int minute) {
    view_width=width;
    view_height=480;
    time_minute=1440*10+BUBBLE_MIN_TIME+minute;
    bubble_count=-1;
    for (int i=0;i<3;++i) tex_bubbles[i]=&bubble_image;
    /* Reborn bubbles_init runs this first in bubbles_theme_reinit and once
       again before the first frame. Preserve the clock divider phase. */
    bubble_update_count();
    bubble_update_count();
}
static int active(void) {
    int n=0;
    for (int i=0;i<bubble_count;++i) if (!bubbles[i].popped) ++n;
    return n;
}
static int layers[32], layer_count;
static gfx_queue_entry entry_bg, entry_throbber;
static void record_layer(int value,int count) {
    while (count-- > 0) {
        if (layer_count >= 32) abort();
        layers[layer_count++] = value;
    }
}
static void frame_layers(int count) {
    enum { view_bubbles=1, logo_shown=0, throbber_enabled=1 };
    const gfx_queue_entry *av = NULL;
    #define gfx_frame_start() (layer_count=0)
    #undef gfx_frame_push
    #define gfx_frame_push(q,n) record_layer((q)==&entry_bg?0:(q)==&entry_throbber?2:3,n)
    #define bubble_update(wm,x,y) record_layer(1,count)
    #define view_push_view(v,alpha) ((void)0)
    // The unused avatar and logo branches still require typed placeholders.
    #define entry_logo entry_bg
    @FRAME_LAYER@
    #undef gfx_frame_start
    #undef gfx_frame_push
    #undef bubble_update
    #undef view_push_view
    #undef entry_logo
}
int main(void) {
    int id,kind,width,from,to,tick;
    srand(11);
    while(scanf("%d %d %d %d %d %d",&id,&kind,&width,&from,&to,&tick)==6) {
        if (tick==0) {
            start(width,from);
            if (kind==3) {
                int profile=to;
                bubble *b=&bubbles[0];
                b->x=(profile&1)?7.0f:100.0f;
                b->py=200.0f;
                b->xm=(profile&2)?4.0f:8.0f;
                b->step=M_PI_4*2;
                b->val=0;
                b->speed=2;
                b->popped=0;
                gfx_qe_entity(&entries_bubbles[0],tex_bubbles[0],b->x,b->py-64.0f,-2,COL_DEFAULT);
                entries_bubbles[0].entity.scale=(profile&2)?0.75f:0.5f;
            }
        }
        printf("%d %d",id,kind);
        if (kind==0) printf(" %d",bubble_count);
        else if (kind==1) {
            if(tick>0) {
                time_minute=1440*10+BUBBLE_MIN_TIME+to;
                bubble_update(false,0,0);
            }
            printf(" %d",bubble_count);
        } else if(kind==2) {
            for (int i=0;i<to && i<bubble_count;++i) bubble_pop(i);
            for (int repeat=0; repeat<2; ++repeat) {
                int before=active();
                bubble_popall();
                printf(" %d",before-active());
            }
        } else if(kind==3) {
            if (tick>0) bubble_update(false,0,0);
            geometry(&entries_bubbles[0]);
        } else if (kind==4) {
            frame_layers(from);
            frame_layers(to);
            for (int i=0;i<layer_count;++i) printf(" %d",layers[i]);
        } else return 2;
        putchar('\n');
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
