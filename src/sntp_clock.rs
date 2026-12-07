//! Read one SNTP response without changing the console clock or timebase.
pub(crate) const UNIX_AT_WII_EPOCH: i64 = 946_684_800;
const NTP_AT_UNIX_EPOCH: i64 = 2_208_988_800;
const ERA: i64 = 1 << 32;
pub(crate) const PACKET_BYTES: usize = 48;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClockError {
    InvalidReply,
    ConsoleDate,
}

pub(crate) fn request(local_seconds: u32, token: u32) -> ([u8; PACKET_BYTES], [u8; 8]) {
    let mut out = [0; PACKET_BYTES];
    out[0] = (4 << 3) | 3; // NTPv4, client.
    let nominal = i64::from(local_seconds) + UNIX_AT_WII_EPOCH + NTP_AT_UNIX_EPOCH;
    let mut stamp = [0; 8];
    stamp[..4].copy_from_slice(&(nominal as u32).to_be_bytes());
    stamp[4..].copy_from_slice(&token.to_be_bytes());
    out[40..48].copy_from_slice(&stamp);
    (out, stamp)
}

pub(crate) fn sample(packet: &[u8], stamp: [u8; 8], local_seconds: u32) -> Result<i64, ClockError> {
    let Some(header) = packet.get(..PACKET_BYTES) else {
        return Err(ClockError::InvalidReply);
    };
    let version = (header[0] >> 3) & 7;
    let mode = header[0] & 7;
    if !(3..=4).contains(&version)
        || mode != 4
        || header[0] >> 6 == 3
        || !(1..=15).contains(&header[1])
        || header[24..32] != stamp
        || header[40..48] == [0; 8]
        || header[32..40] == [0; 8]
    {
        return Err(ClockError::InvalidReply);
    }
    // Reject a server that advertises uncertainty larger than four seconds.
    let dispersion = u32::from_be_bytes(header[8..12].try_into().unwrap());
    if dispersion > 4 * 65536 {
        return Err(ClockError::InvalidReply);
    }
    let reference = i64::from(local_seconds) + UNIX_AT_WII_EPOCH + NTP_AT_UNIX_EPOCH;
    let candidate = i64::from(u32::from_be_bytes(header[40..44].try_into().unwrap()));
    let nearest = candidate + ((reference - candidate + ERA / 2).div_euclid(ERA)) * ERA;
    Ok(nearest - NTP_AT_UNIX_EPOCH)
}

pub(crate) fn local_at_sample(utc: i64, current: u32) -> Result<u32, ClockError> {
    // Wii local time has no timezone metadata. Keep the closest supported
    // quarter-hour offset and reject large corrections. No guessing a date.
    let local = i64::from(current) + UNIX_AT_WII_EPOCH;
    let delta = local.checked_sub(utc).ok_or(ClockError::ConsoleDate)?;
    if !(-12 * 3600 - 450..=14 * 3600 + 450).contains(&delta) {
        return Err(ClockError::ConsoleDate);
    }
    let zone = ((delta + 450).div_euclid(900)) * 900;
    if !(-12 * 3600..=14 * 3600).contains(&zone) || (zone - delta).abs() > 450 {
        return Err(ClockError::ConsoleDate);
    }
    u32::try_from(utc + zone - UNIX_AT_WII_EPOCH).map_err(|_| ClockError::ConsoleDate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(token: [u8; 8], utc: i64) -> [u8; 48] {
        let mut packet = [0; 48];
        packet[0] = (4 << 3) | 4;
        packet[1] = 2;
        packet[24..32].copy_from_slice(&token);
        let t = ((utc + NTP_AT_UNIX_EPOCH) as u32).to_be_bytes();
        packet[32..36].copy_from_slice(&t);
        packet[40..44].copy_from_slice(&t);
        packet
    }

    #[test]
    fn validates_mode_timestamp_stratum_and_quality() {
        let local = 833_000_000;
        let (_, token) = request(local, 0xaabb_ccdd);
        let valid = response(token, UNIX_AT_WII_EPOCH + i64::from(local));
        let utc = sample(&valid, token, local).unwrap();
        assert_eq!(local_at_sample(utc, local), Ok(local));
        for (i, byte) in [(0, 0x23), (1, 0), (23 + 1, 0), (8, 0xff), (0, 0xe4)] {
            let mut corrupt = valid;
            corrupt[i] ^= if i == 24 { 0x80 } else { 0 };
            if i != 24 {
                corrupt[i] = byte;
            }
            assert_eq!(
                sample(&corrupt, token, local),
                Err(ClockError::InvalidReply)
            );
        }
        assert_eq!(
            sample(&valid[..40], token, local),
            Err(ClockError::InvalidReply)
        );
    }

    #[test]
    fn unfolds_era_after_2036_and_preserves_wii_local_offset() {
        let wii_utc = 1_410_000_000;
        let local = wii_utc - 5 * 3600 - 27;
        let utc = i64::from(wii_utc) + UNIX_AT_WII_EPOCH;
        let (_, token) = request(local, 5);
        let reply = response(token, utc);
        assert_eq!(sample(&reply, token, local), Ok(utc));
        assert_eq!(local_at_sample(utc, local), Ok(local + 27));
        assert_eq!(
            local_at_sample(utc + 3 * 86400, local),
            Err(ClockError::ConsoleDate)
        );
    }
}
