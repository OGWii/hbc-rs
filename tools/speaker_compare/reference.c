/* The pinned speaker functions precede this adapter. Do not start the timer. */
static void print_sample(s16 sample) {
    printf("%04x", (unsigned)(uint16_t)sample);
}
static int codecs(const char *mode) {
    int length, value, row = 0;
    while (scanf("%d", &length) == 1) {
        coder co = {0,127};
        unsigned nibble = 0;
        printf("%d ", ++row);
        for (int i = 0; i < length; ++i) {
            if (scanf("%d", &value) != 1 || value < -32768 || value > 32767) return 2;
            /* Pinned timer's PCM/ADPCM payload conversion, without transfer. */
            if (!strcmp(mode, "pcm")) printf("%02x", (u8)(s8)((s16)value >> 8));
            else {
                unsigned code = encode(&co, value);
                if (!(i & 1)) nibble = code << 4;
                else printf("%02x", nibble | code);
            }
        }
        if ((length & 1) && !strcmp(mode, "adpcm")) printf("%02x", nibble);
        puts("-");
    }
    return !feof(stdin);
}

int main(int argc, char **argv) {
    if (argc < 2) return 1;
    if (!strcmp(argv[1], "speaker-tune")) {
        for (int i = 0; i < 2; ++i) {
            snd sound;
            snd_make(&sound, test_notes, sizeof(test_notes) / sizeof(test_notes[0]), i ? WIISPK_PCM : WIISPK_ADPCM);
            if (!sound.pcm) return 3;
            for (u32 j = 0; j < sound.count; ++j) print_sample(sound.pcm[j]);
            free(sound.pcm);
            putchar('\n');
        }
    } else if (!strcmp(argv[1], "speaker-wav-input") || !strcmp(argv[1], "speaker-wav-output")) {
        trace_samples = !strcmp(argv[1], "speaker-wav-input");
        for (int i = 2; i < argc; ++i) {
            u32 count = 0;
            s16 *dummy = wiispk_load_wav(argv[i], 60, &count);
            if (!dummy) return 4;
            if (!trace_samples)
                for (u32 j = 0; j < count; ++j) print_sample(dummy[j]);
            free(dummy);
            putchar('\n');
        }
    } else if (!strcmp(argv[1], "speaker-pcm") || !strcmp(argv[1], "speaker-adpcm")) {
        return codecs(argv[1] + 8);
    } else return 5;
    return ferror(stdout);
}
