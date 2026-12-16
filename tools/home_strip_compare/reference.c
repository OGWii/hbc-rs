/* Compile the original portable HOME layout/paint logic with an inert canvas. */
#include <stdlib.h>
#include "ov_ui.c"

static const ov_font font = { .height = 16 };
static const ov_theme fonts = { .regular = &font, .bold = &font, .title = &font };
const ov_theme *ov_th = &fonts;

int ov_text_width(const ov_font *f, const char *s) { return strlen(s) * 6; }
static bool strip_caption(const char *text) {
    return !strcmp(text,"DEV") || !strcmp(text,"HBC") || !strcmp(text,"Exit") ||
           !strcmp(text,"Shot") || !strcmp(text,"Save") || !strcmp(text,"WiiMote");
}
int ov_text(ov_canvas *c,const ov_font *f,int x,int y,const char *s,ov_color col) {
    int width = ov_text_width(f,s);
    if (strip_caption(s)) printf(" %s,%d,%d",!strcmp(s,"WiiMote") ? "controller-role" : s,x+width/2,y);
    return x+width;
}
ov_color ov_rgb(int r,int g,int b) { return (ov_color){r,g,b}; }
void ov_noclip(ov_canvas *c) {}
void ov_clip(ov_canvas *c,int x,int y,int w,int h) {}
void ov_panel(ov_canvas *c,int x,int y,int w,int h,int radius,ov_color a,
              ov_color b,ov_color bot,ov_color border,int alpha) {}
void ov_fill(ov_canvas *c,int x,int y,int w,int h,ov_color color,int alpha) {}
void ov_disc(ov_canvas *c,int x,int y,int r,ov_color color) {}
void ov_glow(ov_canvas *c,int x,int y,int w,int h,int r,int size,ov_color color,int alpha) {}
void ov_sprite_at(ov_canvas *c,const ov_sprite *s,int x,int y,float angle,int sx) {}
static void fixture(ov_ext *e,int slot) {
    strcpy(e->app,"HBC fixture");
    strcpy(e->clock,"07:17");
    strcpy(e->slot[0],"HBC");
    strcpy(e->slot[1],slot == 0 ? "Shot" : slot == 1 ? "" : "Save");
    e->exit_mask=14;
}
static void print_geometry(const ov_ui *ui) {
    for (int i=0; i<ui->n; ++i) {
        const ov_item *item=&ui->items[i];
        if (item->kind==K_PANEL) printf(" %d,%d,%d,%d",item->x,item->y,item->w,item->h);
    }
    printf(" %d %d %d",5,ui->focus-ID_BAR,ui->menu);
    for (int i=0; i<5; ++i) {
        const ov_item *it=find(ui,ID_BAR+i);
        if (i==4 && strcmp(it->text,"WiiMote")) abort();
        const char *name=i==4 ? "controller-role" : it->text[0] ? it->text : "-";
        printf(" %d,%d,%d,%d,%d,%s",it->x,it->y,it->w,it->h,usable(it),name);
    }
}
static int level(const ov_ui *ui) { return @RAW_LEVEL@; }
int main(void) {
    int id,kind,width,phase,slot,a,b;
    while (scanf("%d %d %d %d %d %d %d",&id,&kind,&width,&phase,&slot,&a,&b)==7) {
        ov_ui ui;
        ov_ext e={0};
        ov_init(&ui,width,480);
        fixture(&e,slot);
        printf("%d %d",id,kind);
        ui.open_t=phase;
        if (kind==1) {
            ui.menu=a ? MENU_WM : MENU_NONE;
            ui.paused=b;
            printf(" %d",ui.paused ? 0 : 256-level(&ui));
        } else {
            layout(&ui,&e);
            if (kind==0) {
                ov_canvas canvas={0};
                print_geometry(&ui);
                ov_draw(&ui,&e,&canvas);
            } else {
                int index=hit(&ui,a,b);
                printf(" %d %d",index!=0,index==0 ? ui.focus-ID_BAR : index-ID_BAR);
            }
        }
        putchar('\n');
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
