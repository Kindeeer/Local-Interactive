//! Languages from files: the user writes a template with every English text
//! (the gear's row), translates what they like in it, and the mod has that
//! language from then on. What is missing or cannot be used stays English.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use super::{
    BUILT_IN, EN, Lang, UNIX_EPOCH, Words, carry, checklist, decode, host, local_offset, map,
    stamp, store, write_whole,
};

/// Such a file is called this, its code and ".txt".
const PREFIX: &str = "local-interactive-language-";
/// The template's code: that is no language yet.
const TEMPLATE: &str = "template";
const ABOUT: &str = "\
; Local-Interactive: a template for a translation.
; 1. Save it under another name: local-interactive-language-<yours>.txt, e.g.
;    local-interactive-language-czech.txt, in the mod's folder, as UTF-8.
; 2. Write the language's own name after \"name=\" below.
; 3. Change the texts after \"=\", not what is before it. \"|\" parts a name from the
;    sentence about it; \"{}\" is a number or a name the mod puts there: keep both.
; 4. Start the game again and choose the language in the mod's settings.
; What you leave out stays in English: you can translate as little as you like.
; Mind that all of the mod's texts are here, also about what the game hides.
";
/// A file larger than this is none of ours; so many of them at the most.
const LARGEST: u64 = 8 * 1024 * 1024;
const MOST: usize = 50;
/// So many lines that cannot be used are told of, each.
const TOLD: usize = 20;

type Texts = HashMap<&'static str, (&'static str, &'static str)>;

/// One of them, as read as the game started.
pub(crate) struct Own {
    pub(crate) code: &'static str,
    pub(crate) name: &'static str,
    pub(super) words: Words,
    /// "{} achievements credited!" and "{} more locked, not named".
    pub(crate) credited: &'static str,
    pub(crate) unnamed: &'static str,
    texts: Texts,
    names: Texts,
    achievements: String,
}

const CREDITED: &str = "{} achievements credited!";
const UNNAMED: &str = "{} more locked, not named";

/// Those there are.
pub(crate) fn all() -> &'static [Own] {
    static READ: OnceLock<Vec<Own>> = OnceLock::new();
    READ.get_or_init(|| {
        let mut files: Vec<(String, PathBuf)> = (carry::folder())
            .and_then(|d| std::fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((code_in(&e.file_name().into_string().ok()?)?, e.path())))
            .collect();
        files.sort();
        files.truncate(MOST);
        (files.into_iter())
            .filter_map(|(code, path)| {
                let fits = std::fs::metadata(&path).ok()?.len() <= LARGEST;
                let text = decode(&std::fs::read(&path).ok().filter(|_| fits)?);
                let (own, bad) = read(&code, &text);
                for line in bad.iter().take(TOLD) {
                    tracing::warn!(code, line, "a line of the translation cannot be used");
                }
                let lines = own.texts.len() + own.names.len();
                tracing::info!(code, lines, bad = bad.len(), "a language from a file");
                Some(own)
            })
            .collect()
    })
}

pub(crate) fn of(at: u8) -> Option<&'static Own> {
    all().get(usize::from(at))
}

/// The languages of the files.
pub(crate) fn langs() -> impl Iterator<Item = Lang> {
    (0..all().len()).map(|i| Lang::File(i as u8))
}

/// The code in a file's name.
fn code_in(name: &str) -> Option<String> {
    let code = name.to_lowercase();
    let code = code.strip_prefix(PREFIX)?.strip_suffix(".txt")?.trim();
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ');
    let ours = !code.is_empty() && code.chars().all(plain) && !code.starts_with(TEMPLATE);
    ours.then(|| code.to_owned())
}

/// How the settings' file names it.
pub(crate) fn setting(code: &str) -> String {
    format!("file:{code}")
}

pub(crate) fn named(value: &str) -> Option<Lang> {
    let code = value.trim().to_lowercase();
    let code = code.strip_prefix("file:")?.trim();
    let at = all().iter().position(|l| l.code == code)?;
    Some(Lang::File(at as u8))
}

fn parted(text: &str) -> (&str, &str) {
    text.split_once('|').unwrap_or((text, ""))
}

/// Whether `new` can stand for the English `was`.
fn stands(was: &str, new: &str) -> bool {
    !new.trim().is_empty()
        && new.matches("{}").count() == was.matches("{}").count()
        && !new.chars().any(char::is_control)
}

/// The language of a file's text, and its lines that cannot be used.
fn read(code: &str, text: &str) -> (Own, Vec<String>) {
    let mut own = Own {
        code: code.to_owned().leak(),
        name: "",
        words: EN,
        credited: CREDITED,
        unnamed: UNNAMED,
        texts: Texts::new(),
        names: Texts::new(),
        achievements: String::new(),
    };
    let mut bad = Vec::new();
    let mut had: HashMap<u32, String> = HashMap::new();
    let english = |lines: Vec<(String, String)>| lines.into_iter().collect::<HashMap<_, _>>();
    for (part, text) in store::parts(text.trim_start_matches('\u{FEFF}')) {
        let was = match part.as_str() {
            "texts" => english(texts()),
            "map" => english(names()),
            "achievements" => english(achievements()),
            _ => HashMap::new(),
        };
        let mut said: HashMap<String, &'static str> = HashMap::new();
        for line in text.lines() {
            let t = line.trim_end();
            if t.trim().is_empty() || t.starts_with([';', '#']) {
                continue;
            }
            let Some((key, new)) = t.split_once('=') else {
                bad.push(t.to_owned());
                continue;
            };
            let key = key.trim();
            if part == "language" {
                if key == "name" && stands("", new) {
                    own.name = new.trim().to_owned().leak();
                }
                continue;
            }
            if part == "words" {
                said.insert(key.to_owned(), new.to_owned().leak());
                continue;
            }
            let Some(old) = was.get(key) else {
                bad.push(t.to_owned());
                continue;
            };
            if part == "achievements" {
                let mut fields = new.split('|').map(str::trim);
                let both = [fields.next(), fields.next()].map(Option::unwrap_or_default);
                match key.parse() {
                    Ok(id) if both.iter().all(|t| stands("", t)) && fields.next().is_none() => {
                        had.insert(id, both.join(" | "));
                    }
                    _ => bad.push(t.to_owned()),
                }
                continue;
            }
            let (old, new) = (parted(old), parted(new));
            // (Of the two one may be left out.)
            let take = |old: &str, new: &str| match new {
                _ if stands(old, new) => Some(new.to_owned().leak() as &'static str),
                _ => new.trim().is_empty().then_some(""),
            };
            match (take(old.0, new.0), take(old.1, new.1)) {
                (Some(name), Some(about)) if !(name.is_empty() && about.is_empty()) => {
                    let to = if part == "texts" {
                        &mut own.texts
                    } else {
                        &mut own.names
                    };
                    to.insert(key.to_owned().leak(), (name, about));
                }
                _ => bad.push(t.to_owned()),
            }
        }
        let mut one = |key: &str, to: &mut &'static str| {
            if let Some(new) = said.remove(key) {
                if stands(to, new) {
                    *to = new;
                } else {
                    bad.push(format!("{key}={new}"));
                }
            }
        };
        each_word(&mut own.words, &mut one);
        one("credited", &mut own.credited);
        one("unnamed", &mut own.unnamed);
        bad.extend(said.into_iter().map(|(key, new)| format!("{key}={new}")));
    }
    if own.name.is_empty() {
        own.name = own.code;
    }
    own.achievements = with_names(&had);
    (own, bad)
}

/// The English achievements, those of `had` with other names.
fn with_names(had: &HashMap<u32, String>) -> String {
    let lines = built_in().lines().map(|line| {
        let mut parts = line.splitn(2, '=');
        let id = parts.next().and_then(|id| id.trim().parse::<u32>().ok());
        let new = id.and_then(|id| had.get(&id));
        match (new, parts.next()) {
            (Some(new), Some(old)) => {
                let rest: String = old.split('|').skip(2).map(|f| format!("|{f}")).collect();
                format!("{}={new} {rest}\n", id.unwrap_or_default())
            }
            _ => format!("{line}\n"),
        }
    });
    lines.collect()
}

fn built_in() -> &'static str {
    let title = host().title_id();
    (BUILT_IN.iter())
        .find(|(id, lang, _)| *id == title && *lang == Lang::En)
        .map_or("", |b| b.2)
}

impl Own {
    pub(crate) fn text(&self, key: &str) -> Option<(&'static str, &'static str)> {
        self.texts.get(key).copied()
    }

    pub(crate) fn place(&self, key: &str) -> Option<(&'static str, &'static str)> {
        self.names.get(key).copied()
    }

    /// Its list of the title's achievements, whole.
    pub(crate) fn achievements(&self) -> &str {
        &self.achievements
    }
}

// ------------------------------------------------------------ the template

type Lines = Vec<(String, String)>;

fn split(text: &str) -> Lines {
    (text.lines())
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.trim_end().split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn texts() -> Lines {
    split(checklist::english())
}

/// Those of the places and of the rest on the map: what is used of them.
fn names() -> Lines {
    let mut out = map::english_told();
    let had: std::collections::HashSet<String> = out.iter().map(|l| l.0.clone()).collect();
    let used = |key: &str| key.contains('.') || map::place_of(key).is_some();
    let rest = split(map::english()).into_iter();
    out.extend(rest.filter(|(k, _)| used(k) && !had.contains(k)));
    out
}

fn achievements() -> Lines {
    let lines = split(built_in()).into_iter();
    lines
        .map(|(id, text)| {
            let both: Vec<&str> = text.split('|').take(2).map(str::trim).collect();
            (id.trim().to_owned(), both.join(" | "))
        })
        .collect()
}

fn words() -> Lines {
    let mut out = Lines::new();
    let mut english = EN;
    each_word(&mut english, &mut |key, text| {
        out.push((key.to_owned(), (*text).to_owned()));
    });
    out.push(("credited".to_owned(), CREDITED.to_owned()));
    out.push(("unnamed".to_owned(), UNNAMED.to_owned()));
    out
}

fn template() -> String {
    let part = |name: &str, lines: Lines| {
        let lines = lines.into_iter().map(|(k, v)| format!("{k}={v}\n"));
        (name.to_owned(), lines.collect::<String>())
    };
    let name = vec![("name".to_owned(), "English".to_owned())];
    let parts = [
        part("language", name),
        part("words", words()),
        part("texts", texts()),
        part("achievements", achievements()),
        part("map", names()),
    ];
    store::whole(ABOUT, &parts)
}

/// When the template there is was written (local time read as UTC), if any.
pub(crate) fn written() -> Option<u64> {
    let path = carry::folder()?.join(format!("{PREFIX}{TEMPLATE}.txt"));
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    let at = at.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(at.saturating_add_signed(local_offset()))
}

/// Writes it; whether it is there. (One that was worked on already stays.)
pub(crate) fn write() -> bool {
    let Some(folder) = carry::folder() else {
        return false;
    };
    let new = template();
    let mut path = folder.join(format!("{PREFIX}{TEMPLATE}.txt"));
    if std::fs::read(&path).is_ok_and(|old| decode(&old) != new) {
        path = folder.join(format!("{PREFIX}{TEMPLATE}-{}.txt", stamp(0)));
    }
    match write_whole(&path, &new) {
        Ok(()) => {
            tracing::info!(to = %path.display(), "a translation's template written");
            true
        }
        Err(e) => {
            tracing::warn!(to = %path.display(), "a translation's template not written: {e}");
            false
        }
    }
}

/// Goes through every word there is, by name (those in a row by their number
/// too).
fn each_word(w: &mut Words, each: &mut dyn FnMut(&str, &mut &'static str)) {
    let Words {
        unlocked,
        page,
        unlocked_on,
        unlocked_section,
        locked_section,
        hidden_section,
        hidden_count,
        hidden_detail,
        masked_name,
        masked_detail,
        expand,
        show,
        collapse,
        conceal,
        pad,
        see_all,
        choose,
        page_jump,
        section_jump,
        close,
        points,
        kept,
        nothing,
        filters,
        find,
        type_key,
        space,
        done,
        platinum,
        grades,
        search_pad,
        type_hint,
        cursor,
        symbols,
        accents,
        caps,
        backspace,
        clear,
        no_match,
        quote,
        months,
        settings,
        set_key,
        set_key_detail,
        set_pad,
        set_position,
        set_position_detail,
        set_sound,
        set_sound_detail,
        set_lang,
        set_lang_detail,
        lang_game,
        custom,
        custom_title,
        edit,
        set_layout,
        set_layout_detail,
        set_accent,
        set_accent_detail,
        set_background,
        set_background_detail,
        set_effect,
        set_effect_detail,
        effects,
        set_list_look,
        set_list_look_detail,
        yes,
        no,
        default,
        set_backup,
        set_backup_detail,
        set_restore,
        set_restore_detail,
        backup_none,
        backed_up,
        press_again,
        restored,
        copies,
        set_seconds,
        set_seconds_detail,
        secs,
        set_theme,
        set_theme_detail,
        themes,
        off,
        positions,
        press_key,
        hold_pad,
        pad_cancel,
        key_taken,
        change,
        back,
        cancel,
    } = w;
    for (key, word) in [
        ("unlocked", unlocked),
        ("page", page),
        ("unlocked_on", unlocked_on),
        ("unlocked_section", unlocked_section),
        ("locked_section", locked_section),
        ("hidden_section", hidden_section),
        ("hidden_count", hidden_count),
        ("hidden_detail", hidden_detail),
        ("masked_name", masked_name),
        ("masked_detail", masked_detail),
        ("expand", expand),
        ("show", show),
        ("collapse", collapse),
        ("conceal", conceal),
        ("pad", pad),
        ("see_all", see_all),
        ("choose", choose),
        ("page_jump", page_jump),
        ("section_jump", section_jump),
        ("close", close),
        ("points", points),
        ("kept", kept),
        ("nothing", nothing),
        ("find", find),
        ("type_key", type_key),
        ("space", space),
        ("done", done),
        ("platinum", platinum),
        ("search_pad", search_pad),
        ("type_hint", type_hint),
        ("cursor", cursor),
        ("symbols", symbols),
        ("accents", accents),
        ("caps", caps),
        ("backspace", backspace),
        ("clear", clear),
        ("no_match", no_match),
        ("settings", settings),
        ("set_key", set_key),
        ("set_key_detail", set_key_detail),
        ("set_pad", set_pad),
        ("set_position", set_position),
        ("set_position_detail", set_position_detail),
        ("set_sound", set_sound),
        ("set_sound_detail", set_sound_detail),
        ("set_lang", set_lang),
        ("set_lang_detail", set_lang_detail),
        ("lang_game", lang_game),
        ("custom", custom),
        ("custom_title", custom_title),
        ("edit", edit),
        ("set_layout", set_layout),
        ("set_layout_detail", set_layout_detail),
        ("set_accent", set_accent),
        ("set_accent_detail", set_accent_detail),
        ("set_background", set_background),
        ("set_background_detail", set_background_detail),
        ("set_effect", set_effect),
        ("set_effect_detail", set_effect_detail),
        ("set_list_look", set_list_look),
        ("set_list_look_detail", set_list_look_detail),
        ("yes", yes),
        ("no", no),
        ("default", default),
        ("set_backup", set_backup),
        ("set_backup_detail", set_backup_detail),
        ("set_restore", set_restore),
        ("set_restore_detail", set_restore_detail),
        ("backup_none", backup_none),
        ("backed_up", backed_up),
        ("press_again", press_again),
        ("restored", restored),
        ("copies", copies),
        ("set_seconds", set_seconds),
        ("set_seconds_detail", set_seconds_detail),
        ("secs", secs),
        ("set_theme", set_theme),
        ("set_theme_detail", set_theme_detail),
        ("off", off),
        ("press_key", press_key),
        ("hold_pad", hold_pad),
        ("pad_cancel", pad_cancel),
        ("key_taken", key_taken),
        ("change", change),
        ("back", back),
        ("cancel", cancel),
    ] {
        each(key, word);
    }
    let rows: [(&str, &mut [&'static str]); 7] = [
        ("filters", &mut filters[..]),
        ("grades", &mut grades[..]),
        ("quote", &mut quote[..]),
        ("months", &mut months[..]),
        ("effects", &mut effects[..]),
        ("themes", &mut themes[..]),
        ("positions", &mut positions[..]),
    ];
    for (key, row) in rows {
        for (i, word) in row.iter_mut().enumerate() {
            each(&format!("{key}.{}", i + 1), word);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_is_the_english_one() {
        let text = template();
        let (own, bad) = read("x", &text);
        assert!(bad.is_empty(), "{:?}", &bad[..bad.len().min(9)]);
        assert_eq!(own.name, "English");
        assert_eq!(own.texts.len(), texts().len());
        assert_eq!(own.names.len(), names().len());
        assert!(own.names.len() > 7_000, "{}", own.names.len());
        for (key, _) in texts() {
            assert_eq!(
                own.text(&key),
                Some(checklist::text(Lang::En, &key)),
                "{key}"
            );
        }
        let words = |w: &mut Words| {
            let mut all = Vec::new();
            each_word(w, &mut |k, t| all.push((k.to_owned(), *t)));
            all
        };
        let (mut a, mut b) = (own.words, EN);
        assert_eq!(words(&mut a), words(&mut b));
    }

    #[test]
    fn what_cannot_be_used_stays_english() {
        let places = names();
        let (key, _) = places
            .iter()
            .find(|(k, v)| !k.contains('.') && v.contains('|'))
            .unwrap();
        let text = format!(
            "\u{FEFF}[[language]]\r\nname= Česky \r\n[[words]]\r\nclose=zavřít\r\nfilters.2=\r\n\
             grades.1=Bronz\r\nnobody=x\r\ncredited=Získáno {{}} úspěchů!\r\nunnamed=dalších\r\n\
             [[texts]]\r\n; a remark\r\n@map_tab=Mapa\r\n@search_circle=Kruh|\r\n@chapter=Kapitola\r\n\
             @nothing_like_it=x\r\nwithout a sign\r\n[[map]]\r\n{key}=Místo\r\n"
        );
        let (own, mut bad) = read("cs", &text);
        bad.sort();
        let wrong = [
            "@chapter=Kapitola",
            "@nothing_like_it=x",
            "filters.2=",
            "nobody=x",
            "unnamed=dalších",
            "without a sign",
        ];
        assert_eq!(bad, wrong);
        assert_eq!((own.name, own.words.close), ("Česky", "zavřít"));
        assert_eq!(
            (own.words.filters[1], own.words.back),
            (EN.filters[1], EN.back)
        );
        assert_eq!(own.words.grades[0], "Bronz");
        assert_eq!(
            (own.credited, own.unnamed),
            ("Získáno {} úspěchů!", UNNAMED)
        );
        assert_eq!(own.text("@map_tab"), Some(("Mapa", "")));
        assert_eq!(own.text("@search_circle"), Some(("Kruh", "")));
        assert_eq!(own.text("@chapter"), None);
        assert_eq!(own.place(key), Some(("Místo", "")));
        // (Nothing at all is a language too: English under its own name.)
        assert_eq!(read("x", "").0.name, "x");
    }

    #[test]
    fn a_files_name_has_its_code() {
        let code = |n: &str| code_in(n);
        assert_eq!(
            code("local-interactive-language-Czech.txt").as_deref(),
            Some("czech")
        );
        for not in [
            "local-interactive-language-template.txt",
            "local-interactive-language-template-20261229-101500.txt",
            "local-interactive-language-.txt",
            "local-interactive-export-20261229-101500.txt",
            "local-interactive-language-a.b.txt",
        ] {
            assert_eq!(code(not), None, "{not}");
        }
    }
}
