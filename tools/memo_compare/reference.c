/* The shared host adapter uses controlled 3 px glyphs and pinned C widgets. */
int main(void) {
    const char *texts[] = {@TEXTS@};
    int id,kind,index,width,height,scroll;
    while (scanf("%d %d %d %d %d %d",&id,&kind,&index,&width,&height,&scroll)==6) {
        widget w={0};
        line_height=10;
        widescreen=false;
        int limit=kind==1 ? width*3+1 : width;
        widget_memo(&w,12,20,1,limit,height,texts[index],FA_CENTERED);
        int max=(w.memo.y_max-w.memo.y_min)/line_height;
        if (max < 0) max=0;
        widget_scroll_memo(&w,-scroll*line_height);
        int start=(w.memo.y_max-w.coords.y)/line_height;
        int visible=height/line_height;
        int last=start+visible;
        if (last > row_count) last=row_count;
        int y=kind==2 ? w.coords.y+start*line_height : 0;
        printf("%d %d %d %d %d",id,kind,max,y,last-start);
        for (int i=start;i<last;++i) {
            printf(" :");
            for (const char *s=rows[i];s&&*s;++s)
                if (*s!='\r') printf("%02x",(unsigned char)*s);
        }
        putchar('\n');
        for (int i=0;i<row_count;++i) free((void *)rows[i]);
        for (int i=0;i<64;++i) free(w.layers[i].gfx_entries);
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
