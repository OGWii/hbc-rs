// Host-only driver. Include the pinned reader to observe its local header offset.
#include <ctype.h>
#include <stdbool.h>
#include <stdint.h>
#include <strings.h>
#include "unzip.c"

typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
#define gprintf(...) ((void)0)

#include "theme_check.h"

static void check(int result) {
    if (result != UNZ_OK) {
        fprintf(stderr, "unexpected Reborn unzip result: %d\n", result);
        exit(2);
    }
}

static void bytes(unzFile file) {
    u8 block[8192];
    check(unzOpenCurrentFile(file));
    for (;;) {
        int n = unzReadCurrentFile(file, block, sizeof(block));
        if (n < 0) check(n);
        if (!n) break;
        for (int i = 0; i < n; ++i) printf("%02x", block[i]);
    }
    check(unzCloseCurrentFile(file));
    putchar('\n');
}

int main(int argc, char **argv) {
    static u8 data[256 * 1024];
    size_t len = fread(data, 1, sizeof(data), stdin);
    if (argc < 2 || !len || !feof(stdin) || ferror(stdin)) return 1;
    if (!strcmp(argv[1], "path")) {
        char directory[256] = {0};
        u32 size = 0;
        bool valid = manage_check_zip_app(data, (u32)len, directory, &size);
        printf("V %d\n", valid);
        return 0;
    }
    bool theme = !strcmp(argv[1], "theme");
    bool accepted = theme && manage_check_zip_theme(data, (u32)len);
    unzFile file = unzOpen(data, len);
    unz_global_info info = {0};
    if (file) check(unzGetGlobalInfo(file, &info));
    if (!strcmp(argv[1], "bundle")) {
        if (!file) return 4;
        char directory[256] = {0};
        u32 size = 0;
        bool valid = manage_check_zip_app(data, (u32)len, directory, &size);
        printf("A %lu %s %u\n", info.number_entry, valid ? directory : "-", valid ? size : 0);
        check(unzClose(file));
        return 0;
    }
    if (theme) printf("T %lu %d\n", info.number_entry, accepted);
    if (!info.number_entry) return file ? unzClose(file) : 0;

    char name[256];
    printf("P %lu\n", info.number_entry);
    for (uLong i = 0; i < info.number_entry; ++i) {
        if (i) check(unzGoToNextFile(file));
        unz_file_info entry;
        check(unzGetCurrentFileInfo(file, &entry, name, sizeof(name), NULL, 0, NULL, 0));
        if (!entry.size_filename || entry.size_filename >= sizeof(name)) return 3;
        bool directory = name[entry.size_filename - 1] == '/';
        printf("E %lu %s %d %lu %lu %lu %lu %lu %lu\n", i, name, directory,
               entry.flag, entry.compression_method, entry.crc, entry.compressed_size,
               entry.uncompressed_size, ((unz_s *)file)->cur_file_info_internal.offset_curfile);
        if (!directory) {
            printf("X %s ", name);
            bytes(file);
        }
    }
    if (accepted) {
        check(unzLocateFile(file, theme_fn_xml, 2));
        check(unzGetCurrentFileInfo(file, NULL, name, sizeof(name), NULL, 0, NULL, 0));
        printf("N %s\n", name);
    }
    for (int i = 2; i < argc; ++i) {
        int result = unzLocateFile(file, argv[i], 1);
        printf("Q %s ", argv[i]);
        if (result == UNZ_END_OF_LIST_OF_FILE) puts("-");
        else {
            check(result);
            printf("%lu\n", ((unz_s *)file)->cur_file_info_internal.offset_curfile);
        }
        if (accepted) {
            result = unzLocateFile(file, argv[i], 2);
            printf("F %s ", argv[i]);
            if (result == UNZ_END_OF_LIST_OF_FILE) puts("-");
            else {
                check(result);
                bytes(file);
            }
        }
    }
    check(unzClose(file));
    return 0;
}
