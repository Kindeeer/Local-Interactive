//! Only in a build with the feature `pilot`, which none that is given away
//! has: a pad played from a file, for tests without anyone at the pad. Lines
//! added to `pilot.txt` in the mod's folder are done one after the other:
//! `p <buttons, hex, as XInput's> <ms>`, `l|r <x> <y> <ms>` (a stick),
//! `t <left> <right> <ms>`, `w <ms>`, `key` (the page's key); `pr <buttons>
//! <x> <y> <ms>`: buttons held with the right stick (a wheel's choice);
//! `& <line>`: the same, the next lines not waiting for it.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use windows_sys::Win32::UI::Input::XboxController::XINPUT_GAMEPAD;

const NONE: XINPUT_GAMEPAD = XINPUT_GAMEPAD {
    wButtons: 0,
    bLeftTrigger: 0,
    bRightTrigger: 0,
    sThumbLX: 0,
    sThumbLY: 0,
    sThumbRX: 0,
    sThumbRY: 0,
};
static PAD: Mutex<XINPUT_GAMEPAD> = Mutex::new(NONE);
/// `front 1`: what is in front of the game counts, as in the build given away.
pub static FRONT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn pad() -> XINPUT_GAMEPAD {
    *PAD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// As the game reads it: its buttons, two triggers, four axes.
pub fn as_the_game_reads_it() -> [u8; 28] {
    let g = pad();
    let b = u32::from(g.wButtons);
    let to = [
        (0x10, 0x1),
        (0x20, 0x2),
        (0x1000, 0x4),
        (0x2000, 0x8),
        (0x4000, 0x10),
        (0x8000, 0x20),
        (0x1, 0x40),
        (0x2, 0x80),
        (0x4, 0x100),
        (0x8, 0x200),
        (0x100, 0x400),
        (0x200, 0x800),
        (0x40, 0x1000),
        (0x80, 0x2000),
    ];
    let buttons = to
        .iter()
        .filter(|t| b & t.0 != 0)
        .fold(0u32, |all, t| all | t.1);
    let axis = |v: i16| f32::from(v) / 32767.0;
    let mut out = [0; 28];
    out[..4].copy_from_slice(&buttons.to_le_bytes());
    let rest = [
        f32::from(g.bLeftTrigger) / 255.0,
        f32::from(g.bRightTrigger) / 255.0,
        axis(g.sThumbLX),
        axis(g.sThumbLY),
        axis(g.sThumbRX),
        axis(g.sThumbRY),
    ];
    for (i, v) in rest.iter().enumerate() {
        out[4 + i * 4..8 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn set(g: XINPUT_GAMEPAD, ms: u64) {
    *PAD.lock().unwrap_or_else(PoisonError::into_inner) = g;
    std::thread::sleep(Duration::from_millis(ms));
    *PAD.lock().unwrap_or_else(PoisonError::into_inner) = NONE;
    std::thread::sleep(Duration::from_millis(120));
}

fn line(l: &str) -> Option<()> {
    let w: Vec<&str> = l.split_whitespace().collect();
    let n = |i: usize| w.get(i)?.parse::<f32>().ok();
    let axis = |v: f32| (v * 32767.0) as i16;
    match *w.first()? {
        "p" => set(
            XINPUT_GAMEPAD {
                wButtons: u16::from_str_radix(w.get(1)?, 16).ok()?,
                ..NONE
            },
            n(2)? as u64,
        ),
        "pr" => set(
            XINPUT_GAMEPAD {
                wButtons: u16::from_str_radix(w.get(1)?, 16).ok()?,
                sThumbRX: axis(n(2)?),
                sThumbRY: axis(n(3)?),
                ..NONE
            },
            n(4)? as u64,
        ),
        "l" => set(
            XINPUT_GAMEPAD {
                sThumbLX: axis(n(1)?),
                sThumbLY: axis(n(2)?),
                ..NONE
            },
            n(3)? as u64,
        ),
        "r" => set(
            XINPUT_GAMEPAD {
                sThumbRX: axis(n(1)?),
                sThumbRY: axis(n(2)?),
                ..NONE
            },
            n(3)? as u64,
        ),
        // Both sticks at once, and the triggers.
        "b" => set(
            XINPUT_GAMEPAD {
                sThumbLX: axis(n(1)?),
                sThumbLY: axis(n(2)?),
                sThumbRX: axis(n(3)?),
                sThumbRY: axis(n(4)?),
                bLeftTrigger: (n(6).unwrap_or(0.0) * 255.0) as u8,
                bRightTrigger: (n(7).unwrap_or(0.0) * 255.0) as u8,
                ..NONE
            },
            n(5)? as u64,
        ),
        "t" => set(
            XINPUT_GAMEPAD {
                bLeftTrigger: (n(1)? * 255.0) as u8,
                bRightTrigger: (n(2)? * 255.0) as u8,
                ..NONE
            },
            n(3)? as u64,
        ),
        "w" => std::thread::sleep(Duration::from_millis(n(1)? as u64)),
        "key" => crate::overlay::press_the_pages_key(),
        "icons" => {
            crate::icons::OFF.store(w.get(1) == Some(&"0"), std::sync::atomic::Ordering::Release)
        }
        "forget" => crate::pause::forget(),
        "front" => FRONT.store(w.get(1) == Some(&"1"), std::sync::atomic::Ordering::Release),
        // Meanwhile: the lines after it are done as it lasts.
        "&" => {
            let rest = l.trim_start_matches('&').trim().to_owned();
            std::thread::spawn(move || line(&rest));
        }
        _ => return None,
    }
    Some(())
}

pub fn run(folder: &std::path::Path) {
    let file = folder.join("pilot.txt");
    let _ = std::fs::write(&file, "");
    std::thread::spawn(move || {
        let mut done = 0;
        loop {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let new = text.get(done..).unwrap_or_default();
            if let Some(end) = new.find('\n') {
                done += end + 1;
                let l = new[..end].trim();
                tracing::info!(l, ok = line(l).is_some(), "pilot");
            } else {
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    });
}
