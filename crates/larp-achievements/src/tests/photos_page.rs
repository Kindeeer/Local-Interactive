//! The player's own photos from the moment something is found to the copy to
//! share: run by itself (`-- --ignored`); its pictures go to `PHOTOS_PNG`.

use super::*;

static SHOWN: Mutex<Option<Painter>> = Mutex::new(None);
/// Where the player is, what the game shows (None: nothing) and what was
/// opened.
static AT: Mutex<Option<Here>> = Mutex::new(None);
static GAME: Mutex<Option<usize>> = Mutex::new(None);
static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// A notice showed.
static TOLD: AtomicBool = AtomicBool::new(false);

struct Game(PathBuf);

impl Host for Game {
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
        Some(LastInput::Pad)
    }
    fn here(&self) -> Option<Here> {
        *AT.lock().unwrap()
    }
    fn photographs(&self) -> bool {
        true
    }
    fn photograph(&self, most: (u32, u32)) -> Option<Shot> {
        let of = map_page::newer_photo((*GAME.lock().unwrap())?)?;
        assert!(of.w <= most.0 && of.h <= most.1);
        Some(Shot {
            width: of.w,
            height: of.h,
            bgra: of.bgra,
        })
    }
    fn photos(&self) -> Option<PathBuf> {
        Some(self.0.join("photos"))
    }
    fn open_page(&self, url: &str) {
        OPENED.lock().unwrap().push(url.to_owned());
    }
    fn set_toast_anchor(&self, _: u8) {}
    fn show_toast(&self, _: Painter) {
        TOLD.store(true, Ordering::Relaxed);
    }
    fn slide_toast(&self, _: u32) {}
    fn hide_toast(&self) {}
    fn show_board(&self, painter: Painter) {
        *SHOWN.lock().unwrap() = Some(painter);
    }
    fn hide_board(&self) {}
}

/// Waits till it is so (what is done is done on threads of their own).
fn soon(what: &str, is: impl Fn() -> bool) {
    let since = std::time::Instant::now();
    while !is() {
        assert!(since.elapsed().as_secs() < 8, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn never(is: impl Fn() -> bool) {
    std::thread::sleep(Duration::from_millis(700));
    assert!(!is());
}

fn save(dir: &Path, name: &str) {
    for last in [false, true] {
        map::settle_for_tests();
        show_board();
        let painter = SHOWN.lock().unwrap().clone().unwrap();
        let image = painter(1920, 1080).unwrap();
        if last {
            let file = dir.join(format!("{name}.png"));
            png(&file, image.width, image.height, &shown(&image));
        }
    }
}

fn stand_at(place: usize, by: f32) {
    let p = &map::data().places[place];
    *AT.lock().unwrap() = Some(Here {
        x: p.x + by,
        y: p.y,
        z: 0.0,
        ahead: (0.0, 1.0),
    });
}

#[test]
#[ignore = "writes files of its own, one to the Recycle Bin, and pictures to look at"]
fn a_photo_is_taken_shown_shared_and_deleted() {
    let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    let temp = std::env::temp_dir();
    let dir = std::env::var_os("PHOTOS_PNG").map_or_else(|| temp.join("photos-png"), PathBuf::from);
    let data = temp.join("photos-page");
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    set_host(Box::leak(Box::new(Game(data.clone()))));
    change_config(|c| c.lang = Lang::Pl, "language", "pl");
    let d = map::data();
    let first = |key: &str| (d.layers.iter().find(|l| l.key == key).unwrap().places).start;
    let told = first("flamingos");
    let counts = |places: &[usize]| checklist::Counts {
        found: (places.iter())
            .flat_map(|&p| d.places[p].game.iter().copied())
            .collect(),
        ..checklist::Counts::default()
    };
    let tell = |places: &[usize]| checklist::counts_read(Some(counts(places)));
    let has = |p: usize| photos::of(p).is_some();
    *GAME.lock().unwrap() = Some(1831);

    // That there are such photos is told once, and it is kept.
    tell_of_photos();
    assert!(TOLD.swap(false, Ordering::Relaxed) && config().photos_told);
    let kept = std::fs::read_to_string(data.join(CONFIG_FILE)).unwrap();
    assert!(kept.contains("photos_told = on"));
    tell_of_photos();
    assert!(!TOLD.load(Ordering::Relaxed));

    // Off: nothing is taken, and there is no folder.
    stand_at(told + 1, 3.0);
    tell(&[told]);
    tell(&[told, told + 1]);
    photos::got(told);
    never(|| data.join("photos").exists());

    page_key_pressed();
    board_input(0);
    let row = ROWS.iter().position(|&r| r == Row::OwnPhotos).unwrap();
    board().settings = Some(Settings {
        row,
        ..Settings::default()
    });
    let view = board().layout().view;
    if let Some(s) = board().settings.as_mut() {
        s.follow(view);
    }
    save(&dir, "ustawienie-puste");
    board().settings = None;
    board().close();

    // On. What a save just loaded has is not found now.
    change_config(|c| c.own_photos = 250, "own_photos", "250");
    checklist::counts_gone();
    stand_at(told, 3.0);
    tell(&[told]);
    never(|| has(told));
    // The next one is, where the player is; one far from them is not.
    stand_at(told + 1, 3.0);
    tell(&[told, told + 1]);
    soon("taken", || has(told + 1));
    stand_at(told + 2, 300.0);
    tell(&[told, told + 1, told + 2]);
    never(|| has(told + 2));
    // One ticked by hand has none.
    checklist::place_ticked(told + 3, true);
    never(|| has(told + 3));
    // While the game shows nothing it waits for it.
    *GAME.lock().unwrap() = None;
    stand_at(told + 4, 3.0);
    tell(&[told, told + 1, told + 2, told + 4]);
    never(|| has(told + 4));
    *GAME.lock().unwrap() = Some(1831);
    soon("taken later", || has(told + 4));
    assert_eq!(photos::used().0, 2);

    // It is the first of the place's photos, with the pack's after it.
    let place = told + 1;
    let all = map::photos_of(place);
    assert_eq!(photos::place(all[0]), Some(place));
    assert_eq!(&all[1..], &d.places[place].photos[..]);
    *AT.lock().unwrap() = None;
    page_key_pressed();
    board_input(0);
    board().narrow(Filter::Map);
    map::set_for_tests(&[], &["flamingos"], &[]);
    map::choose_for_tests(place);
    board().refresh();
    map::focus(true, false);
    save(&dir, "karta");
    let acts = more::acts(place);
    let at = |act| acts.iter().position(|&a| a == act).unwrap();
    board().more = Some(at(more::Act::SharePhoto));
    save(&dir, "lista");
    // A copy to share: its folder opens, once.
    more::choose(&mut board(), at(more::Act::SharePhoto));
    soon("shared", || !OPENED.lock().unwrap().is_empty());
    let folder = data.join("photos").join("to-share");
    assert_eq!(*OPENED.lock().unwrap(), [folder.to_string_lossy()]);
    let copies: Vec<PathBuf> = (std::fs::read_dir(&folder).unwrap())
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(copies.len(), 1);
    std::fs::copy(&copies[0], dir.join("do-wyslania.jpg")).unwrap();
    // The large one, and the album's.
    map::enlarge();
    save(&dir, "duze");
    map::shrink();
    // The same in each theme, with what shows on the game's own map.
    for theme in IconTheme::ALL {
        change_config(|c| c.icon_theme = theme, "icon_theme", theme.name());
        board().more = Some(at(more::Act::SharePhoto));
        save(&dir, &format!("motyw-{}", theme.name()));
        board().more = None;
        for (what, w, h, px) in map_page::cards_for_tests(config(), place) {
            let name = format!("mapa-gry-{}-{what}.png", theme.name());
            png(&dir.join(name), w, h, &px);
        }
    }
    change_config(|c| c.icon_theme = IconTheme::Usual, "icon_theme", "usual");
    map::focus(false, false);
    board().narrow(Filter::Album);
    board().album.open = Some((album::Thing::Place(place), 0));
    board().deep = true;
    save(&dir, "album");
    board().album.open = None;
    board().narrow(Filter::Map);
    // The gear.
    let row = ROWS.iter().position(|&r| r == Row::OwnPhotos).unwrap();
    board().settings = Some(Settings {
        row,
        ..Settings::default()
    });
    let view = board().layout().view;
    if let Some(s) = board().settings.as_mut() {
        s.follow(view);
    }
    save(&dir, "ustawienie");
    // No room for more: none is taken, those there stay.
    std::fs::write(
        data.join("photos").join("1").join("big.bin"),
        vec![0; 250_000_000],
    )
    .unwrap();
    photos::let_go();
    assert!(photos::full());
    save(&dir, "ustawienie-pelne");
    photos::got(told + 5);
    never(|| has(told + 5));
    std::fs::remove_file(data.join("photos").join("1").join("big.bin")).unwrap();
    photos::let_go();
    board().settings = None;

    // Another profile has its own; one that goes leaves none to the next of
    // its number.
    assert!(profile::add("druga"));
    assert!(!has(place));
    photos::got(told + 5);
    soon("taken in the other", || has(told + 5));
    assert!(profile::drop_now());
    assert!(has(place) && !has(told + 5));
    assert!(profile::add("trzecia") && !has(told + 5));
    assert!(profile::drop_now());

    // And it goes, to the Recycle Bin: the card is without it at once.
    more::at_once(more::Act::DropPhoto, place);
    soon("deleted", || !has(place));
    assert_eq!(map::photos_of(place), &d.places[place].photos[..]);
    assert!(!more::acts(place).contains(&more::Act::DropPhoto));
    save(&dir, "karta-bez");
    board().close();
    let _ = std::fs::remove_dir_all(&data);
}
