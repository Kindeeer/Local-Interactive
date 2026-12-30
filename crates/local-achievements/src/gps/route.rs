//! By which roads the game's way to the player's destination goes: not by
//! motorways, or against one-way roads too. The game keeps, with a way, what
//! it was asked for; where that is not as the player wants it, the game is
//! asked once more, for the same destination. So a way is changed once for
//! each destination, and is the game's own again once this is off (or
//! somebody else drives: a taxi goes by it).

use std::time::{Duration, Instant};

use larp_achievements::Gps;

use crate::mem::game;

use super::way::{LEADS_TO, OWN, place_of};
use super::{HAS_WAY, LOOKS_FOR_WAY, ask, known, read_into, read_u64};

/// What the game begins to look for a way with, and what makes the first
/// part of a destination that is an icon's (not called: how that is made).
const BEGIN: usize = 0x2a7_80e0;
/// Those, but not the nine bytes in each in which they ask for their
/// thread's own memory; and what is held meanwhile (`icons`).
pub(super) const CODE: [(usize, usize, u64); 6] = [
    (BEGIN, 0x15f, 0x80a3_defc_296d_ff81),
    (0x2a7_8248, 0x5ea, 0xc9a3_27b7_b4fd_5d34),
    (0x2a7_8840, 0x23, 0x9d3b_9971_1d7d_34b9),
    (LOCK, 0x12, 0xcb2a_3e3b_d286_0ac4),
    (LOCK + 0x1b, 0x25, 0xeed3_6f37_943a_6add),
    (UNLOCK, 0x20, 0x3d5f_b45e_89b9_57c9),
];
const LOCK: usize = 0x4b40;
const UNLOCK: usize = 0x4d9_dab0;
const LOCKED: usize = 0xaad_44e0;
/// What keeps the ways, and what a destination that is an icon's is.
const KEEPER: usize = 0x745_7d40;
const AN_ICONS: usize = 0x630_eb90;
const ICONS: u8 = 4;

/// What a way was asked for with, from `LEADS_TO` on: whether it is drawn,
/// some numbers, how it is drawn, the rules, the kinds of roads.
const KEPT: usize = 0x80;
const RULES: usize = 0x34;
const KINDS: usize = 0x40;
/// And where the destination is (its icon's number in that).
const TO: usize = 0x70;
/// In the rules: one-way roads are only taken as they go. In the kinds:
/// motorways are taken.
const ONE_WAY: u32 = 1 << 1;
const MOTORWAYS: u32 = 1 << 0;

/// Not asked again sooner than this; and so long without one there is none.
const ASK_EACH: Duration = Duration::from_millis(700);
const NONE_BY: Duration = Duration::from_millis(1500);

/// What a request looks like to the game.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Request {
    way: u8,
    drawn: [u8; 2],
    _0: u8,
    numbers: [u32; 3],
    look: u32,
    flags: u32,
    rules: u32,
    /// Which points it may go by, begin at and end at: twelve bytes each.
    by: [u32; 3],
    from: [u32; 3],
    at: [u32; 3],
    more: u32,
    _1: u32,
    to: usize,
    last: u32,
    _2: u32,
}

/// A destination: an icon.
#[repr(C, align(16))]
struct To {
    what: usize,
    kind: u8,
    _0: [u8; 7],
    icon: u32,
    more: u32,
}

/// What the game keeps of the one asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Asked {
    request: Request,
    icon: u32,
    more: u32,
}

/// Two of its rules: one-way roads as they go, and motorways.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rules {
    one_way: bool,
    motorways: bool,
}

/// The destination's, and what was done.
#[derive(Debug, Clone, Copy)]
struct Pin {
    icon: u32,
    /// As the game had them.
    own: Rules,
    /// Without motorways there is none.
    needs_motorways: bool,
    asked: Option<Instant>,
}

#[derive(Debug)]
pub(super) struct Route {
    pin: Option<Pin>,
    /// Whether the game is the one known.
    can: Option<bool>,
    /// The way there is now is not by the game's own rules.
    changed: bool,
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

impl Asked {
    /// From what the game keeps, `LEADS_TO` on, and of the icon.
    fn of(kept: &[u8; KEPT], (icon, more): (u32, u32)) -> Asked {
        let w = |at| word(kept, at);
        Asked {
            request: Request {
                way: OWN as u8,
                drawn: [kept[1], 1],
                _0: 0,
                numbers: [w(0x4), w(0x8), w(0xc)],
                look: w(0x20),
                flags: w(0x2c),
                rules: w(RULES),
                by: [w(0x38), w(0x3c), w(KINDS)],
                from: [w(0x44), w(0x48), w(0x4c)],
                at: [w(0x50), w(0x54), w(0x58)],
                more: w(0x5c),
                _1: 0,
                to: 0,
                last: w(0x24),
                _2: 0,
            },
            icon,
            more,
        }
    }

    fn read() -> Option<Asked> {
        let way = place_of(OWN)?;
        let mut kept = [0u8; KEPT];
        if !read_into(way + LEADS_TO, &mut kept) || kept[0] != ICONS {
            return None;
        }
        let to = read_u64(way + LEADS_TO + TO).filter(|&t| t > 0x1_0000)? as usize;
        let mut icon = [0u8; 8];
        read_into(to + 0x18, &mut icon).then(|| Asked::of(&kept, (word(&icon, 0), word(&icon, 4))))
    }

    fn rules(&self) -> Rules {
        Rules {
            one_way: self.request.rules & ONE_WAY != 0,
            motorways: self.request.by[2] & MOTORWAYS != 0,
        }
    }

    fn with(mut self, rules: Rules) -> Asked {
        let r = &mut self.request;
        r.rules = r.rules & !ONE_WAY | if rules.one_way { ONE_WAY } else { 0 };
        r.by[2] = r.by[2] & !MOTORWAYS | u32::from(rules.motorways);
        self
    }

    /// # Safety
    /// The game's code is the one known, and this is its thread.
    unsafe fn ask(&self) {
        let image = crate::here::image();
        let to = To {
            what: image + AN_ICONS,
            kind: ICONS,
            _0: [0; 7],
            icon: self.icon,
            more: self.more,
        };
        let mut request = self.request;
        request.to = &raw const to as usize;
        type One = unsafe extern "win64" fn(usize);
        type Begin = unsafe extern "win64" fn(usize, *const Request);
        // SAFETY: as the caller has it; the game copies what it is given.
        unsafe {
            let lock: One = std::mem::transmute(image + LOCK);
            let unlock: One = std::mem::transmute(image + UNLOCK);
            let begin: Begin = std::mem::transmute(image + BEGIN);
            // (Nothing is asked where it could not be held.)
            if game(image + LOCK, || lock(image + LOCKED)).is_some() {
                game(image + BEGIN, || {
                    begin(image + KEEPER, &raw const request);
                });
                game(image + UNLOCK, || unlock(image + LOCKED));
            }
        }
    }
}

impl Pin {
    /// The rules there are to be.
    fn wanted(&self, gps: &Gps, drives: bool) -> Rules {
        if !drives {
            return self.own;
        }
        Rules {
            one_way: self.own.one_way && !gps.wrong_way,
            motorways: self.own.motorways && (!gps.no_motorways || self.needs_motorways),
        }
    }
}

impl Route {
    pub const fn new() -> Route {
        Route {
            pin: None,
            can: None,
            changed: false,
        }
    }

    pub fn changed(&self) -> bool {
        self.changed
    }

    fn can(&mut self) -> bool {
        *self.can.get_or_insert_with(|| {
            let can = known(crate::here::image(), &CODE);
            tracing::info!(can, "asking the game for another way");
            can
        })
    }

    /// The way is by the rules the player wants, while they drive.
    ///
    /// # Safety
    /// The game's code is the one known, and this is its thread.
    pub unsafe fn look(&mut self, gps: &Gps, drives: bool, now: Instant) {
        let wants = gps.no_motorways || gps.wrong_way;
        if !wants && !self.changed || !self.can() {
            return;
        }
        let Some(asked) = Asked::read() else {
            (self.pin, self.changed) = (None, false);
            return;
        };
        let rules = asked.rules();
        let mut pin = match self.pin {
            Some(pin) if pin.icon == asked.icon => pin,
            _ => Pin {
                icon: asked.icon,
                own: rules,
                needs_motorways: false,
                asked: None,
            },
        };
        if !gps.no_motorways {
            pin.needs_motorways = false;
        }
        // SAFETY: as the caller has it.
        let is = |what| unsafe { ask(what, &[OWN as u64]) }[0] & 0xff != 0;
        let since = |d| (pin.asked).is_none_or(|at| now.saturating_duration_since(at) >= d);
        if !is(LOOKS_FOR_WAY) && since(ASK_EACH) {
            if !rules.motorways && pin.own.motorways && since(NONE_BY) && !is(HAS_WAY) {
                pin.needs_motorways = true;
            }
            let wanted = pin.wanted(gps, drives);
            if wanted != rules {
                tracing::debug!(?rules, ?wanted, "another way is asked for");
                // SAFETY: as the caller has it, and its code known.
                unsafe { asked.with(wanted).ask() };
                pin.asked = Some(now);
                self.changed = wanted != pin.own;
            }
        }
        self.pin = Some(pin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_made_again_from_what_is_kept() {
        assert_eq!(size_of::<Request>(), 0x60);
        assert_eq!(std::mem::offset_of!(Request, rules), 0x18);
        assert_eq!(std::mem::offset_of!(Request, by), 0x1c);
        assert_eq!(std::mem::offset_of!(Request, from), 0x28);
        assert_eq!(std::mem::offset_of!(Request, at), 0x34);
        assert_eq!(std::mem::offset_of!(Request, more), 0x40);
        assert_eq!(std::mem::offset_of!(Request, to), 0x48);
        assert_eq!(std::mem::offset_of!(Request, last), 0x50);
        assert_eq!(std::mem::offset_of!(To, icon), 0x10);
        let mut kept = [0u8; KEPT];
        for (i, b) in kept.iter_mut().enumerate() {
            *b = i as u8;
        }
        kept[RULES] = 0b110;
        kept[KINDS] = 0b101;
        let a = Asked::of(&kept, (7, 8));
        assert_eq!((a.request.way, a.request.drawn), (0, [1, 1]));
        assert_eq!(a.request.numbers[0], 0x0706_0504);
        assert_eq!((a.request.look, a.request.last), (0x2322_2120, 0x2726_2524));
        assert_eq!(a.request.more, 0x5f5e_5d5c);
        let both = Rules {
            one_way: true,
            motorways: true,
        };
        assert_eq!(a.rules(), both);
        let none = Rules {
            one_way: false,
            motorways: false,
        };
        let b = a.with(none);
        assert_eq!(b.rules(), none);
        assert_eq!(b.request.rules & 0xff, 0b100);
        assert_eq!(b.request.by[2] & 0xff, 0b100);
        assert_eq!(b.with(both), a);
    }

    #[test]
    fn the_rules_are_the_players_while_they_drive() {
        let own = Rules {
            one_way: true,
            motorways: true,
        };
        let mut pin = Pin {
            icon: 1,
            own,
            needs_motorways: false,
            asked: None,
        };
        let mut gps = Gps::OFF;
        assert_eq!(pin.wanted(&gps, true), own);
        gps.no_motorways = true;
        gps.wrong_way = true;
        assert_eq!(pin.wanted(&gps, false), own);
        let got = pin.wanted(&gps, true);
        assert!(!got.one_way && !got.motorways);
        pin.needs_motorways = true;
        assert!(pin.wanted(&gps, true).motorways);
    }
}
