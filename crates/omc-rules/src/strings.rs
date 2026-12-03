//! The game's message table, ported from OpenMTM2 `src/game/strings.js` (the TRI Message System, `.LOC`,
//! MONSTER_EXE_ANALYSIS.md 17). Every on-screen string is looked up by its English text, the tag; a loaded `.LOC`
//! swaps some for other wording, and `<<1>>`, `<<2>>` stand for arguments. A tag may start with a context in
//! brackets, `[lap count]Lap:`, left out when there is no table entry.
//!
//! The app's own languages (`src/app/strings-store.js` `languageTable`, `loadStrings`): OpenMTM2's
//! `assets/lang/<id>.json` tables, `[{ tag, text }]`, are built into the binary; English needs none.

use std::collections::HashMap;
use std::sync::Arc;

/// A message table (`createStrings`).
#[derive(Debug, Clone, Default)]
pub struct Strings {
    table: HashMap<String, String>,
}

impl Strings {
    /// From `(tag, text)` pairs (OpenPhotex `parse_loc`): the first of a tag wins.
    pub fn new<I: IntoIterator<Item = (String, String)>>(messages: I) -> Strings {
        let mut table = HashMap::new();
        for (tag, text) in messages {
            table.entry(tag).or_insert(text);
        }
        Strings { table }
    }

    /// The tag's text with `args` in its `<<n>>` slots.
    pub fn t(&self, tag: &str, args: &[&str]) -> String {
        let mut text = match self.table.get(tag) {
            Some(t) => t.clone(),
            None => strip_context(tag).to_string(),
        };
        for (i, a) in args.iter().enumerate() {
            text = text.replace(&format!("<<{}>>", i + 1), a);
        }
        text
    }

    /// The table's text for the tag, if it has one.
    pub fn get(&self, tag: &str) -> Option<&str> {
        self.table.get(tag).map(String::as_str)
    }

    /// The tag alone.
    pub fn tr(&self, tag: &str) -> String {
        self.t(tag, &[])
    }
}

fn strip_context(tag: &str) -> &str {
    if tag.starts_with('[') {
        if let Some(end) = tag.find(']') {
            return &tag[end + 1..];
        }
    }
    tag
}

/// A message the race screen shows as it begins (the track build's `{ text, args }` notices, race.js `say`): its tag,
/// and arguments that are plain text or tags of their own.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    pub args: Vec<NoticeArg>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NoticeArg {
    Text(String),
    Tag(String),
}

impl Notice {
    /// A notice with no arguments.
    pub fn plain(text: impl Into<String>) -> Notice {
        Notice { text: text.into(), args: Vec::new() }
    }

    /// A notice whose arguments are plain text.
    pub fn with(text: impl Into<String>, args: &[String]) -> Notice {
        Notice { text: text.into(), args: args.iter().cloned().map(NoticeArg::Text).collect() }
    }

    /// The notice in `strings`' wording (an argument that is a tag is looked up too).
    pub fn say(&self, strings: &Strings) -> String {
        let args: Vec<String> = self.args.iter().map(|a| match a {
            NoticeArg::Text(t) => t.clone(),
            NoticeArg::Tag(t) => strings.tr(t),
        }).collect();
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        strings.t(&self.text, &refs)
    }

    /// The notice in English (logs, tests).
    pub fn english(&self) -> String {
        self.say(&Strings::default())
    }
}

/// `<<n>>` filled without a table.
pub fn fill(tag: &str, args: &[&str]) -> String {
    Strings::default().t(tag, args)
}

/// The app's table for a language (`languageTable`): `(tag, text)` pairs, empty for English or an unknown language.
pub fn language_table(id: &str) -> Vec<(String, String)> {
    #[derive(serde::Deserialize)]
    struct Row {
        tag: String,
        text: String,
    }
    let json = match id {
        "es" => include_str!("../assets/lang/es.json"),
        _ => return Vec::new(),
    };
    serde_json::from_str::<Vec<Row>>(json).map(|rows| rows.into_iter().map(|r| (r.tag, r.text)).collect()).unwrap_or_default()
}

/// The message table in use (`loadStrings`): the install's `.LOC` wording first, then the language's table (the first
/// entry for a tag wins).
pub fn load_strings(language: &str, wording: Vec<(String, String)>) -> Strings {
    Strings::new(wording.into_iter().chain(language_table(language)))
}

/// The table in force and what it was made from (`strings-store.js`, `context.t`): made again as soon as the
/// language or the `.LOC` wording changes (options-panel.js `use`: `loadStrings` then the screen redrawn), so every
/// screen, panel and HUD reads the new one from its next frame, no restart. `generation` counts the tables made, for
/// what keeps a copy (a screen made with the old one) to know it is stale.
#[derive(Debug, Clone, Default)]
pub struct StringsStore {
    table: Arc<Strings>,
    made_for: Option<(String, String)>,
    generation: u64,
}

impl StringsStore {
    pub fn new() -> StringsStore {
        StringsStore::default()
    }

    /// The table in use.
    pub fn current(&self) -> Arc<Strings> {
        Arc::clone(&self.table)
    }

    /// How many times the table was made (0: never).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The table for `language` and the `.LOC` at `wording` (empty: none): made again when either differs from what the
    /// one in force was made for. `read` gives a `.LOC`'s messages. True when a new table was made.
    pub fn sync(&mut self, language: &str, wording: &str, read: impl FnOnce(&str) -> Vec<(String, String)>) -> bool {
        let key = (language.to_string(), wording.to_string());
        if self.made_for.as_ref() == Some(&key) {
            return false;
        }
        let messages = if wording.is_empty() { Vec::new() } else { read(wording) };
        self.table = Arc::new(load_strings(language, messages));
        self.made_for = Some(key);
        self.generation += 1;
        true
    }

    /// The archives changed (pod-refresh.js `loadStrings`): the `.LOC` is read again on the next `sync`.
    pub fn invalidate(&mut self) {
        self.made_for = None;
    }
}

/// `locName`: a readable name for a `.LOC` file in the install.
pub fn loc_name(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = if file.to_lowercase().ends_with(".loc") { &file[..file.len() - 4] } else { file };
    match stem.to_uppercase().as_str() {
        "MTM2-FUN" => "Fun".into(),
        "MTM2-PIG" => "Pig Latin".into(),
        "MTM2" => "English".into(),
        _ => stem.to_string(),
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/strings.test.mjs.
    use super::*;

    #[test]
    fn tags_tables_and_arguments() {
        let plain = Strings::default();
        assert_eq!(plain.tr("Lap:"), "Lap:");
        assert_eq!(plain.t("<<1>> says \"<<2>>\"", &["Mark", "hi"]), "Mark says \"hi\"");
        assert_eq!(plain.tr("[lap count]Lap:"), "Lap:");
        let t = Strings::new([("Lap:".to_string(), "Aplay:".to_string()), ("Lap:".to_string(), "later duplicates lose".to_string())]);
        assert_eq!(t.tr("Lap:"), "Aplay:");
        assert_eq!(t.tr("Best:"), "Best:");
    }

    #[test]
    fn the_spanish_table_is_built_in_and_the_wording_comes_first() {
        let es = load_strings("es", Vec::new());
        assert_eq!(es.tr("Language"), "Idioma");
        assert!(language_table("en").is_empty());
        let worded = load_strings("es", vec![("Language".into(), "Lingo".into())]);
        assert_eq!(worded.tr("Language"), "Lingo");
    }

    #[test]
    fn a_language_change_takes_effect_at_once() {
        let mut store = StringsStore::new();
        assert!(store.sync("en", "", |_| Vec::new()));
        let before = store.current();
        assert_eq!(before.tr("Language"), "Language");
        // The same language and wording: nothing is made again.
        assert!(!store.sync("en", "", |_| panic!("not read")));
        assert_eq!(store.generation(), 1);
        // Spanish chosen: the next lookup is Spanish, with no restart.
        assert!(store.sync("es", "", |_| Vec::new()));
        assert_eq!(store.current().tr("Language"), "Idioma");
        assert_eq!(store.current().tr("Driver Check-in"), "Registro de conductor");
        assert_eq!(store.generation(), 2);
        // The copy taken before stays English: holders compare the generation.
        assert_eq!(before.tr("Language"), "Language");
        // A .LOC picked: read, and its wording first.
        assert!(store.sync("es", "UI\\MTM2-PIG.LOC", |p| vec![(p.to_string(), "x".into()), ("Language".into(), "Anguagelay".into())]));
        assert_eq!(store.current().tr("Language"), "Anguagelay");
        // Back to English, and the archives changed: made again.
        assert!(store.sync("en", "", |_| Vec::new()));
        assert_eq!(store.current().tr("Language"), "Language");
        store.invalidate();
        assert!(store.sync("en", "", |_| Vec::new()));
    }

    #[test]
    fn loc_names() {
        assert_eq!(loc_name("UI\\MTM2-PIG.LOC"), "Pig Latin");
        assert_eq!(loc_name("UI/mtm2-fun.loc"), "Fun");
        assert_eq!(loc_name("UI\\SPANISH.LOC"), "SPANISH");
    }
}
