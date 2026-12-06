"""Verify production HBC display and NAND startup events in Dolphin."""

import time

from test_hbc_ui_dolphin import parse_events


def verify_video_boot_events(events, *, title_source=None, fifo_conflict=False):
    """Require ordered VI, PAD, title/ISFS, DI submission, GX and scanout events."""
    milestones = []
    for event in events:
        if event['name'] == 'video_boot':
            stage = event.get('stage')
            if stage == 'title_ready':
                observed = event.get('source')
                if observed not in ('direct', 'installed') or (
                    title_source is not None and observed != title_source
                ):
                    raise RuntimeError(f'Unexpected title directory source: {event}')
            milestones.append(stage)
        elif event['name'] == 'startup_scanout':
            if event.get('retrace') != 'observed':
                raise RuntimeError(f'Unexpected scanout status: {event}')
            milestones.append('scanout')
        elif event['name'] == 'disc_handoff':
            if event.get('status') != 'drained':
                raise RuntimeError(f'Unsafe disc handoff status: {event}')
            milestones.append('disc_drained')
    expected = ['vi_ready', 'pad_ready', 'title_ready', 'isfs_ready', 'disc_submitted', 'gx_start']
    if fifo_conflict:
        expected += ['disc_drained']
    else:
        expected += ['gx_ready', 'theme_resolved', 'settings_resolved', 'controls_start', 'scanout']
    if milestones != expected:
        raise RuntimeError(f'Expected video startup order {expected}; got {milestones}')
    return milestones


def wait_for_video_boot(log, child_offset, timeout, *, title_source=None, fifo_conflict=False):
    deadline = time.monotonic() + timeout
    events = []
    terminal_event = 'disc_handoff' if fifo_conflict else 'startup_scanout'
    while time.monotonic() < deadline:
        with log.open('rb') as stream:
            stream.seek(child_offset)
            # A writer can append while this file is being read. Check only complete lines.
            complete_lines, _, _ = stream.read().rpartition(b'\n')
            events = parse_events(complete_lines.decode(errors='replace'))
        if any(event['name'] == terminal_event for event in events):
            if fifo_conflict and b'video initialization failed: GxFifo(AlreadyActive)' not in complete_lines:
                raise RuntimeError('The forced GX FIFO conflict was not observed')
            return verify_video_boot_events(events, title_source=title_source, fifo_conflict=fifo_conflict)
        time.sleep(0.1)
    raise RuntimeError(f'No child {terminal_event} during video startup probe: {events[-12:]}')


def verify_dolphin_power_shutdown(console, status, forced):
    """Require a guest STM poweroff after the host's first shutdown signal."""
    _, signal, after_signal = console.partition(b'A signal was received.')
    before_poweroff, terminal, _ = after_signal.partition(
        b'IOCTL_STM_IDLE or IOCTL_STM_SHUTDOWN received, shutting down')
    return {'success': bool(terminal) and status == 0 and not forced,
            'host_signal_seen': bool(signal), 'guest_stm_poweroff': bool(terminal),
            'application_power_request': b'name=system_power_request' in before_poweroff,
            'exit_code': status, 'forced': forced}
