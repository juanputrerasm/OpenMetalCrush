//! The in-game console (not the game's): a panel that drops from the top of the race, as in Quake III or Unreal
//! Tournament, for typing commands. Ports OpenMTM2 `src/ui/console.js` (`createConsole`, `CONSOLE_KEYS`,
//! `distanceCommand`) and the settings-only commands of `src/ui/screens/race.js`'s console (`fps`, `sound`, `music`).
//! The race's own commands (`laps`, `weather`, `truck`, `map`...) are registered by the race screen with `register`.
//!
//! The key left of 1 opens and closes it, whatever it types on the keyboard's layout; Escape closes it.
//!   Enter       runs the line
//!   Up, Down    the lines typed before
//!   Tab         completes the command's name, or its argument where the command offers a list
//! While it is open its keys do not reach the game (`is_open`).

use super::widgets::Tr;
use egui::{Context, Id, Key, Modifiers};
use omc_rules::settings::Settings;
use omc_rules::strings::Strings;
use std::collections::{BTreeMap, VecDeque};

/// The lines typed before that are kept (`HISTORY_MAX`).
pub const HISTORY_MAX: usize = 50;
/// The log's length.
const LOG_MAX: usize = 200;

/// The key left of 1 by its place on the keyboard (`KeyboardEvent.code`): "Backquote" on most keyboards, and
/// "IntlBackslash" for the same key on an ISO keyboard (`CONSOLE_KEYS`).
pub const CONSOLE_KEYS: [&str; 2] = ["Backquote", "IntlBackslash"];

/// What a command prints, or the error it says.
pub type CommandResult = Result<Option<String>, String>;

/// A command's body: the context, the words after its name, the rest of the line.
pub type RunFn<C> = Box<dyn FnMut(&mut C, &[&str], &str) -> CommandResult>;
/// A command's argument completion: the choices for what is typed.
pub type CompleteFn<C> = Box<dyn Fn(&C, &str) -> Vec<String>>;

/// A command (`{ usage, help, run, complete }`): `run` gets the words after the name and the rest of the line as typed.
pub struct Command<C> {
    pub usage: Option<String>,
    /// A message tag, shown through the message table.
    pub help: String,
    pub run: RunFn<C>,
    pub complete: Option<CompleteFn<C>>,
}

impl<C> Command<C> {
    pub fn new(usage: Option<&str>, help: &str, run: impl FnMut(&mut C, &[&str], &str) -> CommandResult + 'static) -> Command<C> {
        Command { usage: usage.map(String::from), help: help.into(), run: Box::new(run), complete: None }
    }

    pub fn with_complete(mut self, complete: impl Fn(&C, &str) -> Vec<String> + 'static) -> Command<C> {
        self.complete = Some(Box::new(complete));
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Echo,
    Error,
}

/// The console, over a context `C` its commands act on (the race screen's state).
pub struct Console<C> {
    commands: BTreeMap<String, Command<C>>,
    log: VecDeque<(String, Kind)>,
    input: String,
    /// Kept by the caller between races (`context.consoleHistory`): `history` and `set_history`.
    history: Vec<String>,
    at: usize,
    open: bool,
    greeted: bool,
    banner: Option<String>,
    /// A banner worked out when the console opens (console.js `banner()`, a function): the race's position and lap
    /// then, not at the race's start.
    live_banner: Option<Box<dyn Fn() -> String>>,
    focus: bool,
}

impl<C> Default for Console<C> {
    fn default() -> Self {
        Console::new(Vec::new(), None)
    }
}

impl<C> Console<C> {
    /// `banner` is printed the first time the console opens.
    pub fn new(history: Vec<String>, banner: Option<String>) -> Console<C> {
        let at = history.len();
        Console { commands: BTreeMap::new(), log: VecDeque::new(), input: String::new(), history, at, open: false, greeted: false, banner, live_banner: None, focus: false }
    }

    pub fn register(&mut self, name: &str, command: Command<C>) {
        self.commands.insert(name.to_lowercase(), command);
    }

    /// The registered commands' names (a network race keeps only some, ui/net-console.js `keepNetCommands`).
    pub fn registered(&self) -> Vec<String> {
        self.commands.keys().cloned().collect()
    }

    /// Take a command off (the race's, when the race is over).
    pub fn unregister(&mut self, name: &str) {
        self.commands.remove(&name.to_lowercase());
    }

    /// The text printed the first time the console opens; it greets again with it.
    pub fn set_banner(&mut self, banner: Option<String>) {
        self.banner = banner;
        self.live_banner = None;
        self.greeted = false;
    }

    /// As `set_banner`, the text made by `banner` as the console first opens.
    pub fn set_live_banner(&mut self, banner: impl Fn() -> String + 'static) {
        self.banner = None;
        self.live_banner = Some(Box::new(banner));
        self.greeted = false;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        if open && !self.greeted {
            self.greeted = true;
            let banner = match &self.live_banner {
                Some(f) => f(),
                None => self.banner.clone().unwrap_or_else(|| "Type help for commands".into()),
            };
            self.print(&banner, Kind::Plain);
        }
        if open {
            self.input.clear();
            self.focus = true;
        }
    }

    /// The console's own keys, given by the app before the game's (in the capture phase, `onKey`): the console key
    /// toggles it, Escape closes it. True when the key was the console's.
    pub fn on_key(&mut self, code: &str, ctrl: bool, alt: bool, meta: bool) -> bool {
        if CONSOLE_KEYS.contains(&code) && !ctrl && !alt && !meta {
            self.set_open(!self.open);
            return true;
        }
        if code == "Escape" && self.open {
            self.set_open(false);
            return true;
        }
        false
    }

    /// Print text, a line at a time (`print`).
    pub fn say(&mut self, text: &str) {
        self.print(text, Kind::Plain);
    }

    fn print(&mut self, text: &str, kind: Kind) {
        for line in text.split('\n') {
            self.log.push_back((line.to_string(), kind));
        }
        while self.log.len() > LOG_MAX {
            self.log.pop_front();
        }
    }

    fn names(&self) -> Vec<String> {
        let mut n: Vec<String> = self.commands.keys().cloned().chain(["help".to_string(), "clear".to_string()]).collect();
        n.sort();
        n.dedup();
        n
    }

    /// Run a line (`run`): echoed, kept in the history, then the command's answer or error printed.
    pub fn run(&mut self, cx: &mut C, line: &str, t: &Tr) {
        let text = line.trim();
        if text.is_empty() {
            return;
        }
        self.print(&format!("] {text}"), Kind::Echo);
        if self.history.last().map(String::as_str) != Some(text) {
            self.history.push(text.to_string());
        }
        if self.history.len() > HISTORY_MAX {
            self.history.remove(0);
        }
        self.at = self.history.len();
        let words: Vec<&str> = text.split_whitespace().collect();
        let name = words[0].to_lowercase();
        let rest = text[words[0].len()..].trim();
        if !self.commands.contains_key(&name) {
            match name.as_str() {
                "help" => {
                    let lines: Vec<String> = self
                        .names()
                        .iter()
                        .map(|n| {
                            let (usage, help) = match self.commands.get(n) {
                                Some(c) => (c.usage.clone().unwrap_or_else(|| n.clone()), t.s(&c.help)),
                                None if n == "help" => (n.clone(), t.s("lists the commands")),
                                None => (n.clone(), t.s("empties the console")),
                            };
                            format!("{usage:<22} {help}")
                        })
                        .collect();
                    let said = lines.join("\n");
                    self.print(&said, Kind::Plain);
                }
                "clear" => self.log.clear(),
                _ => {
                    let said = t.a("Unknown command \"<<1>>\". Type help.", &[words[0]]);
                    self.print(&said, Kind::Error);
                }
            }
            return;
        }
        let command = self.commands.get_mut(&name).expect("registered");
        match (command.run)(cx, &words[1..], rest) {
            Ok(Some(said)) if !said.is_empty() => self.print(&said, Kind::Plain),
            Ok(_) => {}
            Err(e) => self.print(&e, Kind::Error),
        }
    }

    /// Complete the word being typed (`complete`): the longest common start of what fits, and the choices when there
    /// are several.
    pub fn complete(&mut self, cx: &C) {
        let text = self.input.clone();
        let (prefix, options, head) = match text.find(' ') {
            None => (text.clone(), self.names(), String::new()),
            Some(space) => {
                let Some(complete) = self.commands.get(&text[..space].to_lowercase()).and_then(|c| c.complete.as_ref()) else { return };
                let prefix = text[space + 1..].to_string();
                (prefix.clone(), complete(cx, &prefix), text[..space + 1].to_string())
            }
        };
        let lower = prefix.to_lowercase();
        let fits: Vec<String> = options.into_iter().filter(|o| o.to_lowercase().starts_with(&lower)).collect();
        let Some(first) = fits.first() else { return };
        let mut common = first.clone();
        for o in &fits {
            while !o.to_lowercase().starts_with(&common.to_lowercase()) {
                common.pop();
            }
        }
        self.input = if fits.len() == 1 { format!("{head}{}{}", fits[0], if head.is_empty() { " " } else { "" }) } else { format!("{head}{common}") };
        if fits.len() > 1 {
            let list = fits.join("   ");
            self.print(&list, Kind::Plain);
        }
    }

    /// Draw it while open: the log and the line, across the top of the screen.
    pub fn show(&mut self, ctx: &Context, strings: &Strings, cx: &mut C) {
        if !self.open {
            return;
        }
        let t = Tr(strings);
        // Tab and the arrows are the console's, not egui's focus keys.
        let (tab, up, down) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Tab), i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown)));
        if up && self.at > 0 {
            self.at -= 1;
            self.input = self.history[self.at].clone();
        }
        if down {
            self.at = (self.at + 1).min(self.history.len());
            self.input = self.history.get(self.at).cloned().unwrap_or_default();
        }
        if tab {
            self.complete(cx);
        }
        let height = (ctx.content_rect().height() * 0.45).max(120.0);
        let mut run = None;
        let width = ctx.content_rect().width();
        egui::Area::new(Id::unique("omc-console")).fixed_pos(egui::Pos2::ZERO).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::new().fill(egui::Color32::from_black_alpha(215)).inner_margin(8.0).show(ui, |ui| {
                ui.set_min_size(egui::vec2(width - 16.0, height - 16.0));
                ui.set_max_size(egui::vec2(width - 16.0, height - 16.0));
                let line_h = ui.text_style_height(&egui::TextStyle::Monospace) + 8.0;
                egui::ScrollArea::vertical().max_height(height - 16.0 - line_h).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                    for (line, kind) in &self.log {
                        let text = egui::RichText::new(line).monospace();
                        ui.label(match kind {
                            Kind::Plain => text.color(egui::Color32::from_gray(220)),
                            Kind::Echo => text.color(egui::Color32::from_rgb(160, 200, 255)),
                            Kind::Error => text.color(egui::Color32::from_rgb(255, 120, 110)),
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.monospace("]");
                    let edit = egui::TextEdit::singleline(&mut self.input).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).frame(egui::Frame::NONE).hint_text(t.s("Console"));
                    let r = ui.add(edit);
                    if self.focus {
                        r.request_focus();
                        self.focus = false;
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        run = Some(std::mem::take(&mut self.input));
                        r.request_focus();
                    }
                });
            });
        });
        if let Some(line) = run {
            self.run(cx, &line, &t);
        }
    }
}

/// What the settings commands need of the screen that has the console.
pub trait ConsoleSettings {
    fn settings(&mut self) -> &mut Settings;
    /// Store the settings (and put the volumes and the counter to use).
    fn save(&mut self);
    /// The music level before `music 0`, to give back with `music 1` (`context.musicLevelBefore`).
    fn music_before(&mut self) -> &mut Option<f64>;
}

/// `0`/`1`, `on`/`off`.
fn on_off(word: Option<&&str>) -> Option<bool> {
    match word.map(|w| w.to_lowercase()).as_deref() {
        Some("1" | "on") => Some(true),
        Some("0" | "off") => Some(false),
        _ => None,
    }
}

fn said(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

/// The `distance` command, the same in a race and in a fly-by (`distanceCommand`): how far the world is drawn, in
/// terrain cells of 32 ft.
pub fn distance_command<C: ConsoleSettings>() -> Command<C> {
    Command::new(Some("distance <16-256>"), "how far the world is drawn, in terrain cells of 32 ft (128 is the standard)", |cx: &mut C, args, _| {
        let now = cx.settings().draw_cells.clamp(16, 256);
        let cells = args.first().and_then(|w| w.parse::<f64>().ok()).filter(|v| v.is_finite()).map(|v| v.trunc());
        let Some(cells) = cells else {
            return Ok(Some(format!("Usage: distance <16-256>. Now {now} cells ({} ft).", now * 32)));
        };
        let cells = (cells.clamp(16.0, 256.0)) as u32;
        cx.settings().draw_cells = cells;
        cx.save();
        Ok(Some(format!("Draw distance: {cells} cells ({} ft).", cells * 32)))
    })
}

/// The race console's settings-only commands: `fps`, `sound`, `music` and `distance`.
pub fn register_settings_commands<C: ConsoleSettings + 'static>(console: &mut Console<C>) {
    console.register(
        "fps",
        Command::new(Some("fps <0|1>"), "the FPS counter on or off", |cx: &mut C, args, _| {
            let Some(on) = on_off(args.first()) else { return Ok(Some(format!("Usage: fps <0|1>. Now {}.", said(cx.settings().fps_counter)))) };
            cx.settings().fps_counter = on;
            cx.save();
            Ok(Some(format!("FPS counter {}.", said(on))))
        }),
    );
    console.register(
        "sound",
        Command::new(Some("sound <0|1>"), "all sound on or off", |cx: &mut C, args, _| {
            let Some(on) = on_off(args.first()) else { return Ok(Some(format!("Usage: sound <0|1>. Now {}.", said(!cx.settings().sound.muted)))) };
            cx.settings().sound.muted = !on;
            cx.save();
            Ok(Some(format!("Sound {}.", said(on))))
        }),
    );
    console.register(
        "music",
        Command::new(Some("music <0|1>"), "the music on or off", |cx: &mut C, args, _| {
            let level = cx.settings().sound.music;
            let Some(on) = on_off(args.first()) else { return Ok(Some(format!("Usage: music <0|1>. Now {}.", said(level > 0.0)))) };
            if !on && level > 0.0 {
                *cx.music_before() = Some(level);
            }
            let back = cx.music_before().unwrap_or(0.8);
            cx.settings().sound.music = if on { if level > 0.0 { level } else { back } } else { 0.0 };
            cx.save();
            Ok(Some(format!("Music {}.", said(on))))
        }),
    );
    console.register("distance", distance_command());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Cx {
        settings: Settings,
        saved: u32,
        before: Option<f64>,
    }

    impl ConsoleSettings for Cx {
        fn settings(&mut self) -> &mut Settings {
            &mut self.settings
        }
        fn save(&mut self) {
            self.saved += 1;
        }
        fn music_before(&mut self) -> &mut Option<f64> {
            &mut self.before
        }
    }

    fn console() -> Console<Cx> {
        let mut c = Console::new(Vec::new(), Some("OMC".into()));
        register_settings_commands(&mut c);
        c.register("weather", Command::new(Some("weather <n>"), "changes the weather", |_, _, _| Ok(None)).with_complete(|_, _| vec!["clear".into(), "cloudy".into(), "rain".into()]));
        c
    }

    fn last(c: &Console<Cx>) -> &str {
        &c.log.back().unwrap().0
    }

    #[test]
    fn the_console_key_toggles_it_and_greets_once() {
        let mut c = console();
        assert!(!c.on_key("Backquote", true, false, false), "with Ctrl it is not the console's");
        assert!(c.on_key("IntlBackslash", false, false, false));
        assert!(c.is_open());
        assert_eq!(last(&c), "OMC");
        assert!(c.on_key("Escape", false, false, false));
        assert!(!c.on_key("Escape", false, false, false));
        c.set_open(true);
        assert_eq!(c.log.len(), 1);
    }

    #[test]
    fn commands_run_print_and_keep_the_history() {
        let mut c = console();
        let mut cx = Cx::default();
        let t = Tr(&Strings::default());
        c.run(&mut cx, "distance 999", &t);
        assert_eq!(cx.settings.draw_cells, 256);
        assert_eq!(last(&c), "Draw distance: 256 cells (8192 ft).");
        c.run(&mut cx, "distance", &t);
        assert!(last(&c).starts_with("Usage: distance <16-256>. Now 256"));
        c.run(&mut cx, "music 0", &t);
        assert_eq!(cx.settings.sound.music, 0.0);
        c.run(&mut cx, "music 1", &t);
        assert_eq!(cx.settings.sound.music, 0.8);
        c.run(&mut cx, "fps on", &t);
        assert!(cx.settings.fps_counter);
        c.run(&mut cx, "sound 0", &t);
        assert!(cx.settings.sound.muted);
        c.run(&mut cx, "nope", &t);
        assert_eq!(last(&c), "Unknown command \"nope\". Type help.");
        c.run(&mut cx, "help", &t);
        assert!(c.log.iter().any(|(l, _)| l.starts_with("distance <16-256>")));
        c.run(&mut cx, "clear", &t);
        assert!(c.log.is_empty());
        assert_eq!(c.history().len(), 9);
        assert_eq!(cx.saved, 5);
    }

    #[test]
    fn tab_completes_names_and_arguments() {
        let mut c = console();
        let cx = Cx::default();
        c.input = "di".into();
        c.complete(&cx);
        assert_eq!(c.input, "distance ");
        c.input = "weather c".into();
        c.complete(&cx);
        assert_eq!(c.input, "weather cl");
        assert_eq!(last(&c), "clear   cloudy");
        c.input = "weather r".into();
        c.complete(&cx);
        assert_eq!(c.input, "weather rain");
    }
}
