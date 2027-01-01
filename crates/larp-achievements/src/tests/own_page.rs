//! What the user makes themself on the menu's map, done with the buttons and
//! kept in files of its own: run by itself (`-- --ignored`), its pictures
//! go to `OWN_PNG` (a folder; by default the builds' folder of pictures).

use super::saves_page::{Line, Said};
use super::*;

static SHOWN: Mutex<Option<Painter>> = Mutex::new(None);
static KEYS: AtomicBool = AtomicBool::new(false);

struct Files(PathBuf);

impl Host for Files {
    fn title_id(&self) -> u32 {
        0x7952_987A
    }
    fn file(&self, name: &str) -> Option<PathBuf> {
        Some(self.0.join(name))
    }
    fn key(&self, name: &str) -> Option<u8> {
        keys::key(name)
    }
    fn key_name(&self, vk: u8) -> String {
        keys::key_name(vk)
    }
    fn last_input(&self) -> Option<LastInput> {
        Some(if KEYS.load(Ordering::Relaxed) {
            LastInput::KeyboardMouse
        } else {
            LastInput::Pad
        })
    }
    fn set_toast_anchor(&self, _: u8) {}
    fn show_toast(&self, _: Painter) {}
    fn slide_toast(&self, _: u32) {}
    fn hide_toast(&self) {}
    fn show_board(&self, painter: Painter) {
        *SHOWN.lock().unwrap() = Some(painter);
    }
    fn hide_board(&self) {}
    fn teleports(&self) -> bool {
        true
    }
    fn teleport(&self, to: Teleport) {
        *TAKEN.lock().unwrap() = Some((to, false));
    }
    fn leave_map(&self) {
        if let Some(t) = TAKEN.lock().unwrap().as_mut() {
            t.1 = true;
        }
    }
}

/// Where the player was taken, and whether the game's map was left for it.
static TAKEN: Mutex<Option<(Teleport, bool)>> = Mutex::new(None);

fn settle() {
    map::settle_for_tests();
    show_map();
}

fn tap(bits: &[u32]) {
    for &bit in bits {
        board_input(bit);
        settle();
        board_input(0);
    }
}

fn typed(text: &str) {
    text.chars().for_each(|ch| board_char(ch.into()));
}

/// The page as it is now, written to `dir`.
fn save(dir: &Path, name: &str, (w, h): (u32, u32)) {
    for last in [false, true] {
        show_board();
        settle();
        let painter = SHOWN.lock().unwrap().clone().unwrap();
        let image = painter(w, h).unwrap();
        if last {
            let file = dir.join(format!("{name}.png"));
            png(&file, image.width, image.height, &shown(&image));
        }
    }
}

/// The row of the map's list that is one `of` those looked for is chosen.
fn select(of: impl Fn(&map::Row) -> bool) {
    let mut b = board();
    let is = |i: &Item| matches!(i, Item::Map(row) if of(row));
    b.selected = b.items.iter().position(is).unwrap();
    b.settle(true);
}

fn kept(name: &str) -> String {
    store::read(name).map_or_else(|_| String::new(), |b| String::from_utf8(b).unwrap())
}

/// The page is open on the map's tab, all kept in a folder `name` of its
/// own; the folder for the pictures and that one.
fn begin(name: &str) -> (PathBuf, PathBuf) {
    begin_with(name, &[])
}

/// The same with these files there already.
fn begin_with(name: &str, files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    let dir = std::env::var_os("OWN_PNG").map_or_else(
        || std::env::temp_dir().join("local-achievements-pictures"),
        PathBuf::from,
    );
    let data = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        std::fs::write(data.join(name), text).unwrap();
    }
    set_host(Box::leak(Box::new(Files(data.clone()))));
    change_config(|c| c.lang = Lang::Pl, "language", "pl");
    page_key_pressed();
    board_input(0);
    board().narrow(Filter::Map);
    show_board();
    settle();
    (dir, data)
}

fn begin_again() {
    page_key_pressed();
    board_input(0);
    settle();
}

/// The settings are open on `row`.
fn setting(row: Row) {
    let mut b = board();
    b.settings = Some(Settings {
        row: ROWS.iter().position(|&r| r == row).unwrap(),
        ..Settings::default()
    });
    let view = b.layout().view;
    if let Some(s) = b.settings.as_mut() {
        s.follow(view);
    }
}

fn done() -> (Option<Row>, Option<Row>) {
    let s = board().settings.unwrap();
    (s.done, s.failed)
}

/// The page of the profiles and the copies, opened with the buttons where it
/// is not yet, on this line's button.
fn saves(on: Line, button: usize) {
    if board().settings.is_none_or(|s| s.saves.is_none()) {
        setting(Row::Saves);
        tap(&[NAV_CONFIRM]);
    }
    let all = saves_page::items();
    let to = all
        .iter()
        .position(|i| *i == on)
        .expect("the line is there");
    tap(&vec![NAV_UP; all.len()]);
    tap(&vec![NAV_DOWN; to]);
    tap(&[NAV_LEFT; 2]);
    tap(&vec![NAV_RIGHT; button]);
    let (line, its, _) = page().is();
    assert_eq!((line, its), (on, button));
}

fn page() -> saves_page::Page {
    board().settings.unwrap().saves.unwrap()
}

fn said() -> Option<Said> {
    page().is().2
}

const BIG: (u32, u32) = (2560, 1440);

#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn what_is_carried_comes_back_and_ticks_fit_the_save() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, data) = begin("own-page-carry");
    let d = map::data();
    let first = |key: &str| (d.layers.iter().find(|l| l.key == key).unwrap().places).start;
    // One the game tells of, and one it has no word for.
    let (told, silent) = (first("flamingos"), first("lootboxes"));
    assert!(!d.places[told].game.is_empty() && d.places[silent].game.is_empty());
    checklist::place_ticked(told, true);
    checklist::place_ticked(silent, true);
    own::set_note(told, "żółta łódź");
    map::choose(&map::Row::Lock(false));
    let was = (kept("checklist.txt"), own::copy_text());

    setting(Row::Export);
    save(&dir, "eksport", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(done(), (Some(Row::Export), None));
    let files = carry::found();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path.parent(), Some(data.as_path()));
    save(&dir, "eksport-zrobiony", BIG);
    // All else on "another computer", and the file read there.
    checklist::place_ticked(told, false);
    checklist::place_ticked(silent, false);
    own::set_note(told, "");
    map::choose(&map::Row::Lock(true));
    let copies = copies::count(1);
    setting(Row::Import);
    tap(&[NAV_CONFIRM]);
    assert_ne!(kept("checklist.txt"), was.0);
    save(&dir, "import", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(done(), (Some(Row::Import), None));
    assert_eq!((kept("checklist.txt"), own::copy_text()), was);
    // What was there before is in a copy, and comes back from it.
    assert_eq!(copies::count(1), copies + 1);
    assert!(copies::restore_first());
    assert_ne!(kept("checklist.txt"), was.0);
    assert!(own::none());
    assert!(copies::restore_first() && own::copy_text() == was.1);
    // A damaged one is told of, and nothing is another by it.
    std::fs::write(data.join("local-interactive-export-1.txt"), "what").unwrap();
    std::fs::write(data.join("another.txt"), "what").unwrap();
    assert_eq!(carry::found().len(), 2);
    let now = kept("checklist.txt");
    setting(Row::Import);
    let bad = |f: &carry::Found| f.path.ends_with("local-interactive-export-1.txt");
    while !bad(&carry::found()[usize::from(board().settings.unwrap().pick)]) {
        tap(&[NAV_RIGHT]);
    }
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert_eq!(done(), (None, Some(Row::Import)));
    assert_eq!(kept("checklist.txt"), now);
    save(&dir, "import-zly", BIG);

    // The ticks and the save: nothing is said of them till it was read.
    checklist::place_ticked(told, true);
    checklist::place_ticked(silent, true);
    assert_eq!(checklist::fits_not(false), None);
    setting(Row::Fit);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert!(checklist::place_had(told).done());
    let other = d.places[told + 1].game.iter().copied().collect();
    let counts = |found| checklist::Counts {
        found,
        ..checklist::Counts::default()
    };
    checklist::counts_read(Some(counts(other)));
    assert_eq!(checklist::fits_not(false), Some(1));
    assert_eq!(checklist::fits_not(true), Some(2));
    setting(Row::Fit);
    save(&dir, "dopasuj", BIG);
    tap(&[NAV_CONFIRM]);
    assert!(checklist::place_had(told).done());
    save(&dir, "dopasuj-pewne", BIG);
    let before = kept("checklist.txt");
    tap(&[NAV_CONFIRM]);
    assert_eq!(done(), (Some(Row::Fit), None));
    save(&dir, "dopasuj-zrobione", BIG);
    assert_eq!(copies::offered()[0].kind, copies::Kind::Before);
    assert!(!checklist::place_had(told).done() && checklist::place_had(silent).done());
    assert!(
        checklist::place_had(told + 1).done(),
        "the game's own stays"
    );
    // Taken back on the page of the copies, then done again.
    let fitted = kept("checklist.txt");
    saves(Line::Copy(copies::offered()[0].at), 0);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert_eq!(said(), Some(Said::Restored(true)));
    assert_eq!(kept("checklist.txt"), before);
    assert!(checklist::place_had(told).done());
    setting(Row::Fit);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert_eq!(kept("checklist.txt"), fitted);
    // Those it cannot tell of go by the other button only.
    setting(Row::FitAll);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert!(!checklist::place_had(silent).done());
    assert_eq!(checklist::fits_not(true), Some(0));
    save(&dir, "dopasuj-wszystko", BIG);
    assert!(copies::restore_first() && checklist::place_had(silent).done());
    board().close();
}

/// The rows of the copies in every look: one chosen, asked about, and done.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn the_copies_in_every_look() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-copies-looks");
    let places = &(map::data().layers.iter().find(|l| l.key == "lootboxes"))
        .unwrap()
        .places;
    for p in places.clone().take(3) {
        checklist::place_ticked(p, true);
        assert!(copies::keep(copies::Kind::Hand).is_some());
    }
    assert!(profile::add("Druga osoba") && profile::switch(0));
    for theme in IconTheme::ALL {
        let of = theme.name();
        change_config(|c| c.icon_theme = theme, "icon_theme", of);
        setting(Row::Saves);
        save(&dir, &format!("motyw-{of}-wiersz"), BIG);
        saves(Line::Copy(copies::offered()[1].at), 0);
        tap(&[NAV_CONFIRM]);
        save(&dir, &format!("motyw-{of}-pewne"), BIG);
        tap(&[NAV_CONFIRM]);
        assert_eq!(said(), Some(Said::Restored(true)));
        save(&dir, &format!("motyw-{of}-zrobione"), BIG);
    }
    change_config(|c| c.icon_theme = IconTheme::Usual, "icon_theme", "usual");
    board().close();
}

/// Copies of the last days are chosen from with the buttons, the one asked
/// about is the one had back, and what there was comes back too; those of
/// earlier versions are brought over; nothing done is a state like any other.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn a_copy_of_a_day_is_had_back() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, data) = begin("own-page-days");
    let folder = data.join("backups");
    let start = (map::data().layers.iter().find(|l| l.key == "lootboxes"))
        .unwrap()
        .places
        .start;
    let had = |n: usize| (0..n).all(|i| checklist::place_had(start + i).done());
    // None yet.
    saves(Line::Now, 0);
    save(&dir, "kopie-brak", BIG);
    let none = [Line::Profile(1), Line::Now, Line::New];
    assert_eq!((saves_page::items(), copies::count(1)), (none.to_vec(), 0));

    // As 6.0 kept them, one a day but for the last day's two.
    let place = |i: usize| map::data().places[start + i].key;
    for (n, stamp) in [
        (1, "20261224-201500"),
        (2, "20261226-221000"),
        (3, "20261227-190000"),
        (4, "20261228-233000"),
        (5, "20261229-180500"),
        (6, "20261230-101500"),
        (7, "20261230-214000"),
    ] {
        let ticks: String = (0..n)
            .map(|i| format!("@place/{}\t1\n", place(i)))
            .collect();
        store::write(&format!("achievements.backup-{stamp}.txt"), "1\t100\t5\n").unwrap();
        store::write(&format!("checklist.backup-{stamp}.txt"), &ticks).unwrap();
        store::write(&format!("mine.backup-{stamp}.txt"), "# mine\n").unwrap();
    }
    copies::begin();
    assert!(store::names("achievements.backup-").is_empty());
    assert!(store::names("checklist.backup-").is_empty());
    let all = copies::offered();
    let ticks: Vec<usize> = all.iter().map(|o| o.ticks).collect();
    assert_eq!(ticks, [7, 6, 5, 4, 3, 2], "five days, and the day's other");
    // Nothing was done here: no copy of that is made by itself.
    copies::day();
    assert_eq!(copies::offered(), all);

    // One of the days is chosen; one press only asks.
    setting(Row::Saves);
    save(&dir, "wiersz", BIG);
    saves(Line::Profile(1), 0);
    save(&dir, "kopie", BIG);
    saves(Line::Copy(all[3].at), 0);
    save(&dir, "kopie-dzien", BIG);
    tap(&[NAV_CONFIRM]);
    save(&dir, "kopie-pewne", BIG);
    assert!(!had(1));
    // (A newer one made meanwhile does not take its place.)
    assert!(copies::keep(copies::Kind::Hand).is_some());
    tap(&[NAV_CONFIRM]);
    assert_eq!(said(), Some(Said::Restored(true)));
    assert!(had(4) && !had(5));
    assert_eq!(unlocked_so_far(), 1);
    save(&dir, "kopie-przywrocona", BIG);
    // What there was is the first: nothing done, and so it is again.
    assert_eq!(copies::offered()[0].kind, copies::Kind::Before);
    assert_eq!(copies::offered()[0].ticks, 0);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert!(!had(1) && unlocked_so_far() == 0);
    assert!(copies::restore_first() && had(4) && !had(5));

    // One damaged since is not offered, and one damaged after it was asked
    // about changes nothing.
    let at = all[4].at;
    let file = |at: u64| {
        let named = |p: &PathBuf| p.to_string_lossy().contains(&stamp_at(at as i64));
        let mut files = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.path());
        files.find(named).unwrap()
    };
    saves(Line::Copy(at), 0);
    tap(&[NAV_CONFIRM]);
    assert!(page().asks());
    let whole = std::fs::read(file(at)).unwrap();
    std::fs::write(file(at), &whole[..whole.len() / 2]).unwrap();
    let now = kept("checklist.txt");
    tap(&[NAV_CONFIRM]);
    assert_eq!(said(), Some(Said::Failed));
    assert_eq!(kept("checklist.txt"), now);
    save(&dir, "kopie-uszkodzona", BIG);
    assert!(copies::offered().iter().all(|o| o.at != at));

    // What is told fits in every language.
    let was = board().settings;
    assert!(profile::add("") && profile::switch(0));
    let first = Line::Copy(copies::offered()[0].at);
    let cut = || std::mem::take(&mut *GEAR_CUT.lock().unwrap());
    let show = || {
        show_board();
        settle();
        SHOWN.lock().unwrap().clone().unwrap()(1920, 1080).unwrap();
    };
    cut();
    for lang in Lang::ALL {
        change_config(|c| c.lang = lang, "language", lang.code());
        for done in [None, Some(Row::Import), Some(Row::Fit), Some(Row::FitAll)] {
            setting(done.unwrap_or(Row::Saves));
            if let Some(s) = board().settings.as_mut() {
                s.done = done;
            }
            show();
        }
        for said in [
            Said::Used,
            Said::Gone,
            Said::Last,
            Said::Kept,
            Said::Restored(true),
            Said::Full,
            Said::Failed,
        ] {
            if let Some(s) = board().settings.as_mut() {
                s.saves = Some(saves_page::Page::at_item(Line::New, 0).say(said));
            }
            show();
        }
        for (on, button) in [(Line::Profile(1), 1), (Line::Profile(2), 2), (first, 0)] {
            saves(on, button);
            tap(&[NAV_CONFIRM]);
            assert!(page().asks(), "{on:?}");
            show();
            if matches!(lang, Lang::De | Lang::Ru | Lang::Ja) {
                save(&dir, &format!("jezyk-{}-{button}", lang.code()), BIG);
            }
        }
        let cut = cut();
        assert!(cut.is_empty(), "{lang:?}: {cut:?}");
    }
    change_config(|c| c.lang = Lang::Pl, "language", "pl");
    board().settings = was;
    board().close();
}

#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn each_profile_has_its_own() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-profiles");
    let d = map::data();
    let at = |key: &str, n: usize| {
        let layer = d.layers.iter().find(|l| l.key == key).unwrap();
        layer.places.start + n
    };
    let (one, two) = (at("lootboxes", 0), at("lootboxes", 1));
    let bank = at("banks", 0);
    let had = |place: usize| checklist::place_had(place).done();
    let names = || profile::names(Lang::Pl);
    checklist::place_ticked(one, true);
    own::set_note(one, "żółta łódź");
    map::cooldown::set(bank, true);
    let robbed = || map::cooldown::status(bank).is_some();
    assert!(robbed());
    let choice = checklist::copy_text().unwrap();
    assert_eq!(names(), (vec!["Główny".to_owned()], 0));
    // The first one is there, and alone it cannot go; it is told why.
    saves(Line::Profile(1), 1);
    tap(&[NAV_CONFIRM]);
    assert_eq!((said(), page().asks()), (Some(Said::Last), false));
    save(&dir, "profil-jeden", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(names().0.len(), 1);

    // A new one, named with the keyboard: nothing of the first is in it, and
    // the first is in the list as it was.
    saves(Line::New, 0);
    save(&dir, "profil-nowy", BIG);
    tap(&[NAV_CONFIRM]);
    assert!(board().entry.is_some());
    save(&dir, "profil-nazwa-pad", BIG);
    KEYS.store(true, Ordering::Relaxed);
    typed("2");
    save(&dir, "profil-nazwa", BIG);
    tap(&[NAV_CONFIRM]);
    assert!(board().entry.is_none() && said() == Some(Said::Used));
    assert_eq!(names(), (vec!["Główny".to_owned(), "2".into()], 1));
    let profiles = |of: Vec<Line>| -> Vec<Line> {
        of.into_iter()
            .filter(|i| matches!(i, Line::Profile(_)))
            .collect()
    };
    let both = vec![Line::Profile(1), Line::Profile(2)];
    assert_eq!(profiles(saves_page::items()), both);
    assert!(!had(one) && own::note(one).is_none() && !robbed());
    save(&dir, "profil-drugi", BIG);
    checklist::place_ticked(two, true);
    own::set_note(two, "tutaj");
    // Moving over them does nothing; the button does.
    saves(Line::Profile(1), 0);
    assert!(had(two) && !had(one));
    save(&dir, "profil-inny", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!((names().1, said()), (0, Some(Said::Used)));
    assert!(had(one) && !had(two) && robbed());
    assert_eq!(own::note(one).as_deref(), Some("żółta łódź"));
    assert!(own::note(two).is_none());
    assert_eq!(checklist::copy_text().unwrap(), choice);
    // Another name, for one not in use too; none is its first name again.
    saves(Line::Profile(1), 0);
    tap(&[NAV_CONFIRM]);
    typed("Moja gra");
    tap(&[NAV_CONFIRM]);
    saves(Line::Profile(2), 1);
    tap(&[NAV_CONFIRM]);
    typed(" osoba");
    tap(&[NAV_CONFIRM]);
    assert_eq!(names(), (vec!["Moja gra".to_owned(), "2 osoba".into()], 0));
    profile::rename(1, "");
    assert_eq!(names().0[0], "Główny");
    // Each has copies of its own, and only those are had back in it.
    saves(Line::Now, 0);
    tap(&[NAV_CONFIRM]);
    assert_eq!(said(), Some(Said::Kept));
    // (It is in the list at once, though it is just what there is.)
    let made = copies::listed()[0];
    assert!(made.same && made.kind == copies::Kind::Hand);
    assert!(saves_page::items().contains(&Line::Copy(made.at)));
    save(&dir, "profil-kopia", BIG);
    let firsts = copies::count(1);
    assert!(firsts > 0);
    assert!(profile::switch(1) && had(two) && !had(one));
    // (The one left as it was made has its day's copy.)
    assert!(copies::count(2) > 0);
    checklist::place_ticked(two, false);
    assert!(copies::restore_first());
    assert!(had(two) && !had(one));
    assert!(profile::switch(0) && had(one) && !had(two));
    assert!(copies::count(1) >= firsts);
    assert!(profile::switch(1));
    // Five at the most, and one without a name has its number.
    for _ in 0..3 {
        assert!(profile::add(""));
    }
    assert!(!profile::add("za dużo"));
    assert_eq!((names().0.len(), names().0[4].as_str()), (5, "Profil 5"));
    saves(Line::New, 0);
    tap(&[NAV_CONFIRM]);
    assert!(board().entry.is_none() && said() == Some(Said::Full));
    save(&dir, "profil-piec", BIG);
    assert!(profile::switch(1));
    for id in 3..=5 {
        assert!(profile::drop_of(id) && profile::id() == 2);
    }
    // The second goes, and comes back from the file written first.
    assert!(had(two));
    let files = carry::found().len();
    saves(Line::Profile(2), 1);
    tap(&[NAV_CONFIRM]);
    save(&dir, "profil-usun", BIG);
    assert!(had(two) && page().asks());
    tap(&[NAV_CONFIRM]);
    assert_eq!(said(), Some(Said::Gone));
    assert_eq!(names(), (vec!["Główny".to_owned()], 0));
    assert!(had(one) && !had(two));
    save(&dir, "profil-usuniety", BIG);
    assert_eq!(carry::found().len(), files + 1);
    assert!(kept("profile-2.txt").is_empty());
    assert!(profile::add("Znowu") && !had(two));
    assert!(carry::read(&carry::found()[0].path) && had(two));

    // The first one goes too, and while another is in use: that one stays as
    // it is, and what the first had comes back from its file.
    let second = checklist::copy_text().unwrap();
    saves(Line::Profile(1), 2);
    save(&dir, "profil-glowny", BIG);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert_eq!((said(), profile::id()), (Some(Said::Gone), 2));
    assert_eq!(names(), (vec!["Znowu".to_owned()], 0));
    assert_eq!(checklist::copy_text().unwrap(), second);
    assert!(had(two) && !had(one));
    save(&dir, "profil-glowny-usuniety", BIG);
    saves(Line::Profile(2), 1);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert_eq!((said(), names().0.len()), (Some(Said::Last), 1));
    let of_first = |f: &carry::Found| {
        let text = std::fs::read_to_string(&f.path).unwrap_or_default();
        text.contains("żółta łódź")
    };
    let files = carry::found();
    let file = files
        .iter()
        .find(|f| of_first(f))
        .expect("the first's file");
    assert!(profile::add("") && !had(one));
    assert!(carry::read(&file.path) && had(one) && !had(two));
    assert_eq!(own::note(one).as_deref(), Some("żółta łódź"));

    // The mouse: a button does what it says, a line only is chosen.
    saves(Line::Profile(2), 0);
    save(&dir, "profil-mysz", BIG);
    let was = profile::id();
    let b = &mut board();
    let (line, button) = saves_page::spots(Line::Profile(2));
    let p = b.settings.unwrap().saves.unwrap();
    saves_page::pointer(b, p, line.0, line.1, true);
    assert_eq!(profile::id(), was);
    let p = b.settings.unwrap().saves.unwrap();
    assert!(saves_page::pointer(b, p, button.0, button.1, true));
    assert_eq!(profile::id(), 2);
    b.close();
}

#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn sets_and_notes_are_made_with_the_buttons() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-sets");
    let d = map::data();
    let big = BIG;
    let key = |l: usize| d.layers[l].key;

    // A ready set, on both maps with the one filter.
    select(|r| matches!(r, map::Row::Sets { .. }));
    tap(&[NAV_CONFIRM]);
    save(&dir, "zestawy", big);
    select(|r| {
        matches!(
            r,
            map::Row::OfSet {
                which: map::sets::Which::Ready(2),
                ..
            }
        )
    });
    tap(&[NAV_CONFIRM]);
    assert!(map::layers_on(false).iter().any(|&l| key(l) == "banks"));
    assert!(map::layers_on(true).iter().any(|&l| key(l) == "atms"));
    assert!(map::sets::on(map::sets::Which::Ready(2), false));
    assert!(map::sets::on(map::sets::Which::Ready(2), true));
    save(&dir, "zestawy-napady", big);
    // Changed, and kept under a name typed with the pad.
    let safes = d.layers.iter().position(|l| l.key == "safes").unwrap();
    map::over_layer(safes);
    board().refresh();
    assert!(!map::sets::on(map::sets::Which::Ready(2), false));
    select(|r| *r == map::Row::KeepSet);
    tap(&[NAV_CONFIRM]);
    assert!(board().entry.is_some() && board().keyboard.is_some());
    assert_eq!(binds::now().0, Some(binds::Place::Typing));
    // Without a name it is not kept.
    entry::done(&mut board());
    assert!(board().entry.is_some());
    // (The key under the pad's choice.)
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    let first = board().entry.as_ref().unwrap().text.clone();
    assert_eq!(first.chars().count(), 2, "{first}");
    save(&dir, "zestaw-nazwa-pad", big);
    // And with a keyboard: the pad's goes away.
    KEYS.store(true, Ordering::Relaxed);
    typed("\u{1}Moje [[napady]]");
    assert!(board().keyboard.is_none());
    save(&dir, "zestaw-nazwa", big);
    tap(&[NAV_CONFIRM]);
    assert!(board().entry.is_none());
    assert!(kept("filters.txt").contains("Moje [[napady]]"));
    assert_eq!(map::sets::all().len(), 5);
    assert!(map::sets::on(map::sets::Which::Own(0), false));
    save(&dir, "zestaw-wlasny", big);
    // Another one on, and it back.
    map::sets::put_on(map::sets::Which::Ready(1), false);
    assert!(map::over_for().1);
    map::sets::put_on(map::sets::Which::Own(0), true);
    assert!(!map::over_for().1 && !map::layers_on(false).contains(&safes));
    // Not while what shows is locked.
    map::over_lock();
    map::sets::put_on(map::sets::Which::Ready(1), false);
    map::sets::put_on(map::sets::Which::Ready(1), true);
    assert!(map::sets::on(map::sets::Which::Own(0), false));
    map::over_lock();
    // Taken out of what is typed, nothing is kept.
    board().refresh();
    select(|r| *r == map::Row::KeepSet);
    tap(&[NAV_CONFIRM]);
    typed("nic");
    tap(&[NAV_BACK]);
    assert!(board().entry.is_none() && board().open);
    assert_eq!(map::sets::all().len(), 5);
    // No more than eight.
    for i in 0..7 {
        assert!(map::sets::keep_as(&format!("z{i}")));
    }
    assert!(!map::sets::keep_as("za duzo"));
    assert!(map::sets::keep_as("Z6"), "the same name is the same set");
    board().refresh();
    select(|r| *r == map::Row::KeepSet);
    tap(&[NAV_CONFIRM]);
    typed("dziewiąty");
    tap(&[NAV_CONFIRM]);
    save(&dir, "zestaw-pelno", big);
    tap(&[NAV_BACK]);
    for i in 0..6 {
        own::drop_set(&format!("z{i}"));
    }
    own::drop_set("Z6");
    board().refresh();
    select(|r| matches!(r, map::Row::DropSet(_)));
    tap(&[NAV_CONFIRM]);
    assert_eq!(map::sets::all().len(), 4);
    assert!(!kept("filters.txt").contains("Moje"));

    // A note about a place, from the list over its card.
    let place = d.layers.iter().find(|l| l.key == "flamingos").unwrap();
    let place = place.places.start + 4;
    map::choose(&map::Row::Spot(place));
    board().refresh();
    show_board();
    settle();
    map::focus(true, false);
    KEYS.store(false, Ordering::Relaxed);
    tap(&[NAV_MORE]);
    assert_eq!(board().more, Some(0));
    save(&dir, "wiecej", big);
    tap(&[NAV_BACK]);
    assert!(board().more.is_none() && map_focused());
    tap(&[NAV_MORE, NAV_CONFIRM]);
    assert!(board().entry.is_some() && !map_focused());
    KEYS.store(true, Ordering::Relaxed);
    typed("Za płotem, wejście od strony kanału. Wrócić łodzią, bo z drogi go nie widać.");
    save(&dir, "notatka", big);
    tap(&[NAV_CONFIRM]);
    assert!(board().entry.is_none() && map_focused());
    assert!(kept("notes.txt").contains("wejście od strony"));
    save(&dir, "notatka-karta", big);
    save(&dir, "notatka-karta-720", (1280, 720));
    assert!(map::scene().lists.noted.contains(&place));
    // The search looks in it.
    map::focus(false, false);
    let found = map::rows("STRONY kanalu", Lang::Pl);
    let is = |i: &Item| matches!(i, Item::Map(map::Row::Spot(p)) if *p == place);
    assert!(found.iter().any(is), "{}", found.len());
    // It is no longer than it can be, and changed it is there to change.
    map::focus(true, false);
    tap(&[NAV_MORE, NAV_CONFIRM]);
    let text = board().entry.as_ref().unwrap().text.clone();
    assert!(text.starts_with("Za płotem"));
    typed(&" bardzo długa".repeat(20));
    let len = |b: &Board| b.entry.as_ref().unwrap().text.chars().count();
    assert_eq!(len(&board()), own::NOTE);
    save(&dir, "notatka-dluga", big);
    tap(&[NAV_CONFIRM]);
    save(&dir, "notatka-dluga-karta", big);
    // Emptied, there is none.
    tap(&[NAV_MORE, NAV_CONFIRM]);
    typed("\u{1}\u{8}");
    tap(&[NAV_CONFIRM]);
    assert!(own::note(place).is_none() && !kept("notes.txt").contains("płotem"));
    board().close();
}

/// The user's own route: made of any places from the list over their cards,
/// put in another order, gone through, and kept.
/// Of a region chosen only what is in it shows, on both maps, and it is
/// counted by itself; all of Leonida is a press away.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn a_region_shows_by_itself() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-regions");
    let d = map::data();
    let all = map::over_for();
    let shown = |of: &map::Over| map::over(&of.0, of.1, &of.3).pins;
    let n = shown(&all).len();
    for (layer, l) in d.layers.iter().enumerate().filter(|l| l.1.ticks) {
        for p in l.places.clone().filter(|p| (p + layer) % 29 == 0) {
            checklist::place_ticked(p, true);
        }
    }
    board().refresh();
    select(|r| matches!(r, map::Row::Regions { .. }));
    tap(&[NAV_CONFIRM]);
    save(&dir, "okolice", BIG);
    let one = (0..map::region::count())
        .find(|&r| map::region::name(r) == "Vice Beach")
        .unwrap();
    select(|r| matches!(r, map::Row::Region { region, .. } if *region == one));
    tap(&[NAV_CONFIRM]);
    save(&dir, "okolica-jedna", BIG);
    let on = map::over_for();
    assert_eq!(on.3, [one].into());
    assert_eq!(map::regions_on(false), on.3);
    let there = shown(&on);
    assert!(!there.is_empty() && there.len() < n / 4);
    assert!(there.iter().all(|p| map::region::shows(&on.3, p.0)));
    let trip = map::to_go(trip::Of::Game);
    assert!(!trip.is_empty() && trip.iter().all(|&p| map::region::shows(&on.3, p)));
    assert!(kept("checklist.txt").contains("@map/region/Vice Beach"));
    // Another one with it, over the game's map; none while it is locked.
    let two = if one == 0 { 1 } else { one - 1 };
    map::over_region(Some(two));
    assert_eq!(map::regions_on(false), [one, two].into());
    map::over_lock();
    map::over_region(None);
    assert_eq!(map::over_for().3.len(), 2);
    map::over_lock();
    // As it was kept, it is there again.
    map::choices_restored();
    assert_eq!(map::over_for().3, [one, two].into());
    // What a search finds elsewhere shows by itself.
    let far = (d.places.iter().enumerate())
        .position(|(p, _)| !map::region::shows(&map::over_for().3, p))
        .unwrap();
    map::choose(&map::Row::Spot(far));
    board().refresh();
    settle();
    assert!(map::scene().lists.pins.iter().any(|p| p.0 == far));
    map::focus(false, false);
    select(|r| matches!(r, map::Row::Everywhere(false)));
    tap(&[NAV_CONFIRM]);
    assert_eq!(shown(&map::over_for()).len(), n);
    assert!(!kept("checklist.txt").contains("/region/"));
    board().close();
}

#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn an_own_route_is_made_and_gone_through() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-route");
    let d = map::data();
    let first = |key: &str| d.layers.iter().find(|l| l.key == key).unwrap().places.start;
    let (shop, bird, late, clothes) = (
        first("guns"),
        first("flamingos") + 4,
        first("flamingos") + 40,
        first("clothes"),
    );
    let there = |p: usize, off: f32| Here {
        x: d.places[p].x + off,
        y: d.places[p].y,
        z: d.places[p].z.unwrap_or(0) as f32,
        ahead: (0.0, 1.0),
    };
    checklist::set_for_tests(None, &[], checklist::Reading::Never);
    checklist::place_ticked(bird, false);
    checklist::place_ticked(late, false);
    map::me_for_tests(Some(there(shop, 300.0)));

    select(|r| matches!(r, map::Row::Plan { .. }));
    tap(&[NAV_CONFIRM]);
    save(&dir, "trasa-pusta", BIG);
    assert!(board().items.contains(&Item::Map(map::Row::PlanHint)));
    // Put in from their cards.
    for p in [shop, bird, late, clothes] {
        map::choose(&map::Row::Spot(p));
        board().refresh();
        show_board();
        settle();
        map::focus(true, false);
        tap(&[NAV_MORE, NAV_DOWN]);
        assert_eq!(board().more, Some(1));
        if p == bird {
            save(&dir, "trasa-wiecej", BIG);
        }
        tap(&[NAV_CONFIRM]);
    }
    let order = || own::route().into_iter().map(|s| s.0).collect::<Vec<_>>();
    assert_eq!(order(), [shop, bird, late, clothes]);
    map::focus(false, false);
    board().refresh();
    // The last one up by one, and out what was before it.
    select(|r| matches!(r, map::Row::Stop { place, .. } if *place == clothes));
    tap(&[NAV_CONFIRM]);
    select(|r| {
        let up = map::plan::Do::Up;
        matches!(r, map::Row::StopDo { place, what } if (*place, *what) == (clothes, up))
    });
    save(&dir, "trasa-przystanek", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(order(), [shop, bird, clothes, late]);
    tap(&[NAV_CONFIRM]);
    assert_eq!(order(), [shop, clothes, bird, late]);
    // It begins at the first, though another is nearer.
    map::me_for_tests(Some(there(late, 5.0)));
    board().refresh();
    let mine = Item::Trip(trip::Row::Go(trip::Kind::Own));
    {
        let mut b = board();
        b.selected = b.items.iter().position(|i| *i == mine).unwrap();
    }
    tap(&[NAV_CONFIRM]);
    assert_eq!(guide::to(), Some(shop));
    save(&dir, "trasa-jedzie", BIG);
    // Driven past the shop it stays; stopped there, it goes on at once.
    let begun = std::time::Instant::now();
    let pass = |p: usize, off: f32, secs: f32| {
        trip::passed(there(p, off), p, begun + Duration::from_secs_f32(secs));
    };
    for (off, secs) in [(30.0, 0.0), (5.0, 1.0), (20.0, 1.9), (5.0, 2.8)] {
        pass(shop, off, secs);
    }
    assert_eq!(guide::to(), Some(shop));
    pass(shop, 4.0, 4.3);
    pass(shop, 4.0, 6.0);
    assert_eq!(guide::to(), Some(clothes));
    assert!(own::route()[0].1 && kept("route.txt").contains("\t1"));
    // The next left out; at what is to be had it waits till it is.
    trip::skip();
    assert_eq!(guide::to(), Some(bird));
    for secs in [10.0, 11.5, 13.5] {
        pass(bird, 5.0, secs);
    }
    assert_eq!(guide::to(), Some(bird));
    board().refresh();
    save(&dir, "trasa-w-polowie", BIG);
    checklist::place_ticked(bird, true);
    guide::ticked();
    guide_now(Some(there(bird, 1.0)));
    assert_eq!(guide::to(), Some(late));
    // Put before it, another is gone to first; taken out, not at all.
    own::route_drop(shop);
    assert!(own::route_add(shop));
    for _ in 0..3 {
        own::route_move(shop, true);
    }
    trip::replan();
    assert_eq!(guide::to(), Some(shop));
    own::route_drop(shop);
    trip::replan();
    assert_eq!(guide::to(), Some(late));
    // Stopped and begun again it goes on where it was; at its end it is
    // over, and begins anew.
    guide::stop("the test");
    assert!(trip::go(trip::Kind::Own, trip::Of::Route) && guide::to() == Some(late));
    trip::skip();
    assert!(!guiding() && own::route().iter().all(|s| s.1));
    assert!(trip::go(trip::Kind::Own, trip::Of::Route) && guide::to() == Some(clothes));
    guide::stop("the test");
    // No more than twenty, and emptied at the second press.
    for p in d.layers[d.places[bird].layer]
        .places
        .clone()
        .skip(50)
        .take(30)
    {
        own::route_add(p);
    }
    assert_eq!(own::route().len(), own::STOPS);
    map::choose(&map::Row::Spot(late));
    board().refresh();
    select(|r| matches!(r, map::Row::PlanClear { .. }));
    save(&dir, "trasa-pelna", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(own::route().len(), own::STOPS);
    save(&dir, "trasa-pewne", BIG);
    tap(&[NAV_CONFIRM]);
    assert!(own::route().is_empty());
    checklist::place_ticked(bird, false);
    board().close();
}

/// An encounter is begun, then done, then neither; one that may be at many
/// places is one, and only what is done is hidden.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn an_encounter_is_begun_then_done() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-encounter");
    checklist::set_for_tests(None, &[], checklist::Reading::Never);
    let d = map::data();
    let layer = d.layers.iter().position(|l| l.key == "encounters").unwrap();
    let all = d.layers[layer].places.clone();
    // Those known by what happens there are one wherever they are.
    let known = || all.clone().filter(|&p| !d.places[p].sub.is_empty());
    let alone = all.clone().find(|&p| d.places[p].sub.is_empty()).unwrap();
    assert_eq!((all.len(), known().count()), (1268, 542));
    assert_eq!(map::things(layer), 59 + 726);
    let place = known().next().unwrap();
    let sub = d.places[place].sub;
    let same: Vec<usize> = known().filter(|&p| d.places[p].sub == sub).collect();
    assert!(same.len() > 1);

    map::choose(&map::Row::Spot(place));
    board().refresh();
    show_board();
    settle();
    map::focus(true, false);
    let had = |p: usize| checklist::place_had(p);
    assert_eq!(map::tick_word(), Some("@enc_start"));
    save(&dir, "spotkanie-nowe", BIG);
    for (word, now) in [
        ("@enc_end", checklist::Had::Tried),
        ("@untick", checklist::Had::Own),
        ("@enc_start", checklist::Had::No),
        ("@enc_end", checklist::Had::Tried),
    ] {
        tap(&[NAV_CONFIRM]);
        assert_eq!(map::tick_word(), Some(word));
        assert!(same.iter().all(|&p| had(p) == now) && had(alone) == checklist::Had::No);
        let name = word.trim_start_matches('@');
        save(&dir, &format!("spotkanie-{name}"), BIG);
    }
    assert!(kept("checklist.txt").contains("@started/"));
    // Begun it is not hidden, done it is.
    let shown = |hide: bool| map::over(&[layer], hide, &Default::default()).pins.len();
    assert_eq!(shown(true), 1268);
    // (The map's own choices, kept anew, leave it.)
    map::choose(&map::Row::HideDone(true));
    map::choose(&map::Row::HideDone(false));
    assert_eq!(had(place), checklist::Had::Tried);
    assert!(map::press(same[1]));
    assert_eq!(had(place), checklist::Had::Own);
    assert!(!kept("checklist.txt").contains("@started/"));
    assert_eq!(shown(true), 1268 - same.len());
    // One nothing is known of is its own.
    assert!(map::press(alone));
    let begun = all.clone().filter(|&p| had(p) == checklist::Had::Tried);
    assert_eq!(begun.collect::<Vec<_>>(), [alone]);
    map::press(alone);
    map::press(alone);
    map::press(place);
    assert!(all.clone().all(|p| had(p) == checklist::Had::No));
    map::choose(&map::Row::HideDone(true));
    board().close();
}

/// The list of what else can be done with a place, on the game's own map as
/// on the mod's.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn the_list_is_on_the_games_map_too() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-more");
    checklist::set_for_tests(None, &[], checklist::Reading::Never);
    let d = map::data();
    let all = d.layers.iter().find(|l| l.key == "scoops").unwrap();
    let place = (all.places.clone())
        .find(|&p| map::circles::vague(p).is_none() && !map::photos_of(p).is_empty())
        .unwrap_or(all.places.start);
    let on_route = || own::route().iter().any(|s| s.0 == place);
    let more = config().binds.pad[binds::GAME_MORE];
    let press = |buttons: u32| {
        over_tick(buttons, &|_| false, 0, false);
        over_tick(0, &|_| false, 0, false);
    };
    let nav = |bit: u32| {
        over_input(0);
        over_input(bit);
        over_input(0);
    };
    // On the mod's map: what is in the list, on a sign of its own.
    map::set_for_tests(&[], &["scoops", "atms", "weapons"], &[]);
    map::choose_for_tests(place);
    board().refresh();
    map::focus(true, false);
    save(&dir, "lista-moda-bez", BIG);
    change_config(|c| c.teleport = true, "teleport", "on");
    for keys in [false, true] {
        KEYS.store(keys, Ordering::Relaxed);
        board_input(0);
        save(&dir, &format!("lista-moda-{keys}"), BIG);
    }
    KEYS.store(false, Ordering::Relaxed);
    tap(&[NAV_MORE, NAV_DOWN, NAV_DOWN]);
    save(&dir, "lista-moda-otwarta", BIG);
    tap(&[NAV_CONFIRM]);
    let taken = || TAKEN.lock().unwrap().take();
    let to = taken().unwrap();
    assert!(!to.1 && to.0.x == d.places[place].x);
    assert!(!board().open);

    // On the game's.
    over_map_shown(true);
    map_page::point_for_tests(Some(place));
    press(0);
    press(more);
    assert_eq!(map_page::list_for_tests(None), Some((place, 0)));
    assert!(over_open() && !over_place());
    nav(NAV_DOWN);
    // (Put on the route here, it is gone to at once.)
    let p = &d.places[place];
    map::me_for_tests(Some(Here {
        x: p.x + 500.0,
        y: p.y,
        z: 0.0,
        ahead: (0.0, 1.0),
    }));
    nav(NAV_CONFIRM);
    assert!(on_route());
    assert_eq!(trip::kind(), Some(trip::Kind::Own));
    assert_eq!(guide::to(), Some(place));
    let png = |name: &str| Some(dir.join(format!("{name}.png")));
    map_page::list_for_tests(png("lista-gry").as_deref());
    nav(NAV_CONFIRM);
    assert!(!on_route());
    // (Taken out again, with nothing left on it that is over.)
    assert!(trip::kind().is_none() && guide::to().is_none());
    map::me_for_tests(None);
    // Round its end, and its own button shuts it.
    nav(NAV_UP);
    nav(NAV_UP);
    let last = more::acts_there(place).len() - 1;
    assert_eq!(map_page::list_for_tests(None), Some((place, last)));
    press(more);
    assert!(map_page::list_for_tests(None).is_none() && !over_open());
    // A note: the page opens for it alone, with its tab as it was after.
    let tab = board().filter;
    press(more);
    nav(NAV_CONFIRM);
    assert!(!over_open());
    assert_eq!(
        board().entry.as_ref().unwrap().about,
        entry::About::Note(place)
    );
    typed("Obok bramy");
    save(&dir, "lista-notatka", BIG);
    KEYS.store(true, Ordering::Relaxed);
    tap(&[0, NAV_CONFIRM]);
    KEYS.store(false, Ordering::Relaxed);
    assert_eq!(own::note(place).as_deref(), Some("Obok bramy"));
    assert!(!board().open && board().entry.is_none() && board().filter == tab);
    // The player is taken there: the map is left for it.
    press(more);
    nav(NAV_DOWN);
    nav(NAV_DOWN);
    map_page::list_for_tests(png("lista-gry-notatka").as_deref());
    nav(NAV_CONFIRM);
    let to = taken().unwrap();
    assert!(to.1 && to.0.x == d.places[place].x && !over_open());
    // Off, there is no such row, on either map.
    change_config(|c| c.teleport = false, "teleport", "off");
    assert!(!more::acts_there(place).contains(&more::Act::Teleport));
    map_page::point_for_tests(None);
    over_map_shown(false);
    own::set_note(place, "");
}

/// The filter on the game's map looks for what is typed in the page's own
/// window, with the pad on its keyboard, and is there again after it.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn the_filter_on_the_games_map_finds_a_kind() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-seek");
    checklist::set_for_tests(None, &[], checklist::Reading::Never);
    let nav = |bit: u32| {
        over_input(0);
        over_input(bit);
        over_input(0);
    };
    page_key_pressed();
    assert!(!board().open);
    let tab = board().filter;
    over_map_shown(true);
    page_key_pressed();
    assert!(over_filter_open() && !board().open);
    // A place's details beside it: the destination is set there with the
    // game's own button, for which the filter shuts too.
    map_page::point_for_tests(Some(0));
    let details = config().binds.pad[binds::GAME_DETAILS];
    over_tick(0, &|_| false, 0, false);
    over_tick(details, &|_| false, 0, false);
    over_input(0);
    assert!(over_open() && over_filter_open() && !over_place());
    assert!(over_input(NAV_CONFIRM) && !over_open());
    map_page::point_for_tests(None);
    page_key_pressed();
    assert!(over_filter_open());
    // The pad's button: its keyboard is there, and the filter waits.
    nav(NAV_SEARCH);
    assert!(!over_open() && board().keyboard.is_some());
    let about = board().entry.as_ref().map(|e| e.about);
    assert_eq!(about, Some(entry::About::Kinds));
    typed("flam");
    save(&dir, "szukaj-w-grze", BIG);
    KEYS.store(true, Ordering::Relaxed);
    tap(&[0, NAV_CONFIRM]);
    assert!(!board().open && board().entry.is_none() && board().filter == tab);
    assert!(over_filter_open() && map_page::sought() == "flam");
    // The kind found is the row chosen.
    let kind = |i: usize| map::data().layers[i].key == "flamingos";
    let on = || map::over_for().0.iter().any(|&l| kind(l));
    let was = on();
    nav(NAV_CONFIRM);
    assert_ne!(on(), was);
    nav(NAV_CONFIRM);
    // Back: every row, then out of it.
    nav(NAV_BACK);
    assert!(over_filter_open() && map_page::sought().is_empty());
    nav(NAV_BACK);
    assert!(!over_open());
    // The game's map is left while it is typed, given up here: the filter
    // is there with the map, once.
    page_key_pressed();
    nav(NAV_SEARCH);
    over_map_shown(false);
    tap(&[0, NAV_BACK]);
    assert!(!board().open && !over_filter_open());
    over_map_shown(true);
    assert!(over_filter_open());
    over_map_shown(false);
    over_map_shown(true);
    assert!(!over_filter_open());
    over_map_shown(false);
    KEYS.store(false, Ordering::Relaxed);
}

#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn the_map_shows_the_trail_the_visits_and_how_far_it_is() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-extras");
    checklist::set_for_tests(None, &[], checklist::Reading::Never);
    let d = map::data();
    let shop = (0..d.places.len())
        .filter(|&p| d.layers[d.places[p].layer].key == "clothes")
        .min_by_key(|&p| (d.places[p].x - 1_700.0).hypot(d.places[p].y - 60.0) as i32)
        .unwrap();
    let word = |act: more::Act| more::word(Lang::Pl, act, shop);
    // Off, nothing is noted and nothing is there to press.
    let at = |x: f32, y: f32| Here {
        x,
        y,
        z: 0.0,
        ahead: (0.0, 1.0),
    };
    for i in 0..50u8 {
        went(at(1_300.0 + 20.0 * f32::from(i), 100.0));
    }
    assert_eq!(went::long(), 0.0);
    assert!(!more::acts(shop).contains(&more::Act::Visit));
    for row in [Row::Panel, Row::Trail, Row::Visits, Row::MapColors] {
        setting(row);
        tap(&[NAV_CONFIRM]);
    }
    let c = config();
    assert!(c.progress_panel && c.trail && c.shop_visits);
    assert_eq!(c.map_colors, map_page::MapColors::Night);
    let kept_settings = kept("achievements.ini");
    for line in [
        "map_colors = night",
        "progress_panel = on",
        "trail = on",
        "shop_visits = on",
    ] {
        assert!(kept_settings.contains(line), "{line}");
    }
    for i in 0..50u8 {
        went(at(1_300.0 + 20.0 * f32::from(i), 100.0));
    }
    assert!((970.0..985.0).contains(&went::long()), "{}", went::long());
    went::keep(true);
    assert!(kept("trail.txt").contains("1300,100 "));
    setting(Row::ClearTrail);
    save(&dir, "dodatki-ustawienia", BIG);
    board().settings = None;

    // A shop on the map: visited with its card's list, and not again.
    let layers = [
        "clothes",
        "flamingos",
        "waink",
        "eggs",
        "guns",
        "murals",
        "food",
    ];
    map::set_for_tests(&[], &layers, &[]);
    let eggs = d.layers.iter().find(|l| l.key == "eggs").unwrap();
    for p in eggs.places.clone().take(20) {
        checklist::place_ticked(p, true);
    }
    map::choose_for_tests(shop);
    board().refresh();
    map::focus(true, false);
    save(&dir, "dodatki-noc", BIG);
    let row = |b: &Board| {
        let place = map::scene().chosen.unwrap();
        assert!(b.more.is_some());
        more::acts(place)
            .iter()
            .position(|&a| a == more::Act::Visit)
    };
    assert_eq!(word(more::Act::Visit), "Zaznacz, że tu byłeś");
    tap(&[NAV_MORE]);
    let down = row(&board()).unwrap();
    tap(&vec![NAV_DOWN; down]);
    save(&dir, "dodatki-lista", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(word(more::Act::Visit), "Usuń odwiedziny");
    assert!(own::visited_at(shop).is_some() && map::scene().lists.visited.contains(&shop));
    assert!(kept("visits.txt").contains(d.places[shop].key));
    assert!(
        went::been(Lang::Pl, shop)
            .unwrap()
            .starts_with("Byłeś tu: ")
    );
    change_config(
        |c| c.map_colors = map_page::MapColors::Day,
        "map_colors",
        "day",
    );
    save(&dir, "dodatki-dzien", BIG);
    // It is in a copy, and counts for nothing.
    assert!(own::copy_text().contains("visits.txt\t"));
    assert_eq!(checklist::place_had(shop), checklist::Had::No);
    tap(&[NAV_MORE]);
    tap(&vec![NAV_DOWN; down]);
    tap(&[NAV_CONFIRM]);
    assert_eq!(own::visited_at(shop), None);

    // The trail goes with a second press only.
    setting(Row::ClearTrail);
    tap(&[NAV_CONFIRM]);
    assert!(went::long() > 0.0);
    save(&dir, "dodatki-na-pewno", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(went::long(), 0.0);
    assert!(!kept("trail.txt").contains("1300"));
    for p in eggs.places.clone().take(20) {
        checklist::place_ticked(p, false);
    }
    board().close();
}

/// The list of what else can be done opens from every card, however much is
/// said in it and beside it: its sign is over the card, all on the map.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn the_dots_are_on_every_card() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-dots");
    checklist::set_for_tests(None, &[], checklist::Reading::Never);
    let d = map::data();
    let first = |key: &str| {
        let layer = d.layers.iter().find(|l| l.key == key).unwrap();
        (layer.places.clone())
            .find(|&p| !map::photos_of(p).is_empty())
            .unwrap()
    };
    let layers = ["atms", "stickups", "weapons", "scoops", "gangs"];
    map::set_for_tests(&[], &layers, &[]);
    change_config(|c| c.teleport = true, "teleport", "on");
    let mut photos = 0;
    for place in layers.map(first) {
        for lang in Lang::ALL {
            change_config(|c| c.lang = lang, "language", lang.code());
            map::choose_for_tests(place);
            board().refresh();
            map::focus(true, false);
            // (Where they are is known: guiding is offered too.)
            map::me_for_tests(Some(Here {
                x: 1_000.0,
                y: 0.0,
                z: 0.0,
                ahead: (0.0, 1.0),
            }));
            assert!(guide::can(place));
            let name = format!(
                "kropki-{}-{}",
                d.layers[d.places[place].layer].key,
                lang.code()
            );
            save(&dir, &name, (1280, 720));
            let (photo, dots) = map_page::dots_for_tests();
            let dots = dots.unwrap();
            assert!(dots.2 - dots.0 >= 120.0 && dots.0 > 0.0, "{name}: {dots:?}");
            if let Some(photo) = photo {
                photos += 1;
                assert!(dots.3 < photo.1, "{name}: {photo:?} {dots:?}");
            }
        }
    }
    eprintln!("{photos} cards with a photo");
    map::me_for_tests(None);
    change_config(|c| c.lang = Lang::Pl, "language", "pl");
    change_config(|c| c.teleport = false, "teleport", "off");
    board().close();
}

/// A hideout's card tells what there is to take, each ticked as its own
/// place is; a row or the list of the three dots leads there, and back.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn a_hideout_tells_what_to_take() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-take");
    checklist::set_for_tests(None, &[], checklist::Reading::Never);
    let hideout = map::place_of("native_operation_region_f8768000_3655776105").unwrap();
    let things = map::gangs::things(hideout);
    assert_eq!(things.len(), 4);
    map::set_for_tests(&[], &["gangs"], &[]);
    let safe = things[0];
    checklist::place_ticked(safe, true);
    assert_eq!(map::gangs::had_of(hideout), (1, 4));
    let show = |name: &str, size| {
        map::choose_for_tests(hideout);
        board().refresh();
        map::focus(true, false);
        save(&dir, name, size);
    };
    for lang in Lang::ALL {
        change_config(|c| c.lang = lang, "language", lang.code());
        show(&format!("zabrac-{}", lang.code()), BIG);
        assert_eq!(map_page::take_for_tests().len(), 4);
    }
    change_config(|c| c.lang = Lang::Pl, "language", "pl");
    show("zabrac-male", (1280, 720));
    let rows = map_page::take_for_tests();
    for (i, r) in rows.iter().enumerate() {
        let at = ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0);
        assert_eq!(map_page::spot(at.0, at.1), map_page::Spot::Take(i));
        assert!(r.1 > 0.0);
    }
    // By the list of the three dots: the things first, then the others.
    tap(&[NAV_MORE, NAV_DOWN]);
    save(&dir, "zabrac-lista", BIG);
    assert!(map_page::take_for_tests().is_empty());
    tap(&[NAV_CONFIRM]);
    assert_eq!(map::scene().chosen, Some(things[1]));
    board().refresh();
    save(&dir, "zabrac-rzecz", BIG);
    assert_eq!(map::scene().chosen, Some(things[1]), "its layer is off");
    // And back.
    tap(&[NAV_MORE, NAV_CONFIRM]);
    assert_eq!(map::scene().chosen, Some(hideout));
    checklist::place_ticked(safe, false);
    board().close();
}

#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn a_language_comes_from_a_file() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let mine = "[[language]]\nname=Česky\n[[words]]\nsettings=Nastavení\nback=zpět\nset_lang=Jazyk\n\
                [[texts]]\n@map_tab=Mapa\n@lang_file=Šablona překladu|Zapíše všechny texty do souboru\n\
                [[achievements]]\n1=První krok | Popis\n[[map]]\nl.eggs=Velikonoční vajíčka\n";
    let file = "local-interactive-language-czech.txt";
    let (dir, data) = begin_with("own-page-language", &[(file, mine)]);
    let langs: Vec<Lang> = lang_file::langs().collect();
    assert_eq!(langs, [Lang::File(0)]);
    // It comes after the others, and the settings' file names it.
    setting(Row::Language);
    for _ in 0..3 * Lang::ALL.len() {
        if config().lang == Lang::File(0) {
            break;
        }
        tap(&[NAV_RIGHT]);
    }
    assert_eq!(config().lang, Lang::File(0));
    assert!(kept("achievements.ini").contains("language = file:czech"));
    let read = parse_config("language = file:czech");
    assert_eq!((read.0.lang, read.1.len()), (Lang::File(0), 0));
    assert_eq!(parse_config("language = file:none").1.len(), 1);
    save(&dir, "jezyk-czeski", BIG);
    assert_eq!(words(config().lang).settings, "Nastavení");
    assert_eq!(words(config().lang).close, EN.close);
    let search = checklist::text(config().lang, "@search_circle");
    assert_eq!(search, checklist::text(Lang::En, "@search_circle"));
    assert_eq!(names()[&1].name, "První krok");
    assert_eq!(names()[&1].points, {
        let english = parse_names(built_in_names(host().title_id(), Lang::En).unwrap());
        english[&1].points
    });
    // Every place has a name in it, the English one where it has none.
    let d = map::data();
    for p in 0..d.places.len() {
        assert_eq!(
            map::place_name(config().lang, p).is_empty(),
            map::place_name(Lang::En, p).is_empty()
        );
    }
    // The template is written beside it; one worked on is not written over.
    let template = data.join("local-interactive-language-template.txt");
    setting(Row::LangFile);
    tap(&[NAV_CONFIRM]);
    assert_eq!(done(), (Some(Row::LangFile), None));
    let text = std::fs::read_to_string(&template).unwrap();
    assert!(text.contains("[[words]]") && text.contains("\nsettings=Settings\n"));
    save(&dir, "jezyk-wzor", BIG);
    tap(&[NAV_CONFIRM]);
    let files = || std::fs::read_dir(&data).unwrap().count();
    let n = files();
    std::fs::write(&template, text.replace("=Settings", "=Nastavení")).unwrap();
    tap(&[NAV_CONFIRM]);
    assert_eq!(files(), n + 1);
    assert!(
        std::fs::read_to_string(&template)
            .unwrap()
            .contains("=Nastavení")
    );
    board().close();
}

/// What is only looked for has a sign of its own in its circle's middle, on
/// every map; told of, the usual one where it is.
#[test]
#[ignore = "makes pictures"]
fn a_circles_middle_is_not_the_place() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-circle");
    map::circles::untold_for_tests();
    let d = map::data();
    let place = d.layers.iter().find(|l| l.key == "flamingos").unwrap();
    let place = place.places.start + 4;
    checklist::set_for_tests(None, &[], checklist::Reading::Never);
    checklist::place_ticked(place, false);
    change_config(|c| c.search_circle = 100, "search_circle", "100");
    map::circles::changed();
    map::choose(&map::Row::Spot(place));
    board().refresh();
    save(&dir, "krag-zakryty", BIG);
    assert!(map::circles::reveal(place));
    board().refresh();
    save(&dir, "krag-pokazany", BIG);
    change_config(|c| c.search_circle = 0, "search_circle", "off");
    map::circles::untold_for_tests();
    map::circles::changed();
    board().close();
}

#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn the_album_is_gone_through() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-album");
    album::WAITS.store(true, Ordering::Relaxed);
    let d = map::data();
    let part = |key: &'static str| {
        let mut b = board();
        b.narrow(Filter::Checklist);
        b.album.section = key;
        b.narrow(Filter::Album);
        let shown = matches!(&b.items[b.selected], Item::AlbumSection(s) if s.key == key);
        assert!(shown && !b.deep, "{key}");
    };
    let tile = || {
        let b = board();
        match &b.items[b.selected] {
            Item::Tiles(row) => row.at(b.album.col).unwrap().thing,
            other => panic!("{other:?}"),
        }
    };
    // Some are had.
    for key in ["standout", "weapons", "cards"] {
        let layer = d.layers.iter().find(|l| l.key == key).unwrap();
        for p in layer.places.clone().step_by(3) {
            checklist::place_ticked(p, true);
        }
    }
    part("standout");
    save(&dir, "album-auta", BIG);
    // Into the tiles, along the row, and out at its start.
    tap(&[NAV_RIGHT]);
    assert!(board().deep);
    let first = tile();
    tap(&[NAV_RIGHT]);
    assert_ne!(tile(), first);
    tap(&[NAV_LEFT]);
    assert_eq!(tile(), first);
    tap(&[NAV_LEFT]);
    assert!(!board().deep);
    tap(&[NAV_CONFIRM, NAV_RIGHT, NAV_DOWN]);
    save(&dir, "album-wybrany", BIG);
    // The card: the photos turn, up and down go to the next thing.
    let here = tile();
    tap(&[NAV_CONFIRM]);
    assert_eq!(board().album.open, Some((here, 0)));
    save(&dir, "album-karta", BIG);
    tap(&[NAV_DOWN]);
    let next = tile();
    assert!(next != here && board().album.open == Some((next, 0)));
    tap(&[NAV_UP]);
    assert_eq!(board().album.open, Some((here, 0)));
    tap(&[NAV_BACK]);
    assert!(board().album.open.is_none() && board().deep && board().open);
    // On the map: that very place.
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert_eq!(board().filter, Filter::Map);
    let album::Thing::Place(place) = here else {
        panic!("{here:?}");
    };
    // (It stays chosen as the list is made anew, its layer off or not.)
    map::choose(&map::Row::Whole {
        group: None,
        on: false,
    });
    board().refresh();
    assert_eq!(map::chosen_for_tests(Some(place)), Some(place));
    save(&dir, "album-mapa", BIG);
    // Names kept back, and what a search finds of them.
    change_config(|c| c.album_hides = true, "album_hide_names", "on");
    part("variants");
    tap(&[NAV_CONFIRM]);
    save(&dir, "album-bronie-ukryte", BIG);
    change_config(|c| c.album_hides = false, "album_hide_names", "off");
    part("variants");
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    save(&dir, "album-karta-broni", BIG);
    tap(&[NAV_BACK]);
    for key in ["vehicles", "weapons", "animals", "cards", "flamingos"] {
        part(key);
        save(&dir, &format!("album-{key}"), BIG);
        tap(&[NAV_CONFIRM, NAV_CONFIRM]);
        assert!(board().album.open.is_some(), "{key}");
        save(&dir, &format!("album-{key}-karta"), BIG);
        tap(&[NAV_BACK]);
    }
    // Found by a word, across the parts, and none by what is not there.
    part("standout");
    board().search = "sanchez".into();
    board().refresh();
    save(&dir, "album-szukaj", BIG);
    // (The box shows what was typed.)
    let (left, right) = *SEARCH_SPOT.lock().unwrap();
    assert!(right - left > 120.0, "{left} {right}");
    assert!(board().items.len() > 1);
    board().search = "qqqq".into();
    board().refresh();
    assert!(board().items.contains(&Item::NoMatch));
    save(&dir, "album-szukaj-nic", BIG);
    board().search.clear();
    // The tabs have room in long words too.
    for (lang, code) in [(Lang::De, "de"), (Lang::Ru, "ru")] {
        change_config(|c| c.lang = lang, "language", code);
        part("standout");
        tap(&[NAV_CONFIRM, NAV_CONFIRM]);
        save(&dir, &format!("album-{code}"), (1280, 720));
        tap(&[NAV_BACK]);
    }
    change_config(|c| c.lang = Lang::Pl, "language", "pl");
    // An animal: its line in the checklist, where it is met.
    part("animals");
    tap(&[NAV_CONFIRM]);
    let album::Thing::Met(met) = tile() else {
        panic!();
    };
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    {
        let b = board();
        assert_eq!(b.filter, Filter::Checklist);
        let on =
            |i: &Item| matches!(i, Item::Map(map::Row::Species { species, .. }) if *species == met);
        assert!(on(&b.items[b.selected]));
    }
    save(&dir, "album-zwierze-lista", BIG);
    // Another tab shuts the card.
    part("cards");
    tap(&[NAV_CONFIRM, NAV_CONFIRM, NAV_FILTER]);
    assert!(board().album.open.is_none() && board().filter == Filter::Stats);
    // Keys, on a small screen.
    KEYS.store(true, Ordering::Relaxed);
    part("standout");
    tap(&[NAV_CONFIRM]);
    save(&dir, "album-maly", (1280, 720));
    tap(&[NAV_CONFIRM]);
    save(&dir, "album-maly-karta", (1280, 720));
    KEYS.store(false, Ordering::Relaxed);
    board().close();
    album::WAITS.store(false, Ordering::Relaxed);
}

/// The page with the achievements off: their tabs are gone, the others and
/// what was unlocked stay.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn without_the_achievements() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-without");
    const AT: (u32, u32) = (1920, 1080);
    let had = progress();
    board().narrow(Filter::Unlocked);
    save(&dir, "on", AT);
    let row = ROWS.iter().position(|&r| r == Row::Achievements).unwrap();
    tap(&[NAV_MENU]);
    board().settings.as_mut().unwrap().row = row;
    save(&dir, "gear-on", AT);
    tap(&[NAV_CONFIRM]);
    assert!(!config().achievements);
    save(&dir, "gear-off", AT);
    // Back from the gear: the first tab there is.
    tap(&[NAV_BACK]);
    assert_eq!(board().filter, Filter::Checklist);
    for tab in Filter::tabs(false) {
        assert_eq!(board().filter, *tab);
        save(&dir, &format!("off-{tab:?}"), AT);
        // (Past the last one is the gear, then the first one.)
        tap(&[NAV_FILTER]);
    }
    // (The GPS's own page, then the gear.)
    assert!(board().settings.is_some_and(|s| s.gps.is_some()));
    tap(&[NAV_FILTER]);
    assert!(board().settings.is_some_and(|s| s.gps.is_none()));
    tap(&[NAV_FILTER]);
    assert_eq!(board().filter, Filter::Checklist);
    tap(&[NAV_FILTER_BACK]);
    assert!(board().settings.is_some());
    // On again, with all that was unlocked.
    board().settings.as_mut().unwrap().row = row;
    tap(&[NAV_CONFIRM]);
    assert!(config().achievements && progress() == had);
    tap(&[NAV_FILTER]);
    assert_eq!(board().filter, Filter::All);
    board().close();
}

/// Every window of the page's in every look, in Polish (or `LOOK_LANG`);
/// `LOOK` names a look to have by itself.
#[test]
#[ignore = "writes files of its own, and pictures to look at"]
fn every_window_in_every_look() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, _) = begin("own-page-looks");
    crate::loot::loot_can(true);
    const AT: (u32, u32) = (1920, 1080);
    let lang = std::env::var("LOOK_LANG").ok();
    let lang = Lang::ALL
        .into_iter()
        .find(|l| Some(l.code()) == lang.as_deref());
    let lang = lang.unwrap_or(Lang::Pl);
    change_config(|c| c.lang = lang, "language", lang.code());
    let only = std::env::var("LOOK").ok();
    let d = map::data();
    for key in ["standout", "weapons", "cards"] {
        let layer = d.layers.iter().find(|l| l.key == key).unwrap();
        for p in layer.places.clone().step_by(3) {
            checklist::place_ticked(p, true);
        }
    }
    for theme in IconTheme::ALL {
        let of = theme.name();
        if only.as_deref().is_some_and(|o| o != of) {
            continue;
        }
        change_config(|c| c.icon_theme = theme, "icon_theme", of);
        let shot = |what: &str| save(&dir, &format!("{of}-{what}"), AT);
        for (i, tab) in Filter::ALL.into_iter().enumerate() {
            board().narrow(tab);
            shot(&format!("tab{i}"));
        }
        // The album's tiles; a place's card with its list, and its details.
        board().narrow(Filter::Album);
        tap(&[NAV_RIGHT]);
        shot("album-in");
        tap(&[NAV_CONFIRM]);
        shot("album-card");
        tap(&[NAV_BACK, NAV_BACK]);
        board().narrow(Filter::Map);
        map::set_for_tests(&[], &["atms", "stickups", "weapons", "scoops"], &[]);
        let layer = d.layers.iter().find(|l| l.key == "weapons").unwrap();
        let place = (layer.places.clone()).find(|&p| !map::photos_of(p).is_empty());
        map::choose_for_tests(place.unwrap());
        board().refresh();
        map::focus(true, false);
        shot("map-card");
        change_config(|c| c.teleport = true, "teleport", "on");
        tap(&[NAV_MORE]);
        shot("map-list");
        tap(&[NAV_CONFIRM]);
        shot("map-note");
        tap(&[NAV_BACK]);
        map::focus(false, false);
        // The same place on the game's own map, and the list there.
        over_map_shown(true);
        map_page::point_for_tests(place);
        over_tick(0, &|_| false, 0, false);
        over_tick(config().binds.pad[binds::GAME_MORE], &|_| false, 0, false);
        over_tick(0, &|_| false, 0, false);
        map_page::list_for_tests(Some(&dir.join(format!("{of}-game-list.png"))));
        over_input(0);
        over_input(NAV_BACK);
        map_page::point_for_tests(None);
        over_map_shown(false);
        for (what, row) in [
            ("set1", Row::Binds),
            ("set2", Row::SoundStyle),
            ("set3", Row::Teleport),
            ("set4", Row::Minimap),
            ("set5", Row::Panel),
            ("set6", Row::Tutorial),
        ] {
            setting(row);
            shot(what);
        }
        setting(Row::Compass);
        shot("compass");
        setting(Row::Binds);
        tap(&[NAV_CONFIRM]);
        shot("binds");
        setting(Row::Binds);
        board().settings = Some(Settings::gps_tab());
        shot("gps");
        setting(Row::Arrange);
        tap(&[NAV_CONFIRM]);
        shot("places");
        board().close();
        begin_again();
        setting(Row::Tutorial);
        tap(&[NAV_CONFIRM]);
        for i in 0..8 {
            shot(&format!("tour{i}"));
            tap(&[NAV_FILTER]);
        }
        board().close();
        // The kinds' signs that came last, each in the look's own.
        let kinds = ["fuel", "pumps", "lootboxes", "stashes"];
        let mut some = map_page::kinds_near(config(), (900, 500), 1.6, kinds).unwrap();
        let to = dir.join(format!("{}-kinds.png", theme.name()));
        let bytes = |w: &u32| [(w >> 16) as u8, (w >> 8) as u8, *w as u8];
        let pixels: Vec<_> = some.words().iter().map(bytes).collect();
        png(&to, some.w, some.h, &pixels);
        // What is new, page after page, as it opens by itself.
        change_config(|c| c.news_seen = [6, 0, 0], "news_seen", "6.0.0");
        change_config(|c| c.tutorial = false, "tutorial", "off");
        assert!(greet());
        settle();
        let mut i = 0;
        while board().welcome.is_some() {
            shot(&format!("news{i}"));
            tap(&[NAV_CONFIRM]);
            i += 1;
        }
        assert!(i > 2, "{i} pages");
        board().close();
        begin_again();
    }
    change_config(|c| c.icon_theme = IconTheme::Usual, "icon_theme", "usual");
    board().close();
}

/// Each setting answers to the buttons: right changes it, which is written to
/// the file, and left puts it back; or it does or opens something.
#[test]
#[ignore = "writes files of its own"]
fn every_setting_answers() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, data) = begin("own-page-answers");
    let state = || {
        let b = board();
        let s = (b.settings).map(|s| {
            (
                s.done,
                s.failed,
                s.confirm.is_some(),
                s.binds,
                s.gps,
                s.saves,
            )
        });
        let other = (b.welcome.is_some(), b.arrange.is_some(), b.entry.is_some());
        format!("{s:?} {other:?}")
    };
    // (Not in the file: what is known of the game, and whose the language is.)
    let written = |c: &Config| Config {
        total: 0,
        lang_from: Config::default().lang_from,
        ..c.clone()
    };
    let mut silent = Vec::new();
    for row in ROWS.into_iter().filter(|r| !r.is_head()) {
        setting(row);
        let (was, before) = (config().clone(), state());
        let mut pressed = 0;
        for bit in [NAV_RIGHT, NAV_LEFT, NAV_CONFIRM] {
            tap(&[bit]);
            pressed = bit;
            if config().clone() != was || state() != before {
                break;
            }
        }
        if config().clone() != was {
            let read = parse_config(&kept(CONFIG_FILE)).0;
            assert!(written(&read) == written(config()), "{row:?}: not kept");
            tap(&[if pressed == NAV_LEFT {
                NAV_RIGHT
            } else {
                NAV_LEFT
            }]);
            assert!(config().clone() == was, "{row:?}: not put back");
        } else if state() == before {
            silent.push(row);
        }
        board().close();
        begin_again();
    }
    // Nothing for these here: no other screen, trail or save.
    let none = [Row::Second, Row::ClearTrail, Row::Fit, Row::FitAll];
    assert_eq!(silent, none);
    for (i, part) in gps::Part::ALL.into_iter().enumerate() {
        setting(Row::Binds);
        board().settings = Some(Settings::gps_tab());
        tap(&vec![NAV_DOWN; i]);
        let was = config().clone();
        tap(&[NAV_RIGHT]);
        assert!(config().clone() != was, "{part:?}");
        tap(&[NAV_LEFT]);
        assert!(config().clone() == was, "{part:?}");
        board().close();
        begin_again();
    }
    let _ = std::fs::remove_dir_all(data);
    board().close();
}
