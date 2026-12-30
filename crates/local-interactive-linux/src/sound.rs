//! The mod's sounds, through the host's.

use std::sync::{Mutex, PoisonError};

/// A sound's samples from -1 to 1, one channel (what were more are one),
/// and how many there are a second. From a WAV of 16 bits.
fn samples(wav: &[u8]) -> Option<(u32, Vec<f32>)> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(wav.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(wav.get(at..at + 4)?.try_into().ok()?));
    if wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut form) = (12, None);
    loop {
        let name = wav.get(at..at + 4)?;
        let long = u32_at(at + 4)? as usize;
        let body = at + 8;
        if name == b"fmt " {
            let (kind, channels, bits) = (u16_at(body)?, u16_at(body + 2)?, u16_at(body + 14)?);
            if !matches!(kind, 1 | 0xFFFE) || bits != 16 || channels == 0 {
                return None;
            }
            form = Some((u32_at(body + 4)?, usize::from(channels)));
        } else if name == b"data" {
            let (rate, channels) = form?;
            let end = body.checked_add(long)?.min(wav.len());
            let each = wav[body..end].chunks_exact(2 * channels).map(|frame| {
                let all = frame.chunks_exact(2);
                let sum: f32 = all
                    .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])))
                    .sum();
                sum / channels as f32 / 32768.0
            });
            return Some((rate, each.collect()));
        }
        at = body.checked_add(long)?.checked_add(long & 1)?;
    }
}

/// Plays it in place of the one that plays; false: it could not be.
pub fn play(wav: &'static [u8]) -> bool {
    /// Those played, by where the WAV is: the host may read them for as long
    /// as they play. (There are a few, each as loud as was chosen.)
    type Read = Vec<(usize, &'static (u32, Vec<f32>))>;
    static READ: Mutex<Read> = Mutex::new(Vec::new());
    let Some((ctx, play)) =
        crate::game::host().and_then(|h| Some((h.audio.ctx, h.audio.clip_play_pcm?)))
    else {
        return false;
    };
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    let key = wav.as_ptr() as usize;
    let sound = match read.iter().find(|r| r.0 == key) {
        Some(r) => r.1,
        None => {
            let Some(sound) = samples(wav) else {
                return false;
            };
            let sound: &'static _ = Box::leak(Box::new(sound));
            read.push((key, sound));
            sound
        }
    };
    let (rate, all) = sound;
    // SAFETY: the host's own function, from any thread; samples that stay.
    unsafe { play(ctx, 0, *rate, 1, all.as_ptr(), all.len(), 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_is_read() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        wav.extend([1, 0, 2, 0]); // two channels
        wav.extend(48_000u32.to_le_bytes());
        wav.extend([0; 6]);
        wav.extend([16, 0]);
        wav.extend(b"LIST\x03\0\0\0abc\0data\x08\0\0\0");
        for v in [16384i16, -16384, -32768, -32768] {
            wav.extend(v.to_le_bytes());
        }
        assert_eq!(samples(&wav), Some((48_000, vec![0.0, -1.0])));
        // Cut short, another kind, or none.
        assert_eq!(samples(&wav[..wav.len() - 4]).unwrap().1, [0.0]);
        let mut other = wav.clone();
        other[34] = 8;
        assert_eq!(samples(&other), None);
        assert_eq!(samples(b"RIFF"), None);
    }
}
