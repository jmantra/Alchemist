//! The notes of a Standard MIDI File, for the sequencer's and the arpeggiator's imports.
//! (Echoes Pro Studio reads them with its project crate, lg-core.)

/// Ticks per quarter note of the positions [`notes`] gives.
pub const PPQ: u32 = 960;

/// Every track's notes as (position at [`PPQ`], pitch, velocity), in order; None when `data` isn't a
/// MIDI file that can be read (or counts in SMPTE time).
pub fn notes(data: &[u8]) -> Option<Vec<(u32, u8, u8)>> {
    if data.get(..4)? != b"MThd" {
        return None;
    }
    let tracks = be16(data, 10)?;
    let division = be16(data, 12)?;
    if division & 0x8000 != 0 || division == 0 {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 8usize.checked_add(be32(data, 4)? as usize)?;
    for _ in 0..tracks {
        if data.get(at..at.checked_add(4)?)? != b"MTrk" {
            break;
        }
        let len = be32(data, at + 4)? as usize;
        let end = (at + 8).checked_add(len)?;
        track(data.get(at + 8..end)?, PPQ as f64 / division as f64, &mut out)?;
        at = end;
    }
    out.sort();
    Some(out)
}

fn track(d: &[u8], scale: f64, out: &mut Vec<(u32, u8, u8)>) -> Option<()> {
    let mut i = 0;
    let mut tick = 0u64;
    let mut status = 0u8;
    // (channel, pitch) -> (position, velocity) of the notes held; a note counts once it ends
    let mut open: std::collections::HashMap<(u8, u8), (u32, u8)> = Default::default();
    while i < d.len() {
        tick += vlq(d, &mut i)? as u64;
        let mut b = *d.get(i)?;
        if b & 0x80 != 0 {
            i += 1;
            if b < 0xF0 {
                status = b;
            }
        } else {
            b = status;
        }
        match b {
            0xFF => {
                let kind = *d.get(i)?;
                i += 1;
                skip(d, &mut i)?;
                if kind == 0x2F {
                    break;
                }
            }
            0xF0 | 0xF7 => skip(d, &mut i)?,
            _ => {
                let kind = b & 0xF0;
                let n = if kind == 0xC0 || kind == 0xD0 { 1 } else { 2 };
                let pitch = *d.get(i)?;
                let vel = if n == 2 { *d.get(i + 1)? } else { 0 };
                i += n;
                match kind {
                    0x90 if vel > 0 => {
                        open.insert((b & 0x0F, pitch), ((tick as f64 * scale).round() as u32, vel));
                    }
                    0x80 | 0x90 => {
                        if let Some((pos, vel)) = open.remove(&(b & 0x0F, pitch)) {
                            out.push((pos, pitch, vel));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Some(())
}

/// Past a meta or SysEx event's body.
fn skip(d: &[u8], i: &mut usize) -> Option<()> {
    let end = (vlq(d, i)? as usize).checked_add(*i)?;
    if end > d.len() {
        return None;
    }
    *i = end;
    Some(())
}

fn vlq(d: &[u8], i: &mut usize) -> Option<u32> {
    let mut v = 0u32;
    for _ in 0..4 {
        let b = *d.get(*i)?;
        *i += 1;
        v = (v << 7) | u32::from(b & 0x7F);
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn be16(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(o..o + 2)?.try_into().ok()?))
}

fn be32(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(division: u16, tracks: &[&[u8]]) -> Vec<u8> {
        let mut f = b"MThd\0\0\0\x06\0\x01".to_vec();
        f.extend((tracks.len() as u16).to_be_bytes());
        f.extend(division.to_be_bytes());
        for t in tracks {
            f.extend(b"MTrk");
            f.extend((t.len() as u32).to_be_bytes());
            f.extend(*t);
        }
        f
    }

    #[test]
    fn notes_of_every_track_in_order() {
        // a tempo; two notes with running status, the second ended by velocity 0
        let a: &[u8] = &[0, 0xFF, 0x51, 3, 7, 0xA1, 0x20, 0, 0x90, 60, 100, 0x83, 0x60, 60, 0, 0, 64, 90, 0x83, 0x60, 64, 0, 0, 0xFF, 0x2F, 0];
        // a program change, a SysEx, then a note half a beat in; one more that never ends
        let b: &[u8] = &[0, 0xC1, 5, 0, 0xF0, 2, 1, 0xF7, 0x81, 0x70, 0x91, 48, 70, 10, 0x81, 48, 64, 0, 0x91, 50, 1, 0, 0xFF, 0x2F, 0];
        assert_eq!(notes(&file(480, &[a, b])), Some(vec![(0, 60, 100), (480, 48, 70), (960, 64, 90)]));
        assert_eq!(notes(&file(480, &[])), Some(vec![]));
    }

    #[test]
    fn broken_files_are_refused() {
        let t: &[u8] = &[0, 0x90, 60, 100, 0x60, 0x80, 60, 0, 0, 0xFF, 0x2F, 0];
        let good = file(96, &[t]);
        assert_eq!(notes(&good).unwrap().len(), 1);
        // cut anywhere: nothing read, or a clean refusal, never a panic
        for n in 0..good.len() {
            let _ = notes(&good[..n]);
        }
        assert_eq!(notes(b"MThd"), None);
        assert_eq!(notes(b"RIFF1234WAVE"), None);
        assert_eq!(notes(&file(0xE728, &[t])), None, "SMPTE time");
    }
}
