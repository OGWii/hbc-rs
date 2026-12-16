/* Host only. Include the pinned implementation to exercise its local decoder. */
#include "miidraw.c"

static int model(const mii_res *res) {
    uint8_t raw[MII_SIZE];
    int key = 0;
    while (fread(raw, 1, sizeof(raw), stdin) == sizeof(raw)) {
        mii m;
        mii_model md;
        mii_model_opts opts = {64, MII_EXPR_BIT(MII_EXPR_NORMAL), NULL, 0, 0};
        mii_unpack(raw, &m);
        if (mii_model_build(res, &m, &opts, &md) < 0)
            return 2;
        const mii_mesh *face = &md.part[MII_PART_FACELINE];
        if (face->count != 3 || !face->v)
            return 3;
        printf("%d %06x %06x %06x %06x %06x %06x %d %d %d %d %d %d %d\n",
               key++, md.part[MII_PART_NOSE].color >> 8, md.part[MII_PART_FOREHEAD].color >> 8,
               md.part[MII_BODY_TORSO].color >> 8, md.part[MII_BODY_HIPS].color >> 8,
               md.part[MII_BODY_LEG].color >> 8, md.part[MII_BODY_HAND].color >> 8,
               (int)lroundf(md.head_y * 1000), (int)face->v[17], (int)face->v[5],
               (int)face->v[14], md.part[MII_PART_MASK].count, md.part[MII_PART_NOSELINE].count,
               md.part[MII_PART_GLASS].count);
        mii_model_free(&md);
    }
    return !feof(stdin) || ferror(stdin);
}

static int mask(const mii_res *res) {
    uint8_t raw[MII_SIZE];
    while (fread(raw, 1, sizeof(raw), stdin) == sizeof(raw)) {
        mii m;
        mii_unpack(raw, &m);
        for (int size = 64; size <= 128; size *= 2) {
            mii_model md;
            if (mii_model_make(res, &m, size, &md) < 0)
                return 4;
            for (int i = 0; i < MII_EXPR_COUNT; i++) {
                const mii_tex *t = &md.mask[i];
                if (!t->rgba || t->w != size || t->h != size
                    || fwrite(t->rgba, 4, size * size, stdout) != (size_t)(size * size))
                    return 5;
            }
            mii_model_free(&md);
        }
    }
    return !feof(stdin) || ferror(stdin);
}

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    int rc;
    if (strcmp(argv[1], "mii-texture-wrap") == 0) {
        uint8_t data[64];
        while (fread(data, 1, sizeof(data), stdin) == sizeof(data)) {
            mii_tex t;
            if (tex_decode(data, sizeof(data), &t) < 0) return 6;
            printf("%d %d %d %d\n", data[6], data[7], t.wrap_s, t.wrap_t);
            tex_free(&t);
        }
        rc = !feof(stdin) || ferror(stdin);
    } else {
        mii_res res;
        if (mii_res_load(&res, argv[2]) < 0) return 7;
        if (!strcmp(argv[1], "mii-model-materials")) rc = model(&res);
        else if (!strcmp(argv[1], "mii-expression-masks")) rc = mask(&res);
        else rc = 8;
        mii_res_free(&res);
    }
    return rc || ferror(stdout);
}
