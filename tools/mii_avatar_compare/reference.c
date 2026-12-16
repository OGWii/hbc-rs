/* Pinned pose_for, state layout, RNG and animation timing precede this file. */
int main(void) {
    unsigned int fixture, ms, present;
    int reset, x, y, greet_frames, wait;
    mii_pose p;
    while (scanf("%u %d %u %u %d %d %d %d", &fixture, &reset, &ms, &present,
                 &x, &y, &wait, &greet_frames) == 8) {
        if (reset) {
            memset(&a, 0, sizeof(a));
            seed = 0x4d494921;
            a.next_look = 1;
            a.blink_at = 2;
            a.next_smile = 6;
            a.next_wave = 4;
            a.wave_from = -100;
            anim_wait = wait;
            anim_greet = greet_frames ? 2 : 0;
            body.nanims = anim_greet ? 2 : wait;
            strcpy(body.anim[0].name, "bodyWait");
            body.anim[0].frames = 120;
            body.anim[0].loop = 1;
            strcpy(body.anim[1].name, "bodyGreeting");
            body.anim[1].frames = greet_frames;
        }
        a.t = ms / 1000.0f;
        pose_for(&p, present, x, y, 16, 196, 128, 208);
        if (wait) {
            /* Report normalised elapsed milliseconds and integer blend weight.
               Rust stores target weight, C stores source. */
            printf("%u %u %d %ld %d %ld %ld\n", fixture, ms, p.anim,
                   lroundf(p.frame * (1000.f / 60)), p.from_anim,
                   lroundf(p.from_frame * (1000.f / 60)),
                   p.from_anim ? lroundf(255 * (1 - p.from_weight)) : 0);
        } else {
            printf("%u %u %d %ld %ld %ld %ld %ld\n", fixture, ms, p.expression,
                   lroundf(p.yaw * 1000), lroundf(p.head_yaw * 1000),
                   lroundf(p.head_pitch * 1000), lroundf(p.head_roll * 1000),
                   lroundf(p.bob * 1000));
        }
    }
    return !feof(stdin) || ferror(stdout);
}
