//! The Extension Manager (Options, Extensions). Ports OpenMTM2 `src/ui/extension-manager.js`: every extension in
//! one list by name, built in or imported, and beside it the chosen one: its switch, category, version, author, the games
//! it works in and, under those, its settings.
//!
//! The switches and settings are the Options draft's, stored with Save like every other option. Importing and removing
//! change the mounted archives, so they act at once, as the POD manager does (an extension's POD is listed there too).
//! On the desktop an archive is mounted where it lies: removing an extension takes its POD out of the list and leaves
//! the file alone. ZIP files are not offered, as in the POD manager.

use super::widgets::{choose, muted, option_columns, row, slider, toggle_enabled, Tr};
use super::{PanelAction, PanelHost};
use egui::{Context, Id, RichText, Ui};
use omc_rules::extension_settings::{json_number, set_extension_setting, settings_for_extension, EXTENSIONS};
use omc_rules::extensions::format::*;
use omc_rules::extensions::{extension_by_id, options_of};
use omc_rules::extensions::mutators::{extension_enabled, in_conflict, set_extension_enabled};
use omc_rules::mounts::Mounts;
use omc_rules::settings::{language_of, physics_model, Settings};
use omc_rules::strings::Notice;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;

/// This game's version, as the manifests name it.
const VERSION: &str = env!("CARGO_PKG_VERSION");
const NOT_IN_RACE: &str = "Not while a race is on";
const LIST_W: f32 = 250.0;
/// Narrower than this the chosen extension goes under the list.
const WIDE: f32 = 620.0;
const GOOD: egui::Color32 = egui::Color32::from_rgb(110, 190, 110);
const BAD: egui::Color32 = egui::Color32::from_rgb(230, 90, 80);

/// One row of the list: an installed extension, or a built-in mode shown as one.
struct Item {
    key: String,
    built_in: bool,
    mode: bool,
    record: InstalledExtension,
    /// Its LANG.JSON's words in the player's language.
    words: Vec<(String, String)>,
}

impl Item {
    fn id(&self) -> &str {
        self.record.id.as_deref().unwrap_or_default()
    }

    /// An extension's own text: its LANG.JSON's words first, then the game's.
    fn say(&self, t: &Tr, text: &str) -> String {
        self.words.iter().find(|(k, _)| k == text).map(|(_, v)| v.clone()).unwrap_or_else(|| t.s(text))
    }

    fn name(&self, t: &Tr) -> String {
        match &self.record.manifest {
            Some(m) => self.say(t, &m.name),
            None => self.record.folder.to_uppercase(),
        }
    }

    fn problem(&self) -> Option<Notice> {
        if self.built_in { None } else { why_not(&self.record, VERSION) }
    }

    fn on(&self, settings: &Settings) -> bool {
        self.problem().is_none() && extension_enabled(settings, self.id())
    }

    fn settings(&self) -> &[Setting] {
        self.record.manifest.as_ref().filter(|_| self.record.problem.is_none()).map_or(&[], |m| &m.settings)
    }

    /// Its settings as they are, those of `truck` when given.
    fn values(&self, settings: &Settings, truck: Option<&str>) -> Map<String, Value> {
        if self.built_in {
            return settings_for_extension(&settings.extensions, self.id());
        }
        let general = settings.extensions.get(self.id());
        let mut values = match truck {
            Some(file) => chosen_settings(self.settings(), Some(&with_truck(self.settings(), general, self.own(settings, file).map(|o| Value::Object(o.clone())).as_ref()))),
            None => chosen_settings(self.settings(), general),
        };
        safe_extension_key_defaults(self.settings(), general, settings, &mut values);
        values
    }

    /// The settings truck `file` has of its own, if any.
    fn own<'s>(&self, settings: &'s Settings, file: &str) -> Option<&'s Map<String, Value>> {
        settings.extension_trucks.get(self.id())?.get(file)?.as_object().filter(|o| !o.is_empty())
    }

    /// A truck's own value of a setting; None puts it back on that of all trucks.
    fn set_own(&self, settings: &mut Settings, file: &str, key: &str, value: Option<Value>) {
        let all = &mut settings.extension_trucks;
        let Value::Object(trucks) = all.entry(self.id()).or_insert_with(|| Value::Object(Map::new())) else { return };
        if let Value::Object(own) = trucks.entry(file).or_insert_with(|| Value::Object(Map::new())) {
            match value {
                Some(v) => drop(own.insert(key.to_string(), v)),
                None => drop(own.remove(key)),
            }
            if own.is_empty() {
                trucks.remove(file);
            }
        }
        if trucks.is_empty() {
            all.remove(self.id());
        }
    }
}

fn built_in() -> Vec<Item> {
    let item = |e: &omc_rules::extension_settings::Extension| Item {
        key: e.id.into(),
        built_in: true,
        mode: true,
        words: Vec::new(),
        record: InstalledExtension {
            id: Some(e.id.into()),
            manifest: Some(ImportedManifest { id: e.id.into(), name: e.name.into(), description: e.description.into(), kind: Some(Kind::Mode), settings: extension_by_id(e.id).into_iter().flat_map(options_of).map(Setting::from).collect(), ..Default::default() }),
            has_code: true,
            ..Default::default()
        },
    };
    EXTENSIONS.iter().map(item).collect()
}

/// Files picked to import, with what they hold.
#[derive(Default)]
struct Import {
    files: Vec<PathBuf>,
    ids: Vec<String>,
}

/// A question waiting for OK or Cancel.
enum Ask {
    /// Add `rest` either way, and `replacing` in place of the archives `old` when the answer is OK.
    Replace { rest: Import, replacing: Import, old: Vec<String>, text: String },
    Remove { pod: String, text: String },
    BindKey { id: String, key: String, code: String, text: String },
}

/// What a click asked for, done once the page is drawn.
enum Click {
    Select(String),
    Switch(bool),
    Import,
    Export,
    Remove,
}

pub struct ExtensionManager {
    built_in: Vec<Item>,
    imported: Vec<Item>,
    /// The trucks an extension may keep settings for, .TRK file in capitals and name; read only when one does.
    trucks: Vec<(String, String)>,
    /// The truck whose own settings are shown, by extension: none for those of all trucks.
    shown_truck: HashMap<String, String>,
    loaded: bool,
    selected: String,
    /// An import's ids, one of them to be chosen once its archives are read.
    choose: Vec<String>,
    export_mine: bool,
    status: String,
    ask: Option<Ask>,
}

impl Default for ExtensionManager {
    fn default() -> Self {
        let built_in = built_in();
        ExtensionManager { selected: String::new(), built_in, imported: Vec::new(), trucks: Vec::new(), shown_truck: HashMap::new(), loaded: false, choose: Vec::new(), export_mine: false, status: String::new(), ask: None }
    }
}

impl ExtensionManager {
    /// Options opened; `only`: on that extension (the Races screen's button beside Mode).
    pub fn open(&mut self, only: Option<&str>) {
        self.reload();
        if let Some(id) = only {
            self.selected = id.into();
        }
        self.export_mine = false;
        self.status.clear();
        self.ask = None;
    }

    /// The archives changed: read again when next shown.
    pub fn reload(&mut self) {
        self.loaded = false;
    }

    /// A question of its own is up.
    pub fn asking(&self) -> bool {
        self.ask.is_some()
    }

    fn load(&mut self, host: &mut dyn PanelHost, settings: &Settings) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let preferred: Vec<String> = std::env::var("LANG").ok().into_iter().collect();
        let language = language_of(settings, &preferred);
        let item = |record: InstalledExtension| Item {
            key: format!("{}/{}", record.pod.key, record.folder),
            built_in: false,
            mode: record.manifest.as_ref().is_some_and(|m| m.kind == Some(Kind::Mode)),
            words: record.words.as_deref().map(|w| read_translations(w, language)).unwrap_or_default(),
            record,
        };
        self.imported = host.extensions(&settings.mounts).into_iter().map(item).collect();
        if self.imported.iter().any(|i| i.settings().iter().any(|s| s.per_truck)) {
            self.trucks = host.trucks(&settings.mounts).into_iter().map(|(file, name)| (file.to_uppercase(), name)).collect();
        }
        let wanted = std::mem::take(&mut self.choose);
        if let Some(i) = self.imported.iter().find(|i| i.record.hidden_by.is_none() && wanted.iter().any(|id| id == i.id())) {
            self.selected = i.key.clone();
        }
    }

    fn all(&self) -> impl Iterator<Item = &Item> {
        self.built_in.iter().chain(&self.imported)
    }

    /// Every extension by its shown name, whatever its category or source.
    fn by_name(&self, t: &Tr) -> Vec<&Item> {
        let mut items: Vec<&Item> = self.all().collect();
        items.sort_by_cached_key(|i| i.name(t).to_lowercase());
        items
    }

    /// The chosen extension; one whose archive is gone gives way to the first.
    fn chosen(&self) -> &Item {
        self.all().find(|i| i.key == self.selected).unwrap_or(&self.built_in[0])
    }

    /// Every imported mutator off: what the game's own presets ask for (`mutatorsOff`).
    pub fn mutators_off(&mut self, settings: &mut Settings, host: &mut dyn PanelHost) {
        self.load(host, settings);
        for i in self.imported.iter().filter(|i| !i.mode && !i.id().is_empty()) {
            set_extension_enabled(settings, i.id(), false);
        }
    }

    /// The page. A changed mount list comes back as actions, and is `settings`' own from then on.
    pub fn show(&mut self, ui: &mut Ui, t: &Tr, settings: &mut Settings, host: &mut dyn PanelHost, in_race: bool, out: &mut Vec<PanelAction>) {
        self.load(host, settings);
        // None chosen yet, or its archive is gone: the first of the list.
        if !self.all().any(|i| i.key == self.selected) {
            self.selected = self.by_name(t)[0].key.clone();
        }
        let mut click = None;
        let height = ui.available_height();
        if ui.available_width() >= WIDE {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(LIST_W, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(LIST_W);
                    let foot = 32.0 + if self.status.is_empty() { 0.0 } else { 60.0 };
                    egui::ScrollArea::vertical().id_salt("omc-ext-list").max_height((height - foot).max(60.0)).auto_shrink([false, false]).show(ui, |ui| self.list(ui, t, settings, &mut click));
                    self.list_foot(ui, t, in_race, &mut click);
                });
                ui.separator();
                ui.vertical(|ui| {
                    egui::ScrollArea::vertical().id_salt(("omc-ext-detail", self.selected.as_str())).auto_shrink([false, false]).show(ui, |ui| self.detail(ui, t, settings, in_race, &mut click));
                });
            });
        } else {
            egui::ScrollArea::vertical().id_salt("omc-ext-narrow").auto_shrink([false, false]).show(ui, |ui| {
                self.list(ui, t, settings, &mut click);
                self.list_foot(ui, t, in_race, &mut click);
                ui.separator();
                self.detail(ui, t, settings, in_race, &mut click);
            });
        }
        match click {
            None => {}
            Some(Click::Select(key)) => {
                self.selected = key;
                self.export_mine = false;
            }
            Some(Click::Switch(on)) => self.switch(settings, on),
            Some(Click::Import) => self.import(t, settings, host, out),
            Some(Click::Export) => self.export(t, settings, host),
            Some(Click::Remove) => self.ask_remove(t, settings, host),
        }
    }

    fn list(&self, ui: &mut Ui, t: &Tr, settings: &Settings, click: &mut Option<Click>) {
        let shown = &self.chosen().key;
        for i in self.by_name(t) {
            let problem = i.problem();
            let on = i.on(settings);
            let mut name = RichText::new(i.name(t));
            if !on {
                name = name.weak();
            }
            let state = if problem.is_some() { "Cannot be used" } else if on { "On" } else { "Off" };
            let mut state = RichText::new(t.s(state)).small();
            if i.key != *shown {
                state = state.weak();
            }
            let r = ui.add(egui::Button::selectable(i.key == *shown, name).truncate().right_text(state).min_size(egui::vec2(ui.available_width(), 24.0)));
            let r = match &problem {
                Some(p) => r.on_hover_text(p.say(t.0)),
                None => r,
            };
            if r.clicked() {
                *click = Some(Click::Select(i.key.clone()));
            }
        }
    }

    fn list_foot(&self, ui: &mut Ui, t: &Tr, in_race: bool, click: &mut Option<Click>) {
        let import = ui.add_enabled(!in_race, egui::Button::new(t.s("Import...")).min_size(egui::vec2(ui.available_width(), 26.0)));
        if import.on_hover_text(t.s("Add extensions from POD files")).on_disabled_hover_text(t.s(NOT_IN_RACE)).clicked() {
            *click = Some(Click::Import);
        }
        if !self.status.is_empty() {
            egui::ScrollArea::vertical().id_salt("omc-ext-status").max_height(52.0).show(ui, |ui| muted(ui, &self.status));
        }
    }

    fn detail(&mut self, ui: &mut Ui, t: &Tr, settings: &mut Settings, in_race: bool, click: &mut Option<Click>) {
        let (mut export_mine, mut shown, mut key_question) = (self.export_mine, None, None);
        let item = self.chosen();
        let problem = item.problem();
        ui.horizontal(|ui| {
            ui.heading(item.name(t));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let on = item.on(settings);
                if ui.add_enabled(problem.is_none(), egui::Button::new(t.s(if on { "Disable" } else { "Enable" }))).clicked() {
                    *click = Some(Click::Switch(!on));
                }
                ui.label(t.s(if on { "On" } else { "Off" }));
            });
        });
        if let Some(p) = &problem {
            ui.add(egui::Label::new(RichText::new(p.say(t.0)).color(BAD)).wrap());
        }
        let manifest = item.record.manifest.as_ref();
        if let Some(m) = manifest.filter(|m| !m.description.is_empty()) {
            ui.add(egui::Label::new(item.say(t, &m.description)).wrap());
        }
        ui.add_space(6.0);
        fact(ui, t, "Category", &t.s(if item.mode { "Racing mode" } else { "Mutator" }));
        if item.built_in {
            fact(ui, t, "Version", VERSION);
            fact(ui, t, "Author", &t.s("OpenMTM2 Project"));
            fact(ui, t, "Source", &t.s("Built into the game"));
        } else {
            for (label, value) in [("Version", manifest.map(|m| &m.version)), ("Author", manifest.map(|m| &m.author)), ("Source", Some(&item.record.pod.name))] {
                if let Some(v) = value.filter(|v| !v.is_empty()) {
                    fact(ui, t, label, v);
                }
            }
        }
        if let Some(m) = manifest.filter(|_| !item.built_in && item.record.problem.is_none()) {
            self.facts_of(ui, t, m);
        }
        ui.add_space(6.0);
        if !item.mode && problem.is_none() {
            muted(ui, &t.s("Mutators run in single races. They are off in online rooms, tournaments, drag weekends and the demo, and a race with one is not entered in the Hall of Fame."));
        }
        if in_race {
            muted(ui, &t.s("Changes here apply from the next race."));
        }
        let settable = !item.settings().is_empty();
        if settable {
            ui.add_space(6.0);
            let (truck, question) = self.configuration(ui, t, settings);
            key_question = question;
            if let Some(truck) = truck {
                shown = Some((item.id().to_string(), truck));
            }
            ui.add_space(6.0);
        }
        let exportable = !item.built_in && item.record.problem.is_none() && item.record.hidden_by.is_none();
        if settable && exportable {
            ui.checkbox(&mut export_mine, t.s("Export with my settings as its defaults"));
        }
        ui.horizontal_wrapped(|ui| {
            if exportable && ui.button(t.s("Export...")).clicked() {
                *click = Some(Click::Export);
            }
            if !item.built_in {
                let (can, why) = if in_race {
                    (false, NOT_IN_RACE)
                } else if item.record.pod.removable {
                    (true, "Take its POD out of the list: the file stays where it is")
                } else {
                    (false, "Its POD is part of the install: the POD manager unmounts it")
                };
                let r = ui.add_enabled(can, egui::Button::new(t.s("Remove")));
                if r.on_hover_text(t.s(why)).on_disabled_hover_text(t.s(why)).clicked() {
                    *click = Some(Click::Remove);
                }
            }
        });
        self.export_mine = export_mine;
        if key_question.is_some() { self.ask = key_question; }
        match shown {
            Some((id, Some(truck))) => drop(self.shown_truck.insert(id, truck)),
            Some((id, None)) => drop(self.shown_truck.remove(&id)),
            None => {}
        }
    }

    /// What an imported extension works with, changes and does not run beside.
    fn facts_of(&self, ui: &mut Ui, t: &Tr, m: &ImportedManifest) {
        if m.games.is_none() {
            fact(ui, t, "Works with", &t.s("Its author gave no game versions"));
        } else {
            for (i, (game, name)) in GAME_NAMES.iter().enumerate() {
                let text = match m.versions(game).map(|v| (&v.min, &v.max)) {
                    None => t.a("<<1>>: no", &[name]),
                    Some((Some(min), Some(max))) => t.a("<<1>>: <<2>> to <<3>>", &[name, min, max]),
                    Some((Some(min), None)) => t.a("<<1>>: <<2>> and later", &[name, min]),
                    Some((None, Some(max))) => t.a("<<1>>: up to <<2>>", &[name, max]),
                    Some((None, None)) => t.a("<<1>>: every version", &[name]),
                };
                // This game's row says whether it fits; the other game's version is not known here.
                let fits = if *game == THIS_GAME { works_with(m, VERSION, THIS_GAME) } else { None };
                let text = RichText::new(text);
                let text = match fits {
                    Some(true) => text.color(GOOD),
                    Some(false) => text.color(BAD),
                    None => text,
                };
                fact_rich(ui, &if i == 0 { t.s("Works with") } else { String::new() }, text);
            }
        }
        let physics = m.physics.as_ref().map(|p| p.iter().map(|id| t.s(physics_model(id).label)).collect::<Vec<_>>().join(", "));
        fact(ui, t, "Physics", &physics.unwrap_or_else(|| t.s("All")));
        let whose = match m.affects {
            Affects::Player => "Your truck",
            Affects::Computers => "The computer trucks",
            Affects::All => "Every truck",
        };
        fact(ui, t, "Changes", &t.s(whose));
        let against: Vec<String> = self.imported.iter().filter(|o| o.record.problem.is_none() && o.record.manifest.as_ref().is_some_and(|o| in_conflict(m, o))).map(|o| o.name(t)).collect();
        if !against.is_empty() {
            fact(ui, t, "Does not run beside", &against.join(", "));
        }
    }

    /// The rows of the settings its manifest declares. One whose `enabledBy` is off is greyed out and shown off, its own choice kept
    /// for when that is on again. Where a truck may have settings of its own, the first row says whose are shown, and those
    /// it has not are left out. Returns the truck chosen there when it changed, None within for all trucks.
    fn configuration(&self, ui: &mut Ui, t: &Tr, settings: &mut Settings) -> (Option<Option<String>>, Option<Ask>) {
        let item = self.chosen();
        let per_truck = !item.built_in && !self.trucks.is_empty() && item.settings().iter().any(|s| s.per_truck);
        let file = self.shown_truck.get(item.id()).filter(|f| per_truck && self.trucks.iter().any(|(k, _)| k == *f)).cloned();
        let now = item.values(settings, file.as_deref());
        let own = file.as_deref().and_then(|f| item.own(settings, f)).cloned().unwrap_or_default();
        let mut changed: Option<(&str, Option<Value>)> = None;
        let mut whose = None;
        let mut question = None;
        option_columns(ui, false, |ui| {
            if per_truck {
                // The trucks with settings of their own are marked, so they can be found again.
                let names = self.trucks.iter().map(|(k, name)| if item.own(settings, k).is_some() { format!("{name} *") } else { name.clone() });
                let list: Vec<(usize, String)> = std::iter::once(t.s("All trucks")).chain(names).enumerate().collect();
                let mut v = file.as_ref().and_then(|f| self.trucks.iter().position(|(k, _)| k == f)).map_or(0, |i| i + 1);
                if choose(ui, &format!("opt-ext-{}-truck", item.key), &t.s("Settings for"), &mut v, &list, None) {
                    whose = Some(v.checked_sub(1).map(|i| self.trucks[i].0.clone()));
                }
            }
            for spec in item.settings().iter().filter(|s| file.is_none() || s.per_truck) {
                let label = item.say(t, &spec.label);
                // One a truck has of its own is marked, and the row after it is the way back to that of all trucks.
                let is_own = own.contains_key(&spec.key);
                let label = if is_own { format!("{label} *") } else { label };
                let current = now.get(&spec.key);
                match &spec.kind {
                    SettingKind::Number { min, max, step, slider: show_slider, .. } => {
                        let mut v = current.and_then(Value::as_f64).unwrap_or(*min);
                        let places = step.map_or(0, |s| (0..4).find(|p| (s * 10f64.powi(*p)).fract().abs() < 1e-9).unwrap_or(4)) as usize;
                        // A row's control is laid right to left: the suffix first, so it reads after the figure.
                        let edited = if *show_slider {
                            let unit = spec.suffix.as_ref().map(|x| item.say(t,x)).unwrap_or_default();
                            slider(ui,&label,&mut v,*min,*max,step.unwrap_or(1.),
                                &|n|format!("{:.*}{}",places,n,unit),None)
                        } else { row(ui, &label, None, |ui| {
                            if let Some(suffix) = &spec.suffix {
                                ui.label(item.say(t, suffix));
                            }
                            ui.add(egui::DragValue::new(&mut v).range(*min..=*max).speed(step.unwrap_or(1.0)).fixed_decimals(places)).changed()
                        }) };
                        if edited {
                            changed = Some((&spec.key, Some(json_number(spec.number(Some(v))))));
                        }
                    }
                    SettingKind::Boolean { .. } => {
                        let mut v = current.and_then(Value::as_bool).unwrap_or(false);
                        if toggle_enabled(ui, &label, &mut v, setting_available(item.settings(), &now, spec), None) {
                            changed = Some((&spec.key, Some(Value::Bool(v))));
                        }
                    }
                    SettingKind::Key { .. } => {
                        let choices = extension_key_choices();
                        let mut v = choices.iter().position(|k| Some(k.as_str()) == current.and_then(Value::as_str)).unwrap_or(0);
                        let list: Vec<_> = choices.iter().enumerate().map(|(i, k)| (i, if k.is_empty() { t.s("Unassigned") } else { omc_rules::input::bindings::code_label(k) })).collect();
                        if choose(ui, &format!("opt-ext-{}-{}", item.key, spec.key), &label, &mut v, &list, Some(&t.s("A key already assigned to another action requires confirmation. No existing binding is removed."))) {
                            let code = &choices[v];
                            let mut conflicts: Vec<String> = extension_key_conflicts(settings, code).into_iter().map(|name| t.s(name)).collect();
                            for other in self.imported.iter().filter(|o| o.id() != item.id() && o.on(settings)) {
                                let vals = other.values(settings, None);
                                if !code.is_empty() && other.settings().iter().any(|sp| matches!(sp.kind, SettingKind::Key { .. }) && vals.get(&sp.key).and_then(Value::as_str) == Some(code)) {
                                    conflicts.push(other.name(t));
                                }
                            }
                            if conflicts.is_empty() {
                                changed = Some((&spec.key, Some(Value::String(code.clone()))));
                            } else {
                                question = Some(Ask::BindKey { id: item.id().into(), key: spec.key.clone(), code: code.clone(),
                                    text: format!("{} is already assigned to {}. Share this key? Both actions may run. You can change the other binding in Keys.", omc_rules::input::bindings::code_label(code), conflicts.join(", ")) });
                            }
                        }
                        if v == 0 {
                            if let SettingKind::Key { default } = &spec.kind {
                                if !extension_key_conflicts(settings, default).is_empty() && settings.extensions.get(item.id()).and_then(|s| s.get(&spec.key)).is_none() {
                                    muted(ui, &format!("{} is in use; select it to confirm or choose a different key.", omc_rules::input::bindings::code_label(default)));
                                }
                            }
                        }
                    }
                    SettingKind::Select { options, presentation, .. } => {
                        let mut v = options.iter().position(|(o, _)| Some(o.as_str()) == current.and_then(Value::as_str)).unwrap_or(0);
                        let list: Vec<(usize, String)> = options.iter().enumerate().map(|(i, (_, l))| (i, item.say(t, l))).collect();
                        let control_id = format!("opt-ext-{}-{}",item.key,spec.key);
                        let edited = match presentation {
                            SelectPresentation::Dropdown => choose(ui,&control_id,&label,&mut v,&list,None),
                            // Multi-line controls take a full-width block, not a fixed-height
                            // option cell (which would clip and swallow lower choices).
                            SelectPresentation::List => ui.group(|ui| {
                                let old=v;
                                ui.set_min_width(ui.available_width());
                                ui.vertical(|ui| {
                                    ui.strong(&label);
                                    egui::ScrollArea::vertical().id_salt(&control_id).max_height(128.).auto_shrink([false,true]).show(ui,|ui| {
                                        for (i,name) in &list {
                                            if ui.selectable_label(v==*i,name).clicked() {v=*i;}
                                        }
                                    });
                                });
                                v!=old
                            }).inner,
                            SelectPresentation::Radio => ui.group(|ui| {
                                let old=v;
                                ui.set_min_width(ui.available_width());
                                ui.vertical(|ui| {
                                    ui.strong(&label);
                                    for (i,name) in &list {ui.radio_value(&mut v,*i,name);}
                                });
                                v!=old
                            }).inner,
                        };
                        if edited && !options.is_empty() {
                            changed = Some((&spec.key, Some(Value::String(options[v].0.clone()))));
                        }
                    }
                }
                if is_own && row(ui, "", None, |ui| ui.button(t.s("Use the setting for all trucks")).clicked()) {
                    changed = Some((&spec.key, None));
                }
            }
        });
        let Some((key, value)) = changed else { return (whose, question) };
        if let Some(file) = &file {
            item.set_own(settings, file, key, value);
            return (whose, question);
        }
        let Some(value) = value else { return (whose, question) };
        if item.built_in {
            set_extension_setting(&mut settings.extensions, item.id(), key, value);
        } else if let Value::Object(own) = settings.extensions.entry(item.id()).or_insert_with(|| Value::Object(Map::new())) {
            own.insert(key.to_string(), value);
        }
        (whose, question)
    }

    fn switch(&mut self, settings: &mut Settings, on: bool) {
        let item = self.chosen();
        set_extension_enabled(settings, item.id(), on);
        // Two that cannot run side by side: the one just switched on stays.
        let Some(m) = item.record.manifest.as_ref().filter(|_| on && !item.built_in) else { return };
        for other in &self.imported {
            if other.on(settings) && other.record.manifest.as_ref().is_some_and(|o| in_conflict(m, o)) {
                set_extension_enabled(settings, other.id(), false);
            }
        }
    }

    /// The mount list changed: stored at once, the menus read it again.
    fn set_mounts(&mut self, settings: &mut Settings, mounts: Mounts, out: &mut Vec<PanelAction>) {
        settings.mounts = mounts.clone();
        out.push(PanelAction::SetMounts(mounts));
        out.push(PanelAction::Remount);
        self.reload();
    }

    fn import(&mut self, t: &Tr, settings: &mut Settings, host: &mut dyn PanelHost, out: &mut Vec<PanelAction>) {
        let picked = host.pick_open(&t.s("Import..."), &[("POD archives", &["pod", "POD", "epd", "EPD"])], true);
        if picked.is_empty() {
            return;
        }
        let (mut rest, mut replacing, mut old, mut lines, mut problems) = (Import::default(), Import::default(), Vec::new(), Vec::new(), Vec::new());
        for path in picked {
            let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let found = match host.inspect_extension_file(&path) {
                Ok(f) => f,
                Err(e) => {
                    problems.push(format!("{file}: {e}"));
                    continue;
                }
            };
            if found.is_empty() {
                problems.push(t.a("<<1>> holds no extension. Tracks and trucks are added in the POD manager.", &[&file]));
                continue;
            }
            if found.iter().all(|e| e.problem.is_some()) {
                problems.extend(found.iter().filter_map(|e| e.problem.as_ref()).map(|p| format!("{file}: {}", p.say(t.0))));
                continue;
            }
            let good: Vec<&ImportedManifest> = found.iter().filter(|e| e.problem.is_none()).filter_map(|e| e.manifest.as_ref()).collect();
            // A copy already here from an archive of its own under another name; the same name is replaced by itself.
            let mut replaces = false;
            for m in &good {
                let same = |i: &&Item| i.id() == m.id && i.record.problem.is_none() && i.record.hidden_by.is_none() && !i.record.pod.name.eq_ignore_ascii_case(&file);
                let Some(i) = self.imported.iter().find(same).filter(|i| i.record.pod.removable && i.record.other_files == 0) else { continue };
                let version = i.record.manifest.as_ref().map(|m| m.version.as_str()).unwrap_or_default();
                lines.push(t.a("<<1>> <<2>> is already here, from <<3>>.\n\nReplace it with version <<4>>?", &[&i.name(t), version, &i.record.pod.name, &m.version]));
                old.push(i.record.pod.key.clone());
                replaces = true;
            }
            let import = if replaces { &mut replacing } else { &mut rest };
            import.ids.extend(good.iter().map(|m| m.id.clone()));
            import.files.push(path);
        }
        self.status = problems.join(" ");
        if replacing.files.is_empty() {
            self.add(rest, &[], settings, host, out);
        } else {
            self.ask = Some(Ask::Replace { rest, replacing, old, text: lines.join("\n\n") });
        }
    }

    fn add(&mut self, import: Import, old: &[String], settings: &mut Settings, host: &mut dyn PanelHost, out: &mut Vec<PanelAction>) {
        if import.files.is_empty() {
            return;
        }
        let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_default();
        let files: Vec<_> = import.files.iter().map(|p| (name(p), p.to_string_lossy().into_owned(), host.file_game(p))).collect();
        let mut mounts = settings.mounts.clone();
        for key in old {
            // Its extension comes from the new archive now.
            let _ = mounts.remove(key);
        }
        mounts.add_pods(&files);
        for id in &import.ids {
            set_extension_enabled(settings, id, true);
        }
        self.choose = import.ids;
        self.set_mounts(settings, mounts, out);
    }

    fn ask_remove(&mut self, t: &Tr, settings: &Settings, host: &mut dyn PanelHost) {
        let item = self.chosen();
        let pod = &item.record.pod;
        let mut also: Vec<String> = self.imported.iter().filter(|i| i.record.pod.key == pod.key && i.key != item.key).map(|i| i.name(t)).collect();
        if let Some(r) = host.pod_rows(&settings.mounts).into_iter().find(|r| r.key == pod.key) {
            for (tag, n) in [("tracks: <<1>>", r.tracks), ("trucks: <<1>>", r.trucks)] {
                if n > 0 {
                    also.push(t.a(tag, &[&n.to_string()]));
                }
            }
        }
        let mut text = t.a("Remove <<1>>? Its archive, <<2>>, is taken out of the list. The file stays where it is.", &[&item.name(t), &pod.name]);
        if !also.is_empty() {
            text.push_str("\n\n");
            text.push_str(&t.a("The archive also holds these, which go with it: <<1>>.", &[&also.join(", ")]));
        }
        self.ask = Some(Ask::Remove { pod: pod.key.clone(), text });
    }

    fn export(&mut self, t: &Tr, settings: &Settings, host: &mut dyn PanelHost) {
        let item = self.chosen();
        let name = format!("{}.POD", item.record.folder.to_uppercase());
        let Some(path) = host.pick_save(&t.s("Export..."), &name, &[("POD archives", &["pod", "POD"])]) else { return };
        let own = self.export_mine.then(|| settings.extensions.get(item.id()).cloned().unwrap_or_else(|| Value::Object(Map::new())));
        self.status = match host.export_extension(&settings.mounts, &item.record, own.as_ref(), &path) {
            Ok(()) => String::new(),
            Err(e) => e,
        };
    }

    /// Its question, over the panel.
    pub fn dialogs(&mut self, ctx: &Context, t: &Tr, settings: &mut Settings, host: &mut dyn PanelHost, out: &mut Vec<PanelAction>) {
        let Some(ask) = self.ask.take() else { return };
        let (Ask::Replace { text, .. } | Ask::Remove { text, .. } | Ask::BindKey { text, .. }) = &ask;
        let r = egui::Modal::new(Id::unique("omc-ext-ask")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.label(text);
            ui.add_space(8.0);
            super::options::ok_cancel(ui, t)
        });
        let answer = if r.should_close() { Some(false) } else { r.inner };
        let Some(ok) = answer else {
            self.ask = Some(ask);
            return;
        };
        self.answer(ask, ok, settings, host, out);
    }

    fn answer(&mut self, ask: Ask, ok: bool, settings: &mut Settings, host: &mut dyn PanelHost, out: &mut Vec<PanelAction>) {
        match ask {
            Ask::Replace { mut rest, replacing, old, .. } => {
                if ok {
                    rest.files.extend(replacing.files);
                    rest.ids.extend(replacing.ids);
                }
                self.add(rest, if ok { &old } else { &[] }, settings, host, out);
            }
            Ask::Remove { pod, .. } if ok => {
                let mut mounts = settings.mounts.clone();
                match mounts.remove(&pod) {
                    Ok(()) => self.set_mounts(settings, mounts, out),
                    Err(e) => self.status = e,
                }
            }
            Ask::BindKey { id, key, code, .. } if ok => {
                if let Value::Object(own) = settings.extensions.entry(id).or_insert_with(|| Value::Object(Map::new())) {
                    own.insert(key, Value::String(code));
                }
            }
            Ask::Remove { .. } | Ask::BindKey { .. } => {}
        }
    }
}

fn fact(ui: &mut Ui, t: &Tr, label: &str, value: &str) {
    fact_rich(ui, &t.s(label), RichText::new(value));
}

/// One line of the description: what it is, then its value.
fn fact_rich(ui: &mut Ui, label: &str, value: RichText) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(130.0, 18.0), egui::Layout::left_to_right(egui::Align::Min), |ui| {
            ui.set_min_width(130.0);
            ui.weak(label);
        });
        ui.add(egui::Label::new(value).wrap());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{FileFilter, GameFolder, InstallCheck, PodRow};
    use omc_rules::graphics::Hardware;
    use omc_rules::strings::Strings;
    use std::path::Path;

    /// Archives by name: each holds the extensions its manifests say.
    #[derive(Default)]
    struct Host {
        pick: Vec<PathBuf>,
        exported: Option<Option<Value>>,
    }

    fn holds(name: &str) -> Vec<InstalledExtension> {
        let ext = |id: &str, version: &str, more: &str| {
            let (manifest, problem) = read_manifest(&format!(
                r#"{{ "format": 1, "api": 1, "id": "{id}", "name": "{id}", "version": "{version}", "author": "Ann", "description": "D.", "kind": "mutator"{more},
                "settings": [{{ "key": "on", "label": "On", "type": "boolean", "default": true, "perTruck": true }}, {{ "key": "sub", "label": "Sub", "type": "boolean", "default": true, "enabledBy": "on" }},
                {{ "key": "n", "label": "N", "type": "number", "min": 0, "max": 2, "step": 0.25, "default": 1, "suffix": "ft" }}, {{ "key": "s", "label": "S", "type": "select", "options": [{{ "value": "a", "label": "A" }}], "default": "a" }}] }}"#
            ));
            InstalledExtension { id: Some(id.into()), folder: id.into(), manifest, problem, has_code: true, pod: ExtensionPod { key: String::new(), name: name.into(), removable: true }, ..Default::default() }
        };
        match name {
            "MENU.POD" => {
                let mut entry=ext("menudemo","1.0.0","");
                (entry.manifest,entry.problem)=read_manifest(r#"{"format":1,"api":2,"id":"menudemo","name":"Menu Demo","version":"1.0.0","author":"Test","description":"Menu controls","kind":"mutator","settings":[
                  {"key":"angle","label":"Angle","type":"number","min":15,"max":40,"step":1,"default":30,"suffix":"°","presentation":"slider"},
                  {"key":"list","label":"List","type":"select","options":[{"value":"a","label":"List A"},{"value":"b","label":"List B"}],"default":"a","presentation":"list"},
                  {"key":"radio","label":"Radio","type":"select","options":[{"value":"a","label":"Radio A"},{"value":"b","label":"Radio B"}],"default":"a","presentation":"radio"}
                ]}"#);
                vec![entry]
            }
            "GRIP.POD" => vec![ext("grip", "1.0.0", "")],
            "GRIP2.POD" => vec![ext("grip", "2.0.0", r#", "physics": ["mtm2"], "games": { "openmetalcrush": { "min": "0.1.0" }, "openmtm2": {} }"#)],
            "SLIP.POD" => vec![ext("slip", "1.0.0", r#", "conflicts": ["grip"]"#)],
            "OLD.POD" => vec![ext("old", "1.0.0", r#", "games": { "openmetalcrush": { "max": "0.0.1" } }"#)],
            _ => Vec::new(),
        }
    }

    impl PanelHost for Host {
        fn features(&self) -> omc_rules::mounts::GameFeatures {
            Default::default()
        }
        fn loc_files(&self) -> Vec<String> {
            Vec::new()
        }
        fn has_videos(&self) -> bool {
            false
        }
        fn hardware(&self) -> Hardware {
            Hardware::default()
        }
        fn pad_buttons(&mut self) -> Vec<bool> {
            Vec::new()
        }
        fn test_rumble(&mut self) -> &'static str {
            "no gamepad"
        }
        fn is_fullscreen(&self) -> bool {
            false
        }
        fn pick_open(&mut self, _: &str, _: &[FileFilter<'_>], _: bool) -> Vec<PathBuf> {
            self.pick.clone()
        }
        fn pick_save(&mut self, _: &str, name: &str, _: &[FileFilter<'_>]) -> Option<PathBuf> {
            Some(name.into())
        }
        fn pick_folder(&mut self, _: &str) -> Option<PathBuf> {
            None
        }
        fn export_settings(&mut self, _: &Settings, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn import_settings(&mut self, _: &Path, c: &Settings) -> Result<Settings, String> {
            Ok(c.clone())
        }
        fn inspect_install(&mut self, _: &Path) -> InstallCheck {
            InstallCheck::default()
        }
        fn inspect_game_folder(&mut self, _: &Path) -> Result<GameFolder, String> {
            Err(String::new())
        }
        fn file_game(&mut self, _: &Path) -> Option<String> {
            None
        }
        fn pod_rows(&mut self, mounts: &Mounts) -> Vec<PodRow> {
            mounts.addons.iter().map(|a| PodRow { key: a.key.clone(), name: a.name.clone(), tracks: 2, ..Default::default() }).collect()
        }
        fn extensions(&mut self, mounts: &Mounts) -> Vec<InstalledExtension> {
            let of = |a: &omc_rules::mounts::Addon| holds(&a.name).into_iter().map(|mut e| { e.pod.key = a.key.clone(); e }).collect::<Vec<_>>();
            mounts.addons.iter().flat_map(of).collect()
        }
        fn trucks(&mut self, _: &Mounts) -> Vec<(String, String)> {
            vec![("bigfoot.trk".into(), "Bigfoot".into()), ("BEAR.TRK".into(), "Bear Foot".into())]
        }
        fn inspect_extension_file(&mut self, path: &Path) -> Result<Vec<InstalledExtension>, String> {
            Ok(holds(&path.to_string_lossy()))
        }
        fn export_extension(&mut self, _: &Mounts, _: &InstalledExtension, settings: Option<&Value>, _: &Path) -> Result<(), String> {
            self.exported = Some(settings.cloned());
            Ok(())
        }
    }

    struct Bench {
        m: ExtensionManager,
        s: Settings,
        host: Host,
        out: Vec<PanelAction>,
    }

    impl Bench {
        fn new() -> Bench {
            let mut b = Bench { m: ExtensionManager::default(), s: Settings::default(), host: Host::default(), out: Vec::new() };
            b.m.open(None);
            b.m.load(&mut b.host, &b.s);
            b
        }
        /// Pick `files`, answer the question if one comes, and read the archives again.
        fn import(&mut self, files: &[&str], answer: bool) {
            self.host.pick = files.iter().map(PathBuf::from).collect();
            let strings = Strings::default();
            self.m.import(&Tr(&strings), &mut self.s, &mut self.host, &mut self.out);
            if let Some(ask) = self.m.ask.take() {
                self.m.answer(ask, answer, &mut self.s, &mut self.host, &mut self.out);
            }
            self.m.load(&mut self.host, &self.s);
        }
        fn pods(&self) -> Vec<&str> {
            self.s.mounts.addons.iter().map(|a| a.name.as_str()).collect()
        }
    }

    #[test]
    fn presentation_slider_drag_list_and_radio_edit_actual_settings() {
        use egui::{Event,PointerButton,Pos2,RawInput,Rect};
        let mut b=Bench::new();
        b.import(&["MENU.POD"],true);
        assert_eq!(b.m.chosen().id(),"menudemo");
        let strings=Strings::default();
        let ctx=Context::default();
        fn draw(b:&mut Bench,ctx:&Context,strings:&Strings,events:Vec<Event>)->(Vec<(String,Pos2)>,Vec<Rect>){
            let mut out=ctx.run_pass(RawInput{events,screen_rect:Some(Rect::from_min_size(Pos2::ZERO,egui::vec2(900.,550.))),..Default::default()},|ctx|{
                egui::Area::new(Id::unique("menus-test")).fixed_pos(Pos2::ZERO).show(ctx,|ui|{
                    ui.set_min_width(680.);
                    b.m.configuration(ui,&Tr(strings),&mut b.s);
                });
            });
            out.textures_delta.clear();
            let mut texts=Vec::new();let mut rects=Vec::new();
            for shape in out.shapes {
                match shape.shape {
                    egui::Shape::Text(t)=>texts.push((t.galley.text().to_string(),t.pos+t.galley.size()*0.5)),
                    egui::Shape::Rect(r)=>rects.push(r.rect),
                    _=>{}
                }
            }
            (texts,rects)
        }
        draw(&mut b,&ctx,&strings,vec![]);
        let (texts,rects)=draw(&mut b,&ctx,&strings,vec![]);
        let y=texts.iter().find(|(s,_)|s=="Angle").unwrap().1.y;
        let track=rects.iter().filter(|r|r.width()>65. && r.height()<22. && (r.center().y-y).abs()<10.)
            .max_by(|a,b|a.width().total_cmp(&b.width())).unwrap_or_else(||panic!("No slider track at {y}: {rects:?}"));
        let from=Pos2::new(track.center().x,track.center().y);
        let to=Pos2::new(track.right()-3.,track.center().y);
        let btn=|pos,pressed|Event::PointerButton{pos,button:PointerButton::Primary,pressed,modifiers:Default::default()};
        draw(&mut b,&ctx,&strings,vec![Event::PointerMoved(from),btn(from,true)]);
        draw(&mut b,&ctx,&strings,vec![Event::PointerMoved(to)]);
        draw(&mut b,&ctx,&strings,vec![btn(to,false)]);
        let value=b.m.chosen().values(&b.s,None)["angle"].as_f64().unwrap();
        assert!(value>=37. && value<=40.,"slider drag did not increase numeric value: {value}");
        for (target,key) in [("List B","list"),("Radio B","radio")] {
            let (texts,_)=draw(&mut b,&ctx,&strings,vec![]);
            let pos=texts.iter().find(|(s,_)|s==target).unwrap_or_else(||panic!("Missing {target}: {texts:?}")).1;
            draw(&mut b,&ctx,&strings,vec![Event::PointerMoved(pos),btn(pos,true)]);
            draw(&mut b,&ctx,&strings,vec![Event::PointerMoved(pos),btn(pos,false)]);
            assert_eq!(b.m.chosen().values(&b.s,None)[key],"b","failed to select {target} via actual UI");
        }
    }

    #[test]
    fn an_import_is_on_chosen_and_mounted_and_a_file_without_an_extension_is_refused() {
        let mut b = Bench::new();
        b.s.disabled_extensions = vec!["grip".into()];
        b.import(&["GRIP.POD", "TRACK.POD"], true);
        assert_eq!(b.pods(), ["GRIP.POD"]);
        assert!(b.m.chosen().id() == "grip" && b.m.chosen().on(&b.s));
        assert_eq!(b.m.status, "TRACK.POD holds no extension. Tracks and trucks are added in the POD manager.");
        assert!(matches!(&b.out[..], [PanelAction::SetMounts(m), PanelAction::Remount] if m.addons.len() == 1));
    }

    #[test]
    fn a_newer_copy_replaces_the_older_only_when_agreed() {
        let mut b = Bench::new();
        b.import(&["GRIP.POD"], true);
        b.import(&["GRIP2.POD", "SLIP.POD"], false);
        assert_eq!(b.pods(), ["GRIP.POD", "SLIP.POD"]);
        b.import(&["GRIP2.POD"], true);
        assert_eq!(b.pods(), ["SLIP.POD", "GRIP2.POD"]);
    }

    #[test]
    fn switching_one_on_switches_off_what_it_does_not_run_beside_and_the_presets_all() {
        let mut b = Bench::new();
        b.import(&["GRIP.POD", "SLIP.POD", "OLD.POD"], true);
        for (id, off) in [("slip", "grip"), ("grip", "slip")] {
            b.m.selected = b.m.imported.iter().find(|i| i.id() == id).unwrap().key.clone();
            b.m.switch(&mut b.s, true);
            assert!(extension_enabled(&b.s, id) && !extension_enabled(&b.s, off));
        }
        let old = b.m.imported.iter().find(|i| i.id() == "old").unwrap();
        assert!(!old.on(&b.s) && old.problem().unwrap().english().contains("up to version 0.0.1"));
        b.m.mutators_off(&mut b.s, &mut b.host);
        assert!(["grip", "slip", "old"].iter().all(|id| !extension_enabled(&b.s, id)) && extension_enabled(&b.s, "tag"));
    }

    #[test]
    fn a_truck_keeps_settings_of_its_own_until_they_are_given_back() {
        let mut b = Bench::new();
        b.import(&["GRIP.POD"], true);
        let item = b.m.imported.iter().find(|i| i.id() == "grip").unwrap();
        item.set_own(&mut b.s, "BIGFOOT.TRK", "on", Some(Value::Bool(false)));
        assert_eq!(b.s.extension_trucks["grip"], serde_json::json!({ "BIGFOOT.TRK": { "on": false } }));
        let on = |b: &Bench, truck| item_of(b).values(&b.s, truck)["on"].clone();
        fn item_of(b: &Bench) -> &Item {
            b.m.imported.iter().find(|i| i.id() == "grip").unwrap()
        }
        assert_eq!([on(&b, None), on(&b, Some("BIGFOOT.TRK")), on(&b, Some("BEAR.TRK"))], [true, false, true].map(Value::Bool));
        b.m.imported.iter().find(|i| i.id() == "grip").unwrap().set_own(&mut b.s, "BIGFOOT.TRK", "on", None);
        assert!(b.s.extension_trucks.is_empty());
    }

    #[test]
    fn removing_says_what_else_goes_and_leaves_the_built_in_ones() {
        let mut b = Bench::new();
        let strings = Strings::default();
        b.import(&["GRIP.POD"], true);
        b.m.ask_remove(&Tr(&strings), &b.s, &mut b.host);
        let ask = b.m.ask.take().unwrap();
        assert!(matches!(&ask, Ask::Remove { text, .. } if text.contains("GRIP.POD") && text.contains("tracks: 2")));
        b.m.answer(ask, true, &mut b.s, &mut b.host, &mut b.out);
        b.m.load(&mut b.host, &b.s);
        assert!(b.pods().is_empty() && b.m.imported.is_empty() && b.m.chosen().built_in);
    }

    #[test]
    fn an_export_takes_the_players_settings_only_when_asked() {
        let mut b = Bench::new();
        let strings = Strings::default();
        b.import(&["GRIP.POD"], true);
        b.s.extensions.insert("grip".into(), serde_json::json!({ "n": 2 }));
        b.m.export(&Tr(&strings), &b.s, &mut b.host);
        assert_eq!(b.host.exported, Some(None));
        b.m.export_mine = true;
        b.m.export(&Tr(&strings), &b.s, &mut b.host);
        assert_eq!(b.host.exported, Some(Some(serde_json::json!({ "n": 2 }))));
    }

    #[test]
    fn the_list_is_by_name_and_a_built_in_mode_can_be_switched_off_and_on() {
        let mut b = Bench::new();
        b.import(&["GRIP.POD"], true);
        let strings = Strings::default();
        let names: Vec<String> = b.m.by_name(&Tr(&strings)).iter().map(|i| i.name(&Tr(&strings))).collect();
        assert_eq!(names[..6], ["Combat", "Cops & Robbers", "Deathmatch", "Freestyle", "grip", "Hockey"]);
        // A mode's length is the Races screen's alone.
        let keys = |id: &str| b.m.built_in.iter().find(|i| i.id() == id).unwrap().settings().iter().map(|s| s.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys("race-rumble"), ["variant", "minutes", "blocker"]);
        assert!(keys("tiny").is_empty() && !keys("combat").contains(&"laps".to_string()));
        b.m.selected = "tag".into();
        for on in [false, true] {
            b.m.switch(&mut b.s, on);
            assert!(b.m.chosen().built_in && b.m.chosen().on(&b.s) == on);
        }
    }

    /// Every extension's page, wide and narrow, in a race and out of one: drawn, and nothing asked for or changed.
    #[test]
    fn every_view_draws_and_changes_nothing() {
        let mut b = Bench::new();
        b.import(&["GRIP2.POD", "SLIP.POD", "OLD.POD"], true);
        b.out.clear();
        let strings = Strings::default();
        let before = b.s.clone();
        let keys: Vec<String> = b.m.all().map(|i| i.key.clone()).collect();
        for key in keys {
            for (width, in_race) in [(1000.0, false), (1000.0, true), (500.0, true), (500.0, false)] {
                b.m.selected = key.clone();
                b.m.shown_truck = [("grip".to_string(), "BIGFOOT.TRK".to_string())].into();
                let ctx = Context::default();
                for _ in 0..2 {
                    let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 500.0))), ..Default::default() };
                    let mut out = ctx.run_pass(input, |ctx| {
                        egui::Area::new(Id::unique("omc-ext-test")).show(ctx, |ui| {
                            ui.set_max_size(egui::vec2(width - 20.0, 480.0));
                            b.m.show(ui, &Tr(&strings), &mut b.s, &mut b.host, in_race, &mut b.out);
                        });
                    });
                    out.textures_delta.clear();
                }
            }
        }
        assert!(b.out.is_empty() && b.s == before);
    }
    #[test]
    fn conflicting_extension_key_requires_explicit_confirmation() {
        let mut bench = Bench::new();
        let original = bench.s.bindings.clone();
        assert_eq!(extension_key_conflicts(&bench.s, "Space"), vec!["Horn"]);
        let ask = || Ask::BindKey { id: "assist-demo".into(), key: "actionKey".into(), code: "Space".into(), text: "Share Space?".into() };
        bench.m.answer(ask(), false, &mut bench.s, &mut bench.host, &mut bench.out);
        assert!(bench.s.extensions.get("assist-demo").is_none());
        bench.m.answer(ask(), true, &mut bench.s, &mut bench.host, &mut bench.out);
        assert_eq!(bench.s.extensions["assist-demo"]["actionKey"], "Space");
        assert_eq!(bench.s.bindings, original);
    }

}
