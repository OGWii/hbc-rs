/* The pinned speaker functions precede this adapter. Do not start the timer. */
static void print_sample(s16 sample) {
    printf("%04x", (unsigned)(uint16_t)sample);
}
static int codecs(const char *mode) {
    int length, value, row = 0;
    const int chan = 0;
    struct {
        const s16 *pcm;
        u32 count, pos;
        u8 format, report[22];
        coder co;
    } spk[1];
    while (scanf("%d", &length) == 1) {
        if (length < 0 || length > 10000) return 2;
        s16 *samples = malloc(((size_t)length + 1) * sizeof(*samples));
        if (!samples) return 2;
        for (int j = 0; j < length; ++j) {
            if (scanf("%d", &value) != 1 || value < -32768 || value > 32767) {
                free(samples);
                return 2;
            }
            samples[j] = (s16)value;
        }
        spk[chan].pcm = samples;
        spk[chan].count = length;
        spk[chan].pos = 0;
        spk[chan].format = !strcmp(mode, "pcm") ? WIISPK_PCM : WIISPK_ADPCM;
        spk[chan].co = (coder){0, 127};
        printf("%d ", ++row);
        while (spk[chan].pos < spk[chan].count) {
            u32 block, n, i, bytes;
            u8 *r = spk[chan].report;
            /* PINNED_PACKET_PAYLOAD */
            for (i = 0; i < bytes; ++i) printf("%02x", r[i + 2]);
            spk[chan].pos += n;
        }
        puts("-");
        free(samples);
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
