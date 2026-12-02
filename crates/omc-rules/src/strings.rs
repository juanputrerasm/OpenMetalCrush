//! The game's message table, ported from OpenMTM2 `src/game/strings.js` (the TRI Message System, `.LOC`,
//! MONSTER_EXE_ANALYSIS.md 17). Every on-screen string is looked up by its English text, the tag; a loaded `.LOC`
//! swaps some for other wording, and `<<1>>`, `<<2>>` stand for arguments. A tag may start with a context in
//! brackets, `[lap count]Lap:`, left out when there is no table entry.
//!
//! The app's own languages (`src/app/strings-store.js` `languageTable`, `loadStrings`): OpenMTM2's
//! `assets/lang/<id>.json` tables, `[{ tag, text }]`, are built into the binary; English needs none.

use std::collections::HashMap;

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
    fn loc_names() {
        assert_eq!(loc_name("UI\\MTM2-PIG.LOC"), "Pig Latin");
        assert_eq!(loc_name("UI/mtm2-fun.loc"), "Fun");
        assert_eq!(loc_name("UI\\SPANISH.LOC"), "SPANISH");
    }
}
