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

/// `deaf 1`: as where the mod is not let onto the game's thread.
pub static DEAF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn pad() -> XINPUT_GAMEPAD {
    *PAD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// As the game reads it: its buttons, two triggers, four axes.
pub fn as_the_game_reads_it() -> [u8; 28] {
    let g = pad();
    let b = u32::from(g.wButtons);
    let to = crate::input::BUTTONS;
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
        // `time 0`: the game is held without its time being stopped; `time 2`:
        // only that is stopped; `time 1`: as in the build given away.
        "time" => {
            let is = w.get(1).copied();
            let order = std::sync::atomic::Ordering::Release;
            crate::pause::TIME_OFF.store(is == Some("0"), order);
            crate::pause::ONLY_TIME.store(is == Some("2"), order);
        }
        // `text`: the game's code as it is now, the others' changes in it.
        "text" => {
            let image = crate::here::image();
            let mut out = Vec::new();
            let mut page = [0u8; 0x1000];
            // (Its first part, by its own header.)
            for at in (0x1000..0x5c0_0000).step_by(0x1000) {
                if !crate::input::read_into(image + at, &mut page) {
                    break;
                }
                out.extend_from_slice(&page);
            }
            _ = std::fs::write("text.bin", out);
        }
        // `theirs <name>`: the icons the game has now, to a file.
        "theirs" => {
            *THEIRS.lock().unwrap_or_else(PoisonError::into_inner) = Some((*w.get(1)?).to_owned());
        }
        "way" => {
            let text = crate::gps::way_now();
            std::fs::write(format!("way-{}.txt", w.get(1)?), text).ok()?;
        }
        // Where to, how high (900 and more: not known), whether a
        // thing, how high the street is.
        "tp" => crate::tele::want(larp_achievements::Teleport {
            x: n(1)?,
            y: n(2)?,
            z: n(3).filter(|z| *z < 900.0),
            close: n(4) == Some(1.0),
            street: n(5),
            under: n(6) == Some(1.0),
        }),
        "goal" => crate::straight::want(n(1).zip(n(2))),
        // On foot, in a vehicle, arrows (0 none, else which colour), signals,
        // no motorways, both ways.
        "gps" => {
            let on = |i| n(i) == Some(1.0);
            let colour = n(3)? as usize;
            crate::gps::try_it(larp_achievements::Gps {
                on_foot: n(1)? as u8,
                in_vehicle: n(2)? as u8,
                arrows: colour > 0,
                arrow_color: larp_achievements::ArrowColor::ALL[colour.max(1) - 1],
                signals: on(4),
                no_motorways: on(5),
                wrong_way: on(6),
                ..larp_achievements::Gps::OFF
            });
        }
        // `gangs <hash>...`: what the game has as looted of each hideout.
        "gangs" => {
            let all = w[1..].iter().filter_map(|h| h.parse().ok()).collect();
            *GANGS.lock().unwrap_or_else(PoisonError::into_inner) = all;
        }
        // `families`: which kinds of encounters wait, or are over.
        "families" => std::fs::write("families.tsv", families()?).ok()?,
        "front" => FRONT.store(w.get(1) == Some(&"1"), std::sync::atomic::Ordering::Release),
        "deaf" => DEAF.store(w.get(1) == Some(&"1"), std::sync::atomic::Ordering::Release),
        // `sdl`: a pad the port itself finds (SDL's own virtual one), not
        // put behind its back; `s <x> <y> <rx> <ry> <buttons, hex> <ms>`: that
        // one moved.
        "sdl" => sdl_begin()?,
        // `vk <hex> <ms>`: a key held, as the port asks Windows for it.
        "vk" => {
            let order = std::sync::atomic::Ordering::Release;
            KEY.store(usize::from_str_radix(w.get(1)?, 16).ok()?, order);
            std::thread::sleep(Duration::from_millis(n(2)? as u64));
            KEY.store(0, order);
            std::thread::sleep(Duration::from_millis(120));
        }
        // `ahead`: the port takes the game for the one in front.
        "ahead" => {
            let slots = crate::mouse::as_if_in_front();
            tracing::info!(slots, "pilot: as if in front");
        }
        "s" => {
            let buttons = u32::from_str_radix(w.get(5)?, 16).ok()?;
            sdl_put([n(1)?, n(2)?, n(3)?, n(4)?], buttons)?;
            std::thread::sleep(Duration::from_millis(n(6)? as u64));
            sdl_put([0.0; 4], 0)?;
            std::thread::sleep(Duration::from_millis(120));
        }
        // Meanwhile: the lines after it are done as it lasts.
        "&" => {
            let rest = l.trim_start_matches('&').trim().to_owned();
            std::thread::spawn(move || line(&rest));
        }
        _ => return None,
    }
    Some(())
}

/// The port's own pad is there: the game has none of the pilot's.
pub static BY_SDL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static KEY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// SDL's handle of it.
static SDL_PAD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn sdl(name: &std::ffi::CStr) -> Option<usize> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let dll: Vec<u16> = "SDL3.dll\0".encode_utf16().collect();
    // SAFETY: two names that end in a zero; the library stays loaded.
    unsafe {
        let dll = GetModuleHandleW(dll.as_ptr());
        if dll.is_null() {
            return None;
        }
        GetProcAddress(dll, name.as_ptr().cast()).map(|f| f as usize)
    }
}

fn sdl_begin() -> Option<()> {
    // Its version (its size), its type (a gamepad), 6 axes, 15 buttons.
    #[repr(C, align(8))]
    struct Desc([u8; 136]);
    let mut desc = Desc([0; 136]);
    desc.0[..4].copy_from_slice(&136u32.to_le_bytes());
    desc.0[4..6].copy_from_slice(&1u16.to_le_bytes());
    desc.0[12..14].copy_from_slice(&6u16.to_le_bytes());
    desc.0[14..16].copy_from_slice(&15u16.to_le_bytes());
    let name = c"Test pad";
    desc.0[40..48].copy_from_slice(&(name.as_ptr() as usize).to_le_bytes());
    let (attach, open) = (
        sdl(c"SDL_AttachVirtualJoystick")?,
        sdl(c"SDL_OpenJoystick")?,
    );
    // SAFETY: SDL 3's own functions, by its header; it copies what it is
    // told of.
    let pad = unsafe {
        let attach: unsafe extern "C" fn(*const Desc) -> u32 = std::mem::transmute(attach);
        let open: unsafe extern "C" fn(u32) -> *mut std::ffi::c_void = std::mem::transmute(open);
        let id = attach(&desc);
        tracing::info!(id, "pilot: a pad of SDL's");
        if id == 0 {
            return None;
        }
        open(id)
    };
    SDL_PAD.store(pad as usize, std::sync::atomic::Ordering::Release);
    BY_SDL.store(!pad.is_null(), std::sync::atomic::Ordering::Release);
    (!pad.is_null()).then_some(())
}

fn sdl_put(axes: [f32; 4], buttons: u32) -> Option<()> {
    let pad = SDL_PAD.load(std::sync::atomic::Ordering::Acquire) as *mut std::ffi::c_void;
    let (axis, button) = (
        sdl(c"SDL_SetJoystickVirtualAxis")?,
        sdl(c"SDL_SetJoystickVirtualButton")?,
    );
    if pad.is_null() {
        return None;
    }
    // SAFETY: as above, with the pad it opened.
    unsafe {
        let axis: unsafe extern "C" fn(*mut std::ffi::c_void, i32, i16) -> bool =
            std::mem::transmute(axis);
        let button: unsafe extern "C" fn(*mut std::ffi::c_void, i32, bool) -> bool =
            std::mem::transmute(button);
        for (i, v) in axes.iter().enumerate() {
            // (Up is below zero there.)
            let v = if i % 2 == 1 { -v } else { *v };
            axis(pad, i as i32, (v * 32767.0) as i16);
        }
        // (The triggers at rest are all the way down.)
        axis(pad, 4, i16::MIN);
        axis(pad, 5, i16::MIN);
        for i in 0..15 {
            button(pad, i, buttons & (1 << i) != 0);
        }
    }
    Some(())
}

static GANGS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

static THEIRS: Mutex<Option<String>> = Mutex::new(None);

fn theirs(name: &str) {
    let mut out = String::new();
    if let Some(h) = crate::here::here() {
        out += &format!("here\t{}\t{}\t{}\n", h.x, h.y, h.z);
    }
    let all = crate::theirs::all(crate::here::image(), |_| true);
    for i in all.unwrap_or_default() {
        let [x, y, z] = i.at;
        out += &format!("{:x}\t{:08x}\t{x}\t{y}\t{z}\n", i.number, i.sprite);
    }
    _ = std::fs::write(format!("theirs-{name}.txt"), out);
}

pub fn on_the_games_thread() {
    let name = (THEIRS.lock().unwrap_or_else(PoisonError::into_inner)).take();
    if let Some(name) = name {
        theirs(&name);
    }
    const FLAGS: usize = 0x3c0_b860;
    const CODE: [(usize, usize, u64); 1] = [(FLAGS, 0x52, 0x5467_fedd_0760_9796)];
    let all = std::mem::take(&mut *GANGS.lock().unwrap_or_else(PoisonError::into_inner));
    if all.is_empty() || !crate::straight::known(crate::here::image(), &CODE) {
        return;
    }
    // SAFETY: known, on the game's thread.
    let flags = |&h: &u32| unsafe { crate::straight::ask(FLAGS, &[u64::from(h)]) }[0];
    let told: Vec<String> = all.iter().map(|h| format!("{h}={:x}", flags(h))).collect();
    tracing::info!("GANGS {}", told.join(" "));
}

/// The table of the encounters' kinds: a hash and what is kept of it.
fn families() -> Option<String> {
    let image = crate::here::image();
    let mut head = [0u8; 16];
    crate::stats::copy(image + 0x7bd_6130, &mut head).then_some(())?;
    let word = |m: &[u8], i: usize| u64::from_le_bytes(m[i..i + 8].try_into().unwrap());
    let (groups, first) = (word(&head, 0) as u32 as usize, word(&head, 8) as usize);
    let mut all = vec![0u8; groups.min(4096) * 0x110];
    crate::stats::copy(first, &mut all).then_some(())?;
    let mut out = String::new();
    for g in all.chunks_exact(0x110) {
        for i in (0..16).filter(|&i| g[i] < 0x80) {
            let at = 0x10 + i * 0x10;
            out += &format!("{:016x}\t{:016x}\n", word(g, at), word(g, at + 8));
        }
    }
    Some(out)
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
