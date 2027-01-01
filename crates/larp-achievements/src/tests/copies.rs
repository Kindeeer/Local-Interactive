//! The copies' files, each test in a folder of its own.

use super::*;

/// Noon of a day in December 2026.
fn noon(day: u64) -> u64 {
    stamp_time("20261201-120000").unwrap() + (day - 1) * DAY
}

fn place(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("copies-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Progress with `n` achievements unlocked, and `n` ticks of places.
fn with(n: usize) -> Carried {
    let progress = (1..=n as u32).map(|id| {
        let got = Got {
            percent: 100,
            when: 7,
        };
        (id, got)
    });
    let places = map::data().places.iter();
    let of = places.filter(|p| p.steps().next().is_none()).take(n);
    let ticks: String = of.map(|p| format!("@place/{}\t1\n", p.key)).collect();
    Carried {
        progress: Some(progress.collect()),
        ticks: Some(format!("# ticks\n{ticks}")),
        mine: Some("# mine\n".to_owned()),
    }
}

fn kinds(dir: &Path, profile: u32) -> Vec<(u64, Kind)> {
    let all = all_in(dir, profile).into_iter();
    all.map(|c| (c.at, c.kind)).collect()
}

#[test]
fn a_copy_is_read_only_when_whole() {
    let what = with(3);
    let text = text_of(&what);
    assert_eq!(what_in(&text), Some(with(3)));
    // Cut anywhere, as by a power cut, or with one letter another.
    for end in (0..text.len()).filter(|&i| text.is_char_boundary(i)) {
        assert_eq!(what_in(&text[..end]), None, "{end}");
    }
    assert_eq!(what_in(&text.replacen("100", "101", 1)), None);
    assert_eq!(what_in(&"\0".repeat(300)), None);
    // Nothing done is a copy too: going back to it takes the ticks away.
    let none = with(0);
    assert_eq!(what_in(&text_of(&none)), Some(with(0)));
    assert!(info_of(&none).empty && !info_of(&what).empty);
    let info = info_of(&what);
    assert_eq!((info.unlocked, info.ticks), (3, 3));
}

#[test]
fn names_tell_whose_and_when() {
    let at = noon(31);
    for kind in Kind::ALL {
        let name = name_of(2, at, kind);
        let c = named(PathBuf::from("x").join(&name)).unwrap();
        assert_eq!((c.profile, c.at, c.kind), (2, at, kind), "{name}");
    }
    assert_eq!(name_of(1, at, Kind::Day), "1-20261231-120000-day.txt");
    for name in [
        "1-20261231-120000-day.txt.new",
        "1-20261231-120000-other.txt",
        "20261231-120000-day.txt",
        "notes.txt",
    ] {
        assert_eq!(named(PathBuf::from(name)), None, "{name}");
    }
}

#[test]
fn the_last_five_days_stay() {
    let dir = place("days");
    // (The day off has none and takes no day's place.)
    for (n, day) in [1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        for hour in 0..3 {
            let what = with(3 * n + hour + 1);
            let at = noon(day) + hour as u64 * 3600;
            assert_eq!(day_of(&dir, 1, &what, at), Some(at));
            // The same again: none is made.
            assert_eq!(day_of(&dir, 1, &what, at + 60), None);
        }
    }
    // Of each the last one.
    let days: Vec<_> = [8, 7, 6, 5, 3].map(|d| (noon(d) + 7200, Kind::Day)).into();
    assert_eq!(kinds(&dir, 1), days);
    // However many others there are, the days stay, and so do another
    // profile's.
    put(&dir, 2, Kind::Day, &with(1), noon(1)).unwrap();
    for i in 0..9 {
        put(&dir, 1, Kind::Before, &with(i), noon(9) + i as u64).unwrap();
        put(&dir, 1, Kind::Hand, &with(i), noon(9) + 100 + i as u64).unwrap();
    }
    let all = kinds(&dir, 1);
    let of = |kind: Kind| all.iter().filter(|c| c.1 == kind).count();
    assert_eq!(
        (of(Kind::Day), of(Kind::Hand), of(Kind::Before)),
        (DAYS, BY_HAND, BEFORE)
    );
    assert_eq!(all[all.len() - DAYS..], days);
    assert_eq!(kinds(&dir, 2).len(), 1);
    // Two in one second are two.
    let now = noon(20);
    let two = [0, 1].map(|_| put(&dir, 1, Kind::Hand, &with(1), now).unwrap());
    assert_eq!(two, [now, now + 1]);
    // The clock set back: the new one is not the one that goes.
    let early = put(&dir, 1, Kind::Day, &with(2), noon(2)).unwrap();
    assert!(kinds(&dir, 1).contains(&(early, Kind::Day)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_copy_cut_short_leaves_the_others() {
    let dir = place("cut");
    let old = put(&dir, 1, Kind::Day, &with(20), noon(1)).unwrap();
    // Stopped before the rename: only the unfinished file is there.
    let name = name_of(1, noon(2), Kind::Day);
    let text = text_of(&with(21));
    std::fs::write(dir.join(format!("{name}.new")), &text[..text.len() / 2]).unwrap();
    assert_eq!(kinds(&dir, 1), [(old, Kind::Day)]);
    sweep(&dir);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    // One that cannot be written: nothing is said to be made, none goes.
    std::fs::create_dir_all(dir.join(format!("{name}.new"))).unwrap();
    assert_eq!(put(&dir, 1, Kind::Day, &with(21), noon(2)), None);
    assert_eq!(kinds(&dir, 1), [(old, Kind::Day)]);
    assert_eq!(read(&all_in(&dir, 1)[0].path), Some(with(20)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn damaged_copies_push_none_out() {
    let dir = place("hurt");
    for day in 1..=5 {
        put(&dir, 1, Kind::Day, &with(day as usize), noon(day)).unwrap();
    }
    let hurt = dir.join(name_of(1, noon(6), Kind::Day));
    std::fs::write(&hurt, [0u8; 300]).unwrap();
    assert_eq!(info(&all_in(&dir, 1)[0]), None);
    // The newest whole one is what the day's is compared with.
    assert_eq!(day_of(&dir, 1, &with(5), noon(7)), None);
    prune(&dir, 1, 0);
    assert_eq!(kinds(&dir, 1).len(), 6);
    // It goes once five whole days are after it.
    for day in 7..=11 {
        put(&dir, 1, Kind::Day, &with(day as usize), noon(day)).unwrap();
    }
    assert!(!hurt.exists());
    assert_eq!(kinds(&dir, 1).len(), DAYS);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn progress_that_is_gone_takes_no_copys_place() {
    let dir = place("gone");
    let day = day_of(&dir, 1, &with(40), noon(1)).unwrap();
    // None at all: no copy by itself.
    assert_eq!(day_of(&dir, 1, &with(0), noon(1) + 60), None);
    // Achievements that could not be read: neither.
    let mut some = with(41);
    some.progress = None;
    assert_eq!(day_of(&dir, 1, &some, noon(1) + 60), None);
    // Most of it gone on the same day: what there was stays beside it.
    let new = day_of(&dir, 1, &with(2), noon(1) + 120).unwrap();
    assert_eq!(kinds(&dir, 1), [(new, Kind::Day), (day, Kind::Before)]);
    assert_eq!(read(&all_in(&dir, 1)[1].path), Some(with(40)));
    // A few less is the player's doing: one a day.
    let less = day_of(&dir, 1, &with(1), noon(1) + 180).unwrap();
    assert_eq!(kinds(&dir, 1), [(less, Kind::Day), (day, Kind::Before)]);
    // The map's choices alone are no progress.
    let mut choice = with(1);
    choice.ticks.as_mut().unwrap().push_str("@map/locked\t1\n");
    assert_ne!(info_of(&choice).all, info_of(&with(1)).all);
    assert_eq!(day_of(&dir, 1, &choice, noon(2)), None);
    let _ = std::fs::remove_dir_all(&dir);
}
