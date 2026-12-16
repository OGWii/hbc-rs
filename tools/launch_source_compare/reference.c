/* Pinned C allocation and file-read code precede this adapter. */
static int place(void) {
    unsigned lo, hi, len, row = 0;
    while (scanf("%u %u %u", &lo, &hi, &len) == 3) {
        low = lo;
        high = hi;
        void *const blob = blob_alloc(len);
        const unsigned current = high;
        blob_free(blob);
        printf("%u %u %u %u\n", ++row, (unsigned)(uintptr_t)blob, current, high);
    }
    return !feof(stdin);
}

static int payloads(void) {
    unsigned len, row = 0;
    char path[64];
    while (scanf("%63s %u", path, &len) == 2) {
        u8 *const bytes = calloc(len, 1);
        ld_load_arg ta = {.cmd = LDC_FILE, .fd = open(path, O_RDONLY),
                          .data = bytes, .data_len = len};
        if (!ta.data || ta.fd < 0) return 3;
        if (!load_plain_file(&ta)) return 4;
        load_result target;
        load_result *result = &target;
        /* KEEP_DATA */
        if (result->data != bytes || result->data_len != len || ta.progress != len) return 5;
        printf("%u ", ++row);
        for (u32 i = 0; i < result->data_len; ++i) printf("%02x", result->data[i]);
        putchar('\n');
        free(bytes);
    }
    return !feof(stdin);
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    if (!strcmp(argv[1], "launch-source-bounds")) return place();
    if (!strcmp(argv[1], "launch-source-payload")) return payloads();
    return 2;
}
