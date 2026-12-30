//! What the user makes themself on the menu's map, done with the buttons and
//! kept in files of its own: run by itself (`-- --ignored`), its pictures
//! go to `OWN_PNG` (a folder; by default the builds' folder of pictures).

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
}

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
    let copies = backups().len();
    setting(Row::Import);
    tap(&[NAV_CONFIRM]);
    assert_ne!(kept("checklist.txt"), was.0);
    save(&dir, "import", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(done(), (Some(Row::Import), None));
    assert_eq!((kept("checklist.txt"), own::copy_text()), was);
    // What was there before is in a copy, and comes back from it.
    assert_eq!(backups().len(), copies + 1);
    assert!(restore_newest());
    assert_ne!(kept("checklist.txt"), was.0);
    assert!(own::none());
    assert!(restore_newest() && own::copy_text() == was.1);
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
    let copies = backups().len();
    tap(&[NAV_CONFIRM]);
    assert_eq!(done(), (Some(Row::Fit), None));
    assert_eq!(backups().len(), (copies + 1).min(BACKUPS_KEPT));
    assert!(!checklist::place_had(told).done() && checklist::place_had(silent).done());
    assert!(
        checklist::place_had(told + 1).done(),
        "the game's own stays"
    );
    // Those it cannot tell of go by the other button only.
    setting(Row::FitAll);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert!(!checklist::place_had(silent).done());
    assert_eq!(checklist::fits_not(true), Some(0));
    save(&dir, "dopasuj-wszystko", BIG);
    assert!(restore_newest() && checklist::place_had(silent).done());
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
    // One alone cannot go.
    setting(Row::ProfileDrop);
    tap(&[NAV_CONFIRM, NAV_CONFIRM]);
    assert_eq!((done(), names().0.len()), ((None, None), 1));
    save(&dir, "profil-jeden", BIG);

    // A new one, named with the keyboard: nothing of the first is in it.
    setting(Row::Profile);
    save(&dir, "profil", BIG);
    tap(&[NAV_RIGHT]);
    save(&dir, "profil-nowy", BIG);
    tap(&[NAV_CONFIRM]);
    assert!(board().entry.is_some());
    save(&dir, "profil-nazwa-pad", BIG);
    KEYS.store(true, Ordering::Relaxed);
    typed("Od nowa");
    save(&dir, "profil-nazwa", BIG);
    tap(&[NAV_CONFIRM]);
    assert!(board().entry.is_none() && board().settings.is_some());
    assert_eq!(done(), (Some(Row::Profile), None));
    assert_eq!(names(), (vec!["Główny".to_owned(), "Od nowa".into()], 1));
    assert!(!had(one) && own::note(one).is_none() && !robbed());
    save(&dir, "profil-drugi", BIG);
    checklist::place_ticked(two, true);
    own::set_note(two, "tutaj");
    // Choosing does nothing yet; pressing does.
    tap(&[NAV_LEFT]);
    assert!(had(two) && !had(one));
    save(&dir, "profil-inny", BIG);
    tap(&[NAV_CONFIRM]);
    assert_eq!(names().1, 0);
    assert!(had(one) && !had(two) && robbed());
    assert_eq!(own::note(one).as_deref(), Some("żółta łódź"));
    assert!(own::note(two).is_none());
    assert_eq!(checklist::copy_text().unwrap(), choice);
    // Moved off the row, what was chosen is not.
    tap(&[NAV_RIGHT, NAV_DOWN, NAV_UP]);
    assert_eq!(board().settings.unwrap().profile, None);
    // Another name for the one in use; none is its first name again.
    tap(&[NAV_CONFIRM]);
    typed("Moja gra");
    tap(&[NAV_CONFIRM]);
    assert_eq!(names().0[0], "Moja gra");
    profile::rename("");
    assert_eq!(names().0[0], "Główny");
    // The copy made as one came into use is of it.
    assert!(profile::switch(1) && restore_newest());
    assert!(had(two) && !had(one));
    // Five at the most, and one without a name has its number.
    for _ in 0..3 {
        assert!(profile::add(""));
    }
    assert!(!profile::add("za dużo"));
    assert_eq!((names().0.len(), names().0[4].as_str()), (5, "Profil 5"));
    setting(Row::Profile);
    tap(&[NAV_RIGHT]);
    assert_eq!(board().settings.unwrap().profile, Some(0), "no new one");
    save(&dir, "profil-piec", BIG);
    while names().0.len() > 2 {
        assert!(profile::drop_now());
        assert!(profile::switch(names().0.len() - 1));
    }
    // The second goes, and comes back from the file written first.
    assert!(had(two));
    let files = carry::found().len();
    setting(Row::ProfileDrop);
    tap(&[NAV_CONFIRM]);
    save(&dir, "profil-usun", BIG);
    assert!(had(two));
    tap(&[NAV_CONFIRM]);
    assert_eq!(done(), (Some(Row::ProfileDrop), None));
    assert_eq!(names(), (vec!["Główny".to_owned()], 0));
    assert!(had(one) && !had(two));
    save(&dir, "profil-usuniety", BIG);
    assert!(carry::found().len() >= files);
    assert!(kept("profile-2.txt").is_empty());
    assert!(profile::add("Znowu") && !had(two));
    assert!(carry::read(&carry::found()[0].path) && had(two));
    board().close();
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
    assert_eq!((all.len(), known().count()), (889, 530));
    assert_eq!(map::things(layer), 59 + 359);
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
    assert_eq!(shown(true), 889);
    // (The map's own choices, kept anew, leave it.)
    map::choose(&map::Row::HideDone(true));
    map::choose(&map::Row::HideDone(false));
    assert_eq!(had(place), checklist::Had::Tried);
    assert!(map::press(same[1]));
    assert_eq!(had(place), checklist::Had::Own);
    assert!(!kept("checklist.txt").contains("@started/"));
    assert_eq!(shown(true), 889 - same.len());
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
/// said beside it: with a photo the three dots had no room in some languages.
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
    let layers = ["atms", "stickups", "weapons", "scoops"];
    map::set_for_tests(&[], &layers, &[]);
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
            assert!(dots.2 - dots.0 >= 26.0, "{name}: {dots:?}");
            if let Some(photo) = photo {
                photos += 1;
                assert!(dots.0 - photo.2 >= 76.0, "{name}: {photo:?} {dots:?}");
            }
        }
    }
    eprintln!("{photos} cards with a photo");
    map::me_for_tests(None);
    change_config(|c| c.lang = Lang::Pl, "language", "pl");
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
    assert!(board().settings.is_some());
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
        map::focus(false, false);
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
        setting(Row::Binds);
        tap(&[NAV_CONFIRM]);
        shot("binds");
        setting(Row::Gps);
        board().settings.as_mut().unwrap().gps = Some(gps_page::Page::default());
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
                s.profile,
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
    // Nothing for these here: no other screen, trail, profile or save.
    let none = [
        Row::Second,
        Row::ClearTrail,
        Row::ProfileDrop,
        Row::Fit,
        Row::FitAll,
    ];
    assert_eq!(silent, none);
    for (i, part) in gps::Part::ALL.into_iter().enumerate() {
        setting(Row::Gps);
        board().settings.as_mut().unwrap().gps = Some(gps_page::Page::default());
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
