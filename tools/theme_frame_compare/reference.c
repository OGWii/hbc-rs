#include <stdio.h>
#include <stdint.h>
#include <string.h>
typedef uint32_t u32;
typedef struct { u32 color; int size; const char *file; } font;
enum { FONT_APPNAME, FONT_APPDESC, FONT_DLGTITLE, FONT_LABEL, FONT_MEMO, FONT_BADGE, FONT_MAX };
static struct { font default_font, fonts[FONT_MAX]; } theme;
static font theme_fonts[FONT_MAX];
static const int default_size[] = {@SIZES@};
static const char *default_file[] = {@FILES@};
@NO_COLOR@
int main(void) {
    int id,width,i,base,target;
    while (scanf("%d %d %d %d %d",&id,&width,&i,&base,&target)==5) {
        memset(&theme,0,sizeof(theme));
        memset(theme_fonts,0,sizeof(theme_fonts));
        theme.default_font.color=base&1?0x624357ff:NO_COLOR;
        theme.default_font.size=base&2?14:0;
        theme.default_font.file=base&4?"base.ttf":NULL;
        theme.fonts[i].color=target&1?0x135775a3:NO_COLOR;
        theme.fonts[i].size=target&2?11:0;
        theme.fonts[i].file=target&4?"specific.ttf":NULL;
        theme_fonts[i].color=0xffffffff;
        @SELECTION@
        /* Badge art supplies its own palette. Observe resolved file and size. */
        u32 color=i==FONT_BADGE?0:theme_fonts[i].color;
        printf("%d %d %d %d %08x %s\n",id,width,i,
               theme_fonts[i].size?theme_fonts[i].size:default_size[i],
               color,file?file:default_file[i]);
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
