//! Imported extensions' manifests (OpenMTM2 `src/game/extensions/format.js`; the format itself is openmtm2.github.io
//! `proposals/extension-format.md`). Pure: what an `EXT.JSON` says, whether it can be used here, and the settings its
//! code is given. A problem is a `Notice`, worded in the player's language when it is shown.

use crate::extension_settings::{json_number, ExtKind, ExtSetting};
use crate::strings::Notice;
use serde_json::{Map, Value};
use std::cmp::Ordering;

/// The format and API versions read here, and this game's name in a manifest's `games`.
pub const EXTENSION_FORMAT: f64 = 1.0;
pub const EXTENSION_API: f64 = 2.0;
pub const THIS_GAME: &str = "openmetalcrush";
pub const GAME_NAMES: &[(&str, &str)] = &[("openmtm2", "OpenMTM2"), ("openmetalcrush", "OpenMetalCrush")];
pub const EXTENSION_PHYSICS: &[&str] = &["mtm1", "mtm2", "omtm2", "cp4", "evo1", "evo2", "cpr"];
/// The built-in modes' ids and Loose Wheels': an imported extension cannot take one.
pub const RESERVED_IDS: &[&str] = &["hockey", "soccer", "tag", "cops-robbers", "race-rumble", "combat", "deathmatch", "freestyle", "time-attack", "tiny", "loose-wheels"];
/// The MTM physics numbers `rules` may change, each with its range (OpenPhotex `Mtm2Rules`).
pub const RULE_RANGES: &[(&str, f64, f64)] = &[("airPitchControl", 0.0, 10.0), ("airRotationDamping", 0.0, 5.0), ("groundYawDamping", 0.0, 5.0)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mode,
    Mutator,
}

/// Whose trucks an extension changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Affects {
    Player,
    Computers,
    #[default]
    All,
}

/// Presentation only: all choices retain the same validated string value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectPresentation { Dropdown, List, Radio }

#[derive(Debug, Clone, PartialEq)]
pub enum SettingKind {
    Number { min: f64, max: f64, step: Option<f64>, default: f64, slider: bool },
    Boolean { default: bool, enabled_by: Option<String> },
    Select { options: Vec<(String, String)>, default: String, presentation: SelectPresentation },
    Key { default: String },
}

/// One of the settings an extension declares, as the Extension Manager draws it (a built-in mode's too).
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub key: String,
    pub label: String,
    pub suffix: Option<String>,
    /// Each truck may have a value of its own.
    pub per_truck: bool,
    pub kind: SettingKind,
}

impl From<&ExtSetting> for Setting {
    fn from(s: &ExtSetting) -> Setting {
        let kind = match s.kind {
            ExtKind::Number { min, max, step, default } => SettingKind::Number { min, max, step, default, slider: false },
            ExtKind::Boolean { default, enabled_by } => SettingKind::Boolean { default, enabled_by: enabled_by.map(Into::into) },
            ExtKind::Select { options, default } => SettingKind::Select { options: options.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect(), default: default.into(), presentation: SelectPresentation::Dropdown },
        };
        Setting { key: s.key.into(), label: s.label.into(), suffix: s.suffix.map(Into::into), per_truck: false, kind }
    }
}

impl Setting {
    /// A typed number brought into the range and step, or the default.
    pub fn number(&self, raw: Option<f64>) -> f64 {
        let SettingKind::Number { min, max, step, default, .. } = self.kind else { return 0.0 };
        let Some(v) = raw.filter(|v| v.is_finite()) else { return default };
        let v = match step {
            // Four places, as OpenMTM2's `toFixed(4)`.
            Some(step) => format!("{:.4}", (v / step + 0.5).floor() * step).parse().unwrap_or(default),
            None => v.trunc(),
        };
        f64::max(min, f64::min(max, v))
    }

    fn enabled_by(&self) -> Option<&str> {
        match &self.kind {
            SettingKind::Boolean { enabled_by, .. } => enabled_by.as_deref(),
            _ => None,
        }
    }
}

/// The trucks a track's own grid holds, and the most `maxTrucks` may ask for.
pub const GRID_TRUCKS: usize = 8;
pub const MOST_TRUCKS: usize = 32;
/// The most sounds an extension may have.
pub const MOST_SOUNDS: usize = 8;

/// The versions of one game an extension works in, both ends included.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Versions {
    pub min: Option<String>,
    pub max: Option<String>,
}

/// An `EXT.JSON`, whole and in its ranges.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportedManifest {
    pub api: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    /// None when the manifest is not one this version reads whole.
    pub kind: Option<Kind>,
    /// By game; None when its author gave no versions.
    pub games: Option<Vec<(String, Versions)>>,
    /// The physics models it runs under; None for all.
    pub physics: Option<Vec<String>>,
    pub affects: Affects,
    pub conflicts: Vec<String>,
    /// The most trucks a race may have with it; `GRID_TRUCKS` unless its author gives more.
    pub max_trucks: usize,
    /// The physics numbers it changes (`RULE_RANGES`).
    pub rules: Vec<(&'static str, f64)>,
    /// Its sounds: the name its code asks for and the WAV file of its folder.
    pub sounds: Vec<(String, String)>,
    pub settings: Vec<Setting>,
}

impl ImportedManifest {
    pub fn versions(&self, game: &str) -> Option<&Versions> {
        self.games.as_ref()?.iter().find(|(g, _)| g == game).map(|(_, v)| v)
    }
}

/// The archive an installed extension came from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExtensionPod {
    pub key: String,
    pub name: String,
    pub removable: bool,
}

/// One extension folder of the mounted archives (omc-assets `extension_store`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InstalledExtension {
    pub id: Option<String>,
    pub folder: String,
    pub manifest: Option<ImportedManifest>,
    pub problem: Option<Notice>,
    /// The archive whose copy of the same id is used instead.
    pub hidden_by: Option<String>,
    pub has_code: bool,
    /// Its LANG.JSON's text.
    pub words: Option<String>,
    pub pod: ExtensionPod,
    /// How many of the archive's files are not its own.
    pub other_files: usize,
}

fn wrong(key: impl Into<String>) -> Notice {
    Notice::with("Its EXT.JSON is not right: <<1>>.", &[key.into()])
}

pub fn is_id(v: &str) -> bool {
    (1..=24).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_key(v: &str) -> bool {
    v.starts_with(|c: char| c.is_ascii_alphabetic()) && v.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The three numbers of a version, or None when it is not one.
fn version_numbers(v: &str) -> Option<[u32; 3]> {
    let parts: Vec<&str> = v.split('.').collect();
    let [a, b, c] = parts[..] else { return None };
    let number = |p: &str| if (1..=6).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) { p.parse().ok() } else { None };
    Some([number(a)?, number(b)?, number(c)?])
}

fn text(v: Option<&Value>, key: &str, most: usize) -> Result<String, Notice> {
    match v.and_then(Value::as_str) {
        Some(s) if !s.trim().is_empty() && s.chars().count() <= most => Ok(s.trim().to_string()),
        _ => Err(wrong(key)),
    }
}

/// Single physical keys an imported extension may bind. Empty means unassigned.
pub fn extension_key_choices() -> Vec<String> {
    std::iter::once(String::new())
        .chain(["Space", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Insert", "Delete", "Home", "End",
            "PageUp", "PageDown", "Minus", "Equal", "BracketLeft", "BracketRight", "Comma", "Period", "Slash", "Semicolon", "Quote"]
            .into_iter().map(str::to_string))
        .chain(('A'..='Z').map(|c| format!("Key{c}")))
        .chain(('0'..='9').map(|c| format!("Digit{c}")))
        .collect()
}

pub fn extension_key_valid(code: &str) -> bool {
    code.is_empty() || ["Space", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Insert", "Delete", "Home", "End",
        "PageUp", "PageDown", "Minus", "Equal", "BracketLeft", "BracketRight", "Comma", "Period", "Slash", "Semicolon", "Quote"].contains(&code)
    || code.strip_prefix("Key").is_some_and(|v| v.len() == 1 && v.as_bytes()[0].is_ascii_uppercase())
    || code.strip_prefix("Digit").is_some_and(|v| v.len() == 1 && v.as_bytes()[0].is_ascii_digit())
}

/// All existing base-game actions using the physical key, including Shift chords.
pub fn extension_key_conflicts(settings: &crate::settings::Settings, code: &str) -> Vec<&'static str> {
    if code.is_empty() { return Vec::new(); }
    let bindings = crate::input::bindings::merge_bindings(Some(&settings.bindings));
    crate::input::bindings::ACTIONS.iter()
        .filter(|a| bindings.keys(a.id).iter().any(|k| k == code || k.strip_prefix("Shift+") == Some(code)))
        .map(|a| a.label).collect()
}

/// A default never steals an already assigned key. A deliberately selected value remains explicit.
pub fn safe_extension_key_defaults(specs: &[Setting], stored: Option<&Value>, settings: &crate::settings::Settings, values: &mut Map<String, Value>) {
    for spec in specs {
        if let SettingKind::Key { .. } = &spec.kind {
            let explicit = stored.and_then(|s| s.get(&spec.key)).and_then(Value::as_str).is_some_and(extension_key_valid);
            if !explicit && values.get(&spec.key).and_then(Value::as_str).is_some_and(|code| !extension_key_conflicts(settings, code).is_empty()) {
                values.insert(spec.key.clone(), Value::String(String::new()));
            }
        }
    }
}

fn read_setting(raw: &Value, i: usize) -> Result<Setting, Notice> {
    let at = |key: &str| format!("settings[{i}].{key}");
    let raw = raw.as_object().ok_or_else(|| wrong(at("key")))?;
    let key = raw.get("key").and_then(Value::as_str).filter(|k| is_key(k)).ok_or_else(|| wrong(at("key")))?;
    let label = text(raw.get("label"), &at("label"), 80)?;
    let number = |key: &str| raw.get(key).and_then(Value::as_f64);
    let mut suffix = None;
    let kind = match raw.get("type").and_then(Value::as_str) {
        Some("boolean") => SettingKind::Boolean {
            default: raw.get("default").and_then(Value::as_bool).ok_or_else(|| wrong(at("default")))?,
            enabled_by: match raw.get("enabledBy") {
                None => None,
                // A key that is not text names no setting: refused with the chains below.
                Some(v) => Some(v.as_str().unwrap_or_default().to_string()),
            },
        },
        Some("number") => {
            let (Some(min), Some(max)) = (number("min"), number("max")) else { return Err(wrong(at("min"))) };
            if min > max {
                return Err(wrong(at("min")));
            }
            let step = match raw.get("step") {
                None => None,
                Some(_) => Some(number("step").filter(|s| *s > 0.0).ok_or_else(|| wrong(at("step")))?),
            };
            let default = number("default").ok_or_else(|| wrong(at("default")))?.clamp(min, max);
            if raw.contains_key("suffix") {
                suffix = Some(text(raw.get("suffix"), &at("suffix"), 20)?);
            }
            let slider = match raw.get("presentation") {
                None => false,
                Some(v) => match v.as_str() {
                    Some("slider") => true,
                    Some("drag" | "number") => false,
                    _ => return Err(wrong(at("presentation"))),
                },
            };
            SettingKind::Number { min, max, step, default, slider }
        }
        Some("key") if key == "actionKey" => {
            let default = raw.get("default").and_then(Value::as_str).filter(|v| extension_key_valid(v)).ok_or_else(|| wrong(at("default")))?;
            SettingKind::Key { default: default.into() }
        }
        Some("select") => {
            let options = raw.get("options").and_then(Value::as_array).filter(|o| !o.is_empty()).ok_or_else(|| wrong(at("options")))?;
            let options = options
                .iter()
                .map(|o| {
                    let value = o.get("value").and_then(Value::as_str).ok_or_else(|| wrong(at("options")))?;
                    Ok((value.to_string(), text(o.get("label"), &at("options"), 80)?))
                })
                .collect::<Result<Vec<_>, Notice>>()?;
            let default = raw.get("default").and_then(Value::as_str).filter(|d| options.iter().any(|(v, _)| v == d)).ok_or_else(|| wrong(at("default")))?;
            let presentation = match raw.get("presentation") {
                None => SelectPresentation::Dropdown,
                Some(v) => match v.as_str() {
                    Some("dropdown" | "combobox" | "combo") => SelectPresentation::Dropdown,
                    Some("list" | "listbox") => SelectPresentation::List,
                    Some("radio") => SelectPresentation::Radio,
                    _ => return Err(wrong(at("presentation"))),
                },
            };
            SettingKind::Select { default: default.to_string(), options, presentation }
        }
        _ => return Err(wrong(at("type"))),
    };
    let per_truck = match raw.get("perTruck") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| wrong(at("perTruck")))?,
    };
    if per_truck && matches!(kind, SettingKind::Key { .. }) { return Err(wrong(at("perTruck"))); }
    Ok(Setting { key: key.to_string(), label, suffix, per_truck, kind })
}

fn read_settings(raw: Option<&Value>) -> Result<Vec<Setting>, Notice> {
    let Some(raw) = raw else { return Ok(Vec::new()) };
    let raw = raw.as_array().filter(|a| a.len() <= 100).ok_or_else(|| wrong("settings"))?;
    let settings = raw.iter().enumerate().map(|(i, s)| read_setting(s, i)).collect::<Result<Vec<_>, _>>()?;
    let by_key = |key: &str| settings.iter().find(|s| s.key == key);
    if settings.iter().enumerate().any(|(i, s)| settings[..i].iter().any(|o| o.key == s.key)) {
        return Err(wrong("settings.key"));
    }
    for setting in &settings {
        // Each chain of `enabledBy` ends at a switch of its own; one that comes back to where it began never does.
        let mut seen: Vec<&str> = Vec::new();
        let mut s = setting;
        while let Some(above) = s.enabled_by() {
            let next = by_key(above).filter(|n| matches!(n.kind, SettingKind::Boolean { .. }));
            match next {
                Some(n) if !seen.contains(&s.key.as_str()) => {
                    seen.push(&s.key);
                    s = n;
                }
                _ => return Err(wrong(format!("{}.enabledBy", setting.key))),
            }
        }
    }
    Ok(settings)
}

fn is_sound(v: &str) -> bool {
    v.len() <= 16 && v.starts_with(|c: char| c.is_ascii_lowercase()) && v.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_sound_file(v: &str) -> bool {
    let stem = v.len().checked_sub(4).filter(|&n| v.is_char_boundary(n) && v[n..].eq_ignore_ascii_case(".wav")).map_or("", |n| &v[..n]);
    (1..=8).contains(&stem.len()) && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn read_sounds(raw: Option<&Value>) -> Result<Vec<(String, String)>, Notice> {
    let Some(raw) = raw else { return Ok(Vec::new()) };
    let raw = raw.as_object().filter(|o| o.len() <= MOST_SOUNDS).ok_or_else(|| wrong("sounds"))?;
    let sound = |(name, file): (&String, &Value)| match file.as_str() {
        Some(file) if is_sound(name) && is_sound_file(file) => Ok((name.clone(), file.to_string())),
        _ => Err(wrong(format!("sounds.{name}"))),
    };
    raw.iter().map(sound).collect()
}

fn read_games(raw: Option<&Value>) -> Result<Option<Vec<(String, Versions)>>, Notice> {
    let Some(raw) = raw else { return Ok(None) };
    let raw = raw.as_object().ok_or_else(|| wrong("games"))?;
    let games = raw.iter().map(|(game, range)| {
        let range = range.as_object().ok_or_else(|| wrong(format!("games.{game}")))?;
        let bound = |key: &str| match range.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_str().filter(|v| version_numbers(v).is_some()).map(|v| Some(v.to_string())).ok_or_else(|| wrong(format!("games.{game}.{key}"))),
        };
        Ok((game.clone(), Versions { min: bound("min")?, max: bound("max")? }))
    });
    games.collect::<Result<Vec<_>, Notice>>().map(Some)
}

fn read_rules(raw: Option<&Value>) -> Result<Vec<(&'static str, f64)>, Notice> {
    let Some(raw) = raw else { return Ok(Vec::new()) };
    let raw = raw.as_object().ok_or_else(|| wrong("rules"))?;
    let mut rules = Vec::new();
    for &(key, low, high) in RULE_RANGES {
        if let Some(v) = raw.get(key) {
            rules.push((key, v.as_f64().ok_or_else(|| wrong(format!("rules.{key}")))?.clamp(low, high)));
        }
    }
    Ok(rules)
}

fn strings_of(raw: &Value, key: &str, fits: impl Fn(&str) -> bool) -> Result<Vec<String>, Notice> {
    let list = raw.as_array().ok_or_else(|| wrong(key))?;
    list.iter().map(|v| v.as_str().filter(|s| fits(s)).map(String::from).ok_or_else(|| wrong(key))).collect()
}

/// An `EXT.JSON`'s text (`readManifest`): the manifest whole and in its ranges, or what is wrong with it. A manifest of
/// a later format still gives its name, id and version when those can be read.
pub fn read_manifest(source: &str) -> (Option<ImportedManifest>, Option<Notice>) {
    let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(source) else {
        return (None, Some(Notice::plain("Its EXT.JSON cannot be read.")));
    };
    match read_object(&raw) {
        Ok(found) => found,
        Err(problem) => (None, Some(problem)),
    }
}

fn read_object(raw: &Map<String, Value>) -> Result<(Option<ImportedManifest>, Option<Notice>), Notice> {
    let id = raw.get("id").and_then(Value::as_str).filter(|v| is_id(v)).ok_or_else(|| wrong("id"))?;
    let mut m = ImportedManifest {
        id: id.to_string(),
        name: text(raw.get("name"), "name", 40)?,
        version: raw.get("version").and_then(Value::as_str).filter(|v| version_numbers(v).is_some()).unwrap_or_default().to_string(),
        max_trucks: GRID_TRUCKS,
        ..Default::default()
    };
    if RESERVED_IDS.contains(&id) {
        return Ok((Some(m), Some(Notice::with("Its id, <<1>>, belongs to a built-in extension.", &[id.to_string()]))));
    }
    let whole = |key: &str| raw.get(key).and_then(Value::as_f64).filter(|v| v.fract() == 0.0 && *v >= 1.0).ok_or_else(|| wrong("format, api"));
    let (format, api) = (whole("format")?, whole("api")?);
    if format > EXTENSION_FORMAT || api > EXTENSION_API {
        return Ok((Some(m), Some(Notice::plain("It is made for a newer version of the game."))));
    }
    m.api = api as u32;
    if m.version.is_empty() {
        return Err(wrong("version"));
    }
    m.kind = Some(match raw.get("kind").and_then(Value::as_str) {
        Some("mode") => Kind::Mode,
        Some("mutator") => Kind::Mutator,
        _ => return Err(wrong("kind")),
    });
    m.affects = match raw.get("affects").map(|v| v.as_str()) {
        None | Some(Some("all")) => Affects::All,
        Some(Some("player")) => Affects::Player,
        Some(Some("computers")) => Affects::Computers,
        _ => return Err(wrong("affects")),
    };
    if let Some(p) = raw.get("physics") {
        m.physics = Some(strings_of(p, "physics", |_| true)?.into_iter().filter(|p| EXTENSION_PHYSICS.contains(&p.as_str())).collect());
    }
    if let Some(c) = raw.get("conflicts") {
        m.conflicts = strings_of(c, "conflicts", is_id)?;
    }
    if let Some(v) = raw.get("maxTrucks") {
        let v = v.as_f64().filter(|v| v.fract() == 0.0).ok_or_else(|| wrong("maxTrucks"))?;
        m.max_trucks = v.clamp(GRID_TRUCKS as f64, MOST_TRUCKS as f64) as usize;
    }
    m.author = text(raw.get("author"), "author", 60)?;
    m.description = text(raw.get("description"), "description", 400)?;
    m.games = read_games(raw.get("games"))?;
    m.rules = read_rules(raw.get("rules"))?;
    m.sounds = read_sounds(raw.get("sounds"))?;
    m.settings = read_settings(raw.get("settings"))?;
    if api < 2.0 && m.settings.iter().any(|s| matches!(s.kind, SettingKind::Key { .. })) {
        return Err(wrong("api"));
    }
    Ok((Some(m), None))
}

/// A `LANG.JSON`'s table for `language`, by the English text (`readTranslations`); empty when it cannot be read.
pub fn read_translations(source: &str, language: &str) -> Vec<(String, String)> {
    let table = serde_json::from_str::<Value>(source).ok();
    let table = table.as_ref().and_then(|t| t.get(language)).and_then(Value::as_object);
    table.into_iter().flatten().filter_map(|(k, v)| v.as_str().filter(|v| !v.is_empty()).map(|v| (k.clone(), v.to_string()))).collect()
}

/// Versions compared number by number (`compareVersions`); one that is not a version comes first.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    version_numbers(a).cmp(&version_numbers(b))
}

/// Whether `version` of `game` is one the manifest names; None when its author gave no versions (`worksWith`).
pub fn works_with(m: &ImportedManifest, version: &str, game: &str) -> Option<bool> {
    m.games.as_ref()?;
    let Some(range) = m.versions(game) else { return Some(false) };
    let early = range.min.as_deref().is_some_and(|min| compare_versions(version, min).is_lt());
    let late = range.max.as_deref().is_some_and(|max| compare_versions(version, max).is_gt());
    Some(!early && !late)
}

/// Why an installed extension cannot be switched on, or None when it can (`whyNot`).
pub fn why_not(record: &InstalledExtension, version: &str) -> Option<Notice> {
    if let Some(p) = &record.problem {
        return Some(p.clone());
    }
    if let Some(other) = &record.hidden_by {
        return Some(Notice::with("Another copy, in <<1>>, is used instead.", std::slice::from_ref(other)));
    }
    let m = record.manifest.as_ref()?;
    if works_with(m, version, THIS_GAME) == Some(false) {
        let Some(range) = m.versions(THIS_GAME) else { return Some(Notice::plain("Its author did not make it for this game.")) };
        return Some(match (&range.min, &range.max) {
            (Some(min), _) if compare_versions(version, min).is_lt() => Notice::with("It needs version <<1>> of the game or later.", std::slice::from_ref(min)),
            (_, max) => Notice::with("It works up to version <<1>> of the game.", &[max.clone().unwrap_or_default()]),
        });
    }
    if m.kind == Some(Kind::Mode) {
        return Some(Notice::plain("This version of the game cannot play racing modes from PODs yet."));
    }
    (!record.has_code && m.rules.is_empty()).then(|| Notice::plain("It has no code."))
}

/// The player's own choices for `settings`, each brought back into its range, the default where there is none
/// (`chosenSettings`).
pub fn chosen_settings(settings: &[Setting], stored: Option<&Value>) -> Map<String, Value> {
    let choose = |s: &Setting| {
        let value = stored.and_then(|v| v.get(&s.key));
        match &s.kind {
            SettingKind::Boolean { default, .. } => Value::Bool(value.and_then(Value::as_bool).unwrap_or(*default)),
            SettingKind::Select { options, default, .. } => Value::String(value.and_then(Value::as_str).filter(|v| options.iter().any(|(o, _)| o == v)).unwrap_or(default).to_string()),
            SettingKind::Key { default } => Value::String(value.and_then(Value::as_str).filter(|v| extension_key_valid(v)).unwrap_or(default).to_string()),
            SettingKind::Number { .. } => json_number(s.number(value.and_then(Value::as_f64))),
        }
    };
    settings.iter().map(|s| (s.key.clone(), choose(s))).collect()
}

/// The general choices `stored` with a truck's own over them: only what the manifest lets a truck have of its own
/// (`withTruck`).
pub fn with_truck(settings: &[Setting], stored: Option<&Value>, own: Option<&Value>) -> Value {
    let mut all = stored.and_then(Value::as_object).cloned().unwrap_or_default();
    for s in settings.iter().filter(|s| s.per_truck) {
        if let Some(v) = own.and_then(|o| o.get(&s.key)) {
            all.insert(s.key.clone(), v.clone());
        }
    }
    Value::Object(all)
}

/// Whether every switch above `setting` (`enabledBy`, through the whole chain) is on (`settingAvailable`).
pub fn setting_available(settings: &[Setting], chosen: &Map<String, Value>, setting: &Setting) -> bool {
    let mut s = Some(setting);
    // As many steps as there are settings: a chain is never longer.
    for _ in 0..=settings.len() {
        let Some(above) = s.and_then(Setting::enabled_by) else { return true };
        if chosen.get(above).and_then(Value::as_bool) != Some(true) {
            return false;
        }
        s = settings.iter().find(|o| o.key == above);
    }
    true
}

/// The settings as the code is given them: a switch under one that is off is off (`effectiveSettings`).
pub fn effective_settings(settings: &[Setting], stored: Option<&Value>) -> Map<String, Value> {
    let chosen = chosen_settings(settings, stored);
    let mut out = chosen.clone();
    for s in settings.iter().filter(|s| matches!(s.kind, SettingKind::Boolean { .. })) {
        if !setting_available(settings, &chosen, s) {
            out.insert(s.key.clone(), Value::Bool(false));
        }
    }
    out
}

/// The manifest's own text with `stored` as its settings' defaults, for an export (`manifestWithDefaults`).
/// Everything else in it stays, so the copy is the same extension (the fingerprint leaves defaults out).
pub fn manifest_with_defaults(source: &str, settings: &[Setting], stored: Option<&Value>) -> Option<String> {
    let mut raw: Value = serde_json::from_str(source).ok()?;
    let chosen = chosen_settings(settings, stored);
    for s in raw.get_mut("settings").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        if let Some(v) = s.get("key").and_then(Value::as_str).and_then(|k| chosen.get(k)).cloned() {
            s.insert("default".into(), v);
        }
    }
    serde_json::to_string_pretty(&raw).ok().map(|t| format!("{t}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest() -> Value {
        json!({
            "format": 1, "api": 1, "id": "grip", "name": "Grip", "version": "1.2.3", "author": "A", "description": "D", "kind": "mutator",
            "games": { "openmetalcrush": { "min": "0.8.0", "max": "0.9.0" } }, "rules": { "groundYawDamping": 9, "gravity": 1 },
            "settings": [
                { "key": "on", "label": "On", "type": "boolean", "default": true },
                { "key": "more", "label": "More", "type": "boolean", "default": true, "enabledBy": "on" },
                { "key": "most", "label": "Most", "type": "boolean", "default": true, "enabledBy": "more" },
                { "key": "amount", "label": "Amount", "type": "number", "min": 0, "max": 2, "step": 0.1, "default": 5 },
                { "key": "how", "label": "How", "type": "select", "options": [{ "value": "a", "label": "A" }, { "value": "b", "label": "B" }], "default": "b" }
            ]
        })
    }

    fn problem_of(change: impl Fn(&mut Value)) -> String {
        let mut m = manifest();
        change(&mut m);
        read_manifest(&m.to_string()).1.map(|p| p.english()).unwrap_or_default()
    }

    #[test]
    fn a_manifest_is_read_whole_and_brought_into_range() {
        let (m, problem) = read_manifest(&manifest().to_string());
        let m = m.unwrap();
        assert_eq!(problem, None);
        assert_eq!((m.id.as_str(), m.kind, m.affects), ("grip", Some(Kind::Mutator), Affects::All));
        assert_eq!(m.rules, [("groundYawDamping", 5.0)]);
        assert_eq!(chosen_settings(&m.settings, None), *json!({ "on": true, "more": true, "most": true, "amount": 2, "how": "b" }).as_object().unwrap());
    }

    #[test]
    fn display_presentations_preserve_setting_values_and_ranges() {
        for (name, expected) in [("dropdown",SelectPresentation::Dropdown),("combobox",SelectPresentation::Dropdown),
                                ("list",SelectPresentation::List),("radio",SelectPresentation::Radio)] {
            let mut m=manifest();
            m["settings"][3]["presentation"]=json!("slider");
            m["settings"][4]["presentation"]=json!(name);
            let parsed=read_manifest(&m.to_string()).0.unwrap();
            assert!(matches!(parsed.settings[3].kind,SettingKind::Number{slider:true,..}));
            assert!(matches!(parsed.settings[4].kind,SettingKind::Select{presentation,..} if presentation==expected));
            assert_eq!(chosen_settings(&parsed.settings,Some(&json!({"amount":999,"how":"b"})))["amount"],json!(2));
        }
        assert_eq!(problem_of(|m|m["settings"][3]["presentation"]=json!("list")), "Its EXT.JSON is not right: settings[3].presentation.");
    }

    #[test]
    fn a_wrong_manifest_says_what_is_wrong() {
        assert_eq!(problem_of(|m| m["id"] = json!("Grip")), "Its EXT.JSON is not right: id.");
        assert_eq!(problem_of(|m| m["id"] = json!("hockey")), "Its id, hockey, belongs to a built-in extension.");
        assert_eq!(problem_of(|m| m["format"] = json!(2)), "It is made for a newer version of the game.");
        assert_eq!(problem_of(|m| m["version"] = json!("1.2")), "Its EXT.JSON is not right: version.");
        assert_eq!(problem_of(|m| m["settings"][0]["enabledBy"] = json!("most")), "Its EXT.JSON is not right: on.enabledBy.");
        assert_eq!(problem_of(|m| m["settings"][3]["step"] = json!(0)), "Its EXT.JSON is not right: settings[3].step.");
        assert_eq!(problem_of(|m| m["games"] = json!({ "openmtm2": { "min": "1" } })), "Its EXT.JSON is not right: games.openmtm2.min.");
        assert_eq!(problem_of(|m| m["settings"][0]["perTruck"] = json!(1)), "Its EXT.JSON is not right: settings[0].perTruck.");
        for (name, file) in [("Low", "LOW.WAV"), ("low", "..\\LOW.WAV"), ("low", "LOW.OGG"), ("low", ".WAV")] {
            assert_eq!(problem_of(|m| m["sounds"] = json!({ name: file })), format!("Its EXT.JSON is not right: sounds.{name}."));
        }
        assert_eq!(read_manifest("{").1.unwrap().english(), "Its EXT.JSON cannot be read.");
    }

    #[test]
    fn versions_are_compared_by_number_with_both_ends_in() {
        let (m, _) = read_manifest(&manifest().to_string());
        let record = InstalledExtension { id: Some("grip".into()), manifest: m, has_code: true, ..Default::default() };
        let why = |v: &str| why_not(&record, v).map(|p| p.english());
        assert_eq!((why("0.8.0"), why("0.9.0")), (None, None));
        assert_eq!(why("0.7.10").as_deref(), Some("It needs version 0.8.0 of the game or later."));
        assert_eq!(why("0.10.0").as_deref(), Some("It works up to version 0.9.0 of the game."));
    }

    #[test]
    fn stored_values_are_checked_and_a_switch_under_one_that_is_off_is_off() {
        let (m, _) = read_manifest(&manifest().to_string());
        let settings = m.unwrap().settings;
        let stored = json!({ "on": false, "amount": 1.26, "how": "z", "gone": 1 });
        assert_eq!(chosen_settings(&settings, Some(&stored)), *json!({ "on": false, "more": true, "most": true, "amount": 1.3, "how": "b" }).as_object().unwrap());
        let given = effective_settings(&settings, Some(&stored));
        assert_eq!((&given["more"], &given["most"]), (&json!(false), &json!(false)));
        let text = manifest_with_defaults(&manifest().to_string(), &settings, Some(&stored)).unwrap();
        assert_eq!(chosen_settings(&read_manifest(&text).0.unwrap().settings, None), chosen_settings(&settings, Some(&stored)));
    }
}
