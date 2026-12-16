/* Pinned local C state operations precede this driver. No sockets open. */
static int argument;
static int reply_status;
static bool tcp_read(int descriptor, u8 *out, u32 n, void *a, void *b) {
    (void)descriptor; (void)a; (void)b;
    memset(out, 0, n);
    argument = (int)n;
    return true;
}
static void devfile_reply(int descriptor, int status, void *out, u32 len) {
    (void)descriptor; (void)out; (void)len;
    reply_status = status;
}
@HEADER_BODY@

static int to_key(unsigned action) {
    switch (action & ~OV_ANY) {
    case OV_UP: return 'u'; case OV_DOWN: return 'd'; case OV_LEFT: return 'l';
    case OV_RIGHT: return 'r'; case OV_A: return 'a'; case OV_B: return 'b';
    case OV_HOME: return 'h'; case OV_1: return '1'; case OV_2: return '2'; case OV_WAV: return 'w';
    default: return -1;
    }
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    int index = 0;
    if (!strcmp(argv[1], "key-header")) {
        u8 bytes[16];
        while (fread(bytes, 1, sizeof(bytes), stdin) == sizeof(bytes)) {
            argument = 0;
            reply_status = -EINVAL;
            passing_header(0, bytes);
            printf("%d %d\n", ++index, reply_status ? -1 : argument);
        }
    } else {
        u8 packet[65];
        while (fread(packet, 1, sizeof(packet), stdin) == sizeof(packet)) {
            int value = -1;
            switch (packet[0]) {
            case 'r': agent_key_clear(); key_wait = 0; break;
            case 'p': push_keys(packet + 2, packet[1]); break;
            case 'o': value = key_count ? agent_key_pop() : -1; break;
            case 'h': value = hbc_agent_home_pending() ? 'h' : -1; break;
            case 'c': agent_key_clear(); break;
            case 't': value = to_key(read_input()); break;
            case 'b':
                agent_key_clear();
                key_wait = 0;
                push_keys(packet + 2, 1);
                value = to_key(read_input());
                if (value == '1' || value == '2' || value == 'w') value = -1;
                break;
            default: return 2;
            }
            printf("%d %d\n", ++index, value);
        }
    }
    return !feof(stdin) || ferror(stdin) || ferror(stdout);
}
