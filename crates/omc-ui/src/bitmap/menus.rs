//! The screen stack and the ways between screens, ported from OpenMTM2 `src/app/router.js` (`go`, `back`), the bottom
//! bar's `navigate` of `src/ui/frame.js`, and `goRace`, `goDemo` and `spectatorField` of `src/app/flow.js`.
//!
//! Going to a screen replaces the current one (it is made afresh); `back` returns to the previous one. The race itself,
//! its loading board and the results' coming back are the app's (`openmetalcrush::screens`).

use super::context::{MenuAction, MenuContext, RaceRequest};
use super::screens::{self, Screen};
use super::stage::BarAction;
use super::ui::{colors, ButtonStyle, FontKind, Ui};
use omc_rules::demo_pick::pick_demo_race;
use omc_rules::extensions;

/// The screens (main.js `screens`).
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    Start,
    Drivers,
    Races,
    Garage,
    Results,
    /// The Hall of Fame; `track` opens its board for a track file, `selected` highlights that row (a race's new place).
    Hall { track: Option<String>, selected: Option<usize> },
    About,
    Manual { topic: Option<String> },
    Tournament,
    DragEvent,
    /// Connect (`net-connect`): online rooms or a classic game.
    NetConnect,
    /// A room server's rooms (`rooms`); `invite` an invite link's `(code, server)`, joined at once.
    Rooms { invite: Option<(String, String)> },
    /// The game this player is in (`multiplayer`).
    Multiplayer,
    /// The room's drag weekend (`net-weekend`).
    NetWeekend,
}

/// What a screen's frame leads to.
#[derive(Debug, Clone, PartialEq)]
pub enum Nav {
    Stay,
    Go(Route),
    Replace(Route),
    Back,
    Bar(BarAction),
    /// Start the race chosen on the Races screen (the bar's GO, the Garage's GO).
    Race,
    Demo,
}

/// The menus: the stack of routes and the screen on top.
pub struct Menus {
    stack: Vec<Route>,
    screen: Box<dyn Screen>,
    pub ui: super::ui::UiState,
    /// A message over the screen (`showAlert`), and a question with its race (`showConfirm`, the spectator warning).
    alert: Option<String>,
    confirm: Option<(String, RaceRequest)>,
    /// The question whether to quit the game (the stage's X or Escape; OMC only: the browser has no quit).
    quit_ask: bool,
    /// The demo just shown, for the next one to avoid.
    pub last_demo: Option<String>,
}

pub const SPECTATOR_WARNING: &str = "Spectator mode is on: the computer trucks race and you watch. You will not drive.\n\nStart the race?";

impl Menus {
    pub fn new(first: Route, ctx: &mut MenuContext) -> Menus {
        let screen = screens::make(&first, ctx);
        Menus { stack: vec![first], screen, ui: Default::default(), alert: None, confirm: None, quit_ask: false, last_demo: None }
    }

    pub fn route(&self) -> &Route {
        self.stack.last().expect("a screen")
    }

    /// `router.go`: the screen on top of the stack, or in place of the current one. Replacing a screen with the one
    /// already beneath it keeps a single copy instead of stacking duplicates (the Winner's Circle's Continue back to
    /// Races, or Hall under Hall after a race started from it).
    pub fn go(&mut self, route: Route, replace: bool, ctx: &mut MenuContext) {
        if replace {
            self.stack.pop();
            if self.stack.last() == Some(&route) {
                self.screen = screens::make(&route, ctx);
                self.ui.reset();
                return;
            }
        }
        self.screen = screens::make(&route, ctx);
        self.stack.push(route);
        self.ui.reset();
    }

    /// Drops the stack and shows `route` alone: the app resets the menus behind a race that started outside the normal
    /// Races flow (a Hall of Fame ghost race), so the Winner's Circle and its links lead back to the normal screens.
    pub fn reset_to(&mut self, route: Route, ctx: &mut MenuContext) {
        self.stack.clear();
        self.screen = screens::make(&route, ctx);
        self.stack.push(route);
        self.ui.reset();
    }

    /// The screen made again where it is, with the parameters it was opened with (options-panel.js `redraw` after a
    /// new language or wording: `router.go(current.name, current.params, { replace: true })`).
    pub fn refresh(&mut self, ctx: &mut MenuContext) {
        let route = self.route().clone();
        self.screen = screens::make(&route, ctx);
        self.ui.reset();
    }

    /// `router.back`: the screen before, made afresh with the parameters it was opened with.
    pub fn back(&mut self, ctx: &mut MenuContext) {
        if self.stack.len() < 2 {
            return;
        }
        self.stack.pop();
        let route = self.stack.last().cloned().expect("a screen");
        self.screen = screens::make(&route, ctx);
        self.ui.reset();
    }

    /// Escape: the Start screen alone on the stack; on the Start screen, the question whether to quit (OMC only).
    fn home(&mut self, ctx: &mut MenuContext) {
        if self.stack.len() == 1 && self.stack[0] == Route::Start {
            self.quit_ask = true;
            return;
        }
        self.stack.clear();
        self.go(Route::Start, false, ctx);
    }

    /// The results came: the Winner's Circle on top of the menus the race left from.
    pub fn show_results(&mut self, ctx: &mut MenuContext) {
        self.go(Route::Results, false, ctx);
    }

    /// Show a message over the screen until OK (a screen's `showAlert`, or the app's own).
    pub fn alert(&mut self, text: impl Into<String>) {
        self.alert = Some(text.into());
    }

    /// One frame of the menus.
    pub fn frame(&mut self, ui: &mut Ui, ctx: &mut MenuContext) {
        let modal = self.alert.is_some() || self.confirm.is_some() || self.quit_ask;
        // The screen under a box takes no input, its own dialogs' Escape neither.
        let back = ui.back;
        ui.held = modal;
        ui.back = back && !modal;
        let nav = self.screen.ui(ui, ctx);
        ui.held = false;
        if modal {
            ui.back = back;
        }
        // The stage's X on any screen (OMC only): the question whether to quit.
        if std::mem::take(&mut ui.quit) && !modal {
            self.quit_ask = true;
            return;
        }
        if ui.back && !modal {
            ui.back = false;
            let escape = std::mem::take(&mut ui.escape);
            if !self.screen.back(ctx) {
                // Escape (OMC only, user 2026-11-30): home to the Start screen, and there the question whether to quit.
                // Not in a network game, where the screens' own way back leaves it properly.
                if escape && ctx.net.game.is_none() {
                    self.home(ctx);
                } else {
                    self.back(ctx);
                }
                return;
            }
        }
        ui.blocked = false;
        // A message a screen asked for is shown here (`showAlert`).
        if let Some(i) = ctx.actions.iter().position(|a| matches!(a, MenuAction::Alert(_))) {
            if let MenuAction::Alert(m) = ctx.actions.remove(i) {
                self.alert = Some(m);
            }
        }
        if let Some(m) = self.alert.clone() {
            if modal_box(ui, ctx.strings, &m, &["OK"]) == Some(0) {
                self.alert = None;
            }
            return;
        }
        if self.quit_ask {
            let question = ctx.t("Quit <<1>>?", &[ctx.product.0]);
            match modal_box(ui, ctx.strings, &question, &["Cancel", "Quit"]) {
                Some(1) => {
                    self.quit_ask = false;
                    ctx.actions.push(MenuAction::Quit);
                }
                Some(_) => self.quit_ask = false,
                None => {}
            }
            return;
        }
        if let Some((m, req)) = self.confirm.clone() {
            match modal_box(ui, ctx.strings, &ctx.tr(&m), &["Cancel", "OK"]) {
                Some(1) => {
                    self.confirm = None;
                    ctx.actions.push(MenuAction::StartRace(req));
                }
                Some(_) => self.confirm = None,
                None => {}
            }
            return;
        }
        self.apply(nav, ctx);
    }

    fn apply(&mut self, nav: Nav, ctx: &mut MenuContext) {
        match nav {
            Nav::Stay => {}
            Nav::Go(r) => self.go(r, false, ctx),
            Nav::Replace(r) => self.go(r, true, ctx),
            Nav::Back => self.back(ctx),
            Nav::Race => self.go_race(ctx),
            Nav::Demo => self.go_demo(ctx),
            Nav::Bar(a) => self.navigate(a, ctx),
        }
    }

    /// frame.js `navigate`.
    fn navigate(&mut self, action: BarAction, ctx: &mut MenuContext) {
        use BarAction::*;
        match action {
            Back => self.back(ctx),
            // In a network game GO, Race Again and Continue lead to the Multiplayer screen (frame.js `navigate`).
            Go | Again | Continue if ctx.net.game.is_some() => self.go(Route::Multiplayer, true, ctx),
            Go | Again => self.go_race(ctx),
            Multi => self.go(if ctx.net.game.is_some() { Route::Multiplayer } else { Route::NetConnect }, true, ctx),
            Continue => self.go(Route::Races, true, ctx),
            Demo => self.go_demo(ctx),
            Web => ctx.actions.push(MenuAction::OpenUrl("https://mtm2.com/".into())),
            Manual => self.go(Route::Manual { topic: None }, false, ctx),
            Replay => {
                if ctx.results.is_some_and(|r| r.replay) {
                    ctx.actions.push(MenuAction::InstantReplay);
                }
            }
            Tournament => self.go(Route::Tournament, true, ctx),
            Drivers => self.go(Route::Drivers, true, ctx),
            Garage => self.go(Route::Garage, true, ctx),
            Hall => {
                let (track, selected) = match ctx.results.and_then(|r| r.hall.as_ref()) {
                    Some(focus) => (Some(focus.track.clone()), Some(focus.selected)),
                    None => (None, None),
                };
                self.go(Route::Hall { track, selected }, true, ctx);
            }
            Races => self.go(Route::Races, true, ctx),
        }
    }

    /// `goRace`: the race last chosen on the Races screen, the current driver's truck and Garage setup.
    pub fn go_race(&mut self, ctx: &mut MenuContext) {
        let Some(cfg) = ctx.race_config.clone() else {
            return self.go(Route::Races, true, ctx);
        };
        let track = ctx.catalog.track(&cfg.track).cloned();
        // Fly-by (`ui/screens/fly-by.js`): the track with no truck on it and a camera to fly through it.
        if cfg.game_mode == "flyby" {
            ctx.actions.push(MenuAction::FlyBy { track: cfg.track.clone(), weather: cfg.weather });
            return;
        }
        let truck = ctx.player_truck();
        let (Some(track), Some(truck)) = (track, truck) else {
            return self.go(Route::Races, true, ctx);
        };
        // The extension mode the race plays (`resolveGameMode`): a party mode the track cannot take (Combat on a drag
        // strip) is not started as some other race, and one not ported yet is not started at all.
        let game_mode = extensions::resolve_game_mode(&cfg.game_mode, &track).filter(|id| extensions::is_ported(id));
        if !cfg.playable || (extensions::is_extension_mode(&cfg.game_mode) && game_mode.is_none()) {
            return self.go(Route::Races, true, ctx);
        }
        let extension = game_mode.and_then(extensions::extension_by_id);
        // A mode driven alone (Time Attack): no opponents and nothing to watch, whatever an older choice kept.
        let solo = extensions::solo_extension(extension);
        let driver = ctx.data.profiles.current_driver().clone();
        // Spectator mode (`spectatorField`): the computer's trucks alone, watched. Not in free roam, unless a party mode
        // makes a race on it.
        let field: Vec<String> = cfg.opponents.iter().filter(|f| ctx.catalog.trucks.iter().any(|t| !t.hidden && &t.file == *f)).cloned().collect();
        let watching = !solo && cfg.spectator && ((!cfg.free_roam && !track.free_roam_only) || extension.is_some()) && !field.is_empty();
        // A mode that needs more trucks than were picked (two at least) is not started.
        if let Some(short) = extensions::entrants_shortfall(extension, if watching { field.len() } else { cfg.opponents.len() }, watching) {
            let name = extension.map_or("", |e| e.name);
            ctx.actions.push(MenuAction::Alert(ctx.t("<<1>> needs <<2>> trucks at least. Pick computer opponents on the Races screen.", &[&ctx.tr(name), &short.to_string()])));
            return self.go(Route::Races, true, ctx);
        }
        let game_mode = game_mode.unwrap_or("").to_string();
        if watching {
            if let Some((first, rest)) = field.split_first() {
                let req = RaceRequest {
                    track: track.key().to_string(),
                    mode: cfg.mode.clone(),
                    laps: cfg.laps,
                    difficulty: cfg.difficulty,
                    opponents: rest.to_vec(),
                    weather: cfg.weather,
                    free_roam: false,
                    truck: first.clone(),
                    setup: None,
                    demo: false,
                    spectator: true,
                    tournament: false,
                    ai_speed: None,
                    drag: None,
                    net: None,
                    game_mode: game_mode.clone(),
                    ghost: None,
                };
                self.confirm = Some((SPECTATOR_WARNING.into(), req));
                return;
            }
        }
        // An extension's laps are its declared length (or its `fixedLaps`: Time Attack's run until End Race), and it never
        // runs as free roam.
        ctx.actions.push(MenuAction::StartRace(RaceRequest {
            track: track.key().to_string(),
            mode: cfg.mode.clone(),
            laps: extension.and_then(|e| e.fixed_laps).unwrap_or(cfg.laps),
            difficulty: cfg.difficulty,
            opponents: if solo { extensions::opponents_for(extension, &cfg.opponents) } else { cfg.opponents.clone() },
            weather: cfg.weather,
            free_roam: game_mode.is_empty() && (cfg.free_roam || track.free_roam_only),
            truck,
            setup: Some(driver.garage),
            demo: false,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: None,
            game_mode,
            ghost: None,
        }));
    }

    /// `goDemo`: a Circuit or a Rally at random, every truck driving itself, watched from the RaceCam.
    pub fn go_demo(&mut self, ctx: &mut MenuContext) {
        let s = &ctx.data.settings;
        let own = (!s.opponent_trucks.is_empty()).then(|| s.opponent_trucks.clone());
        let last = ctx.data.profiles.current_driver().last_truck.clone();
        let pick = pick_demo_race(&ctx.catalog.tracks, &ctx.catalog.trucks, Some(s.default_opponents as usize), own.as_deref(), last.as_deref(), self.last_demo.as_deref(), ctx.random);
        let Some(p) = pick else { return };
        self.last_demo = Some(p.track.key().to_string());
        ctx.actions.push(MenuAction::StartRace(RaceRequest {
            track: p.track.key().to_string(),
            mode: p.track.race_type.clone(),
            laps: s.race_length(&p.track.race_type, p.track.default_laps),
            difficulty: 1,
            opponents: p.opponents.clone(),
            weather: Some(0),
            free_roam: false,
            truck: p.truck.clone(),
            setup: None,
            demo: true,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: None,
            game_mode: String::new(),
            ghost: None,
        }));
    }
}

/// A message box over the screen (`ui/dialogs.js`): the text and its buttons (tags, `t(b.label)`); the one pressed. B
/// or Escape is the first button (Cancel or OK).
pub fn modal_box(ui: &mut Ui, strings: &omc_rules::strings::Strings, message: &str, buttons: &[&str]) -> Option<usize> {
    ui.fill([0.0, 0.0, 640.0, 480.0], [0, 0, 0, 140]);
    // 400 x 180 as dialogs.js, taller for a longer message (centred, up to the screen's height less a margin).
    let lh = ui.line_height(FontKind::Body) + 2.0;
    let text_h: f32 = message.split('\n').map(|p| ui.wrap(FontKind::Body, p, 368.0).len().max(1) as f32 * lh + 4.0).sum();
    let h = (text_h + 14.0 + 54.0).clamp(180.0, 440.0);
    let r = [120.0, (480.0 - h) / 2.0, 400.0, h];
    ui.fill(r, [0x17, 0x1c, 0x21, 250]);
    ui.frame_rect(r, [0xf2, 0xa5, 0x16, 255]);
    let mut y = r[1] + 14.0;
    for para in message.split('\n') {
        y += ui.paragraph(FontKind::Body, [r[0] + 16.0, y, r[2] - 32.0, r[1] + r[3] - 50.0 - y], para, colors::TEXT) + 4.0;
    }
    let mut pressed = None;
    let n = buttons.len() as f32;
    for (i, b) in buttons.iter().enumerate() {
        let w = 90.0;
        let x = r[0] + r[2] - 16.0 - (n - i as f32) * (w + 8.0) + 8.0;
        let style = if i + 1 == buttons.len() { ButtonStyle::Primary } else { ButtonStyle::Normal };
        if ui.button(&format!("modal.{i}"), [x, r[1] + r[3] - 40.0, w, 26.0], &strings.tr(b), style, true) {
            pressed = Some(i);
        }
    }
    if !ui.has_focus() {
        ui.request_focus(&format!("modal.{}", buttons.len() - 1));
    }
    if ui.back {
        ui.back = false;
        pressed = Some(0);
    }
    pressed
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::context::{HallFocus, RaceResults};
    use crate::bitmap::net::NetView;
    use crate::bitmap::screens::net_kit::test_support::Harness;

    #[test]
    fn the_halls_bar_opens_on_a_race_s_new_place() {
        let mut h = Harness::new();
        h.results = Some(RaceResults {
            request: RaceRequest {
                track: "TPARK.SIT".into(), mode: "circuit".into(), laps: 1, difficulty: 1, opponents: Vec::new(), weather: Some(0),
                free_roam: false, truck: "BIGFOOT.TRK".into(), setup: None, demo: false, spectator: false, tournament: false,
                ai_speed: None, drag: None, net: None, game_mode: String::new(), ghost: None,
            },
            rows: Vec::new(),
            replay: false,
            note: None,
            hall: Some(HallFocus { track: "TPARK.SIT".into(), selected: 4 }),
            mutators: Vec::new(),
        });
        let net = NetView::default();
        let mut menus = h.with(&net, |ctx| Menus::new(Route::Results, ctx)).0;
        h.with(&net, |ctx| menus.navigate(BarAction::Hall, ctx));
        assert_eq!(menus.route(), &Route::Hall { track: Some("TPARK.SIT".into()), selected: Some(4) });
    }

    /// The question whether to quit has every click, over the Races screen's picture and over the track's details.
    #[test]
    fn the_quit_question_comes_before_the_screens_own_dialogs() {
        use crate::bitmap::draw::DrawList;
        use crate::bitmap::ui::{Fonts, Input, Skin, StageMap, Ui, UiState};
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack { file: "a.sit".into(), name: "Farm Road".into(), game: "MTM2".into(), race_type: "circuit".into(), default_laps: 3, ..Default::default() });
        let net = NetView::default();
        let mut menus = h.with(&net, |ctx| Menus::new(Route::Races, ctx)).0;
        let mut state = UiState::default();
        let mut now = 1000.0;
        let mut frame = |h: &mut Harness, menus: &mut Menus, click: Option<[f32; 2]>| {
            now += 16.0;
            let input = Input { pointer: click, pressed: click.is_some(), now_ms: now, ..Default::default() };
            let (fonts, mut out) = (Fonts::default(), DrawList::default());
            h.with(&net, |ctx| {
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Modern);
                menus.frame(&mut ui, ctx);
                ui.finish();
            });
            out.texts
        };
        let details = |texts: &[String]| texts.iter().any(|t| t == "Monster Truck Madness 2");
        frame(&mut h, &mut menus, None);
        menus.quit_ask = true;
        frame(&mut h, &mut menus, None);
        // Cancel lies over the track's picture: it closes the question and opens nothing.
        frame(&mut h, &mut menus, Some([355.0, 303.0]));
        assert!(!menus.quit_ask);
        assert!(!details(&frame(&mut h, &mut menus, None)));
        // The picture opens the details; over them the question still has the click, and they stay.
        frame(&mut h, &mut menus, Some([400.0, 100.0]));
        assert!(details(&frame(&mut h, &mut menus, None)));
        menus.quit_ask = true;
        frame(&mut h, &mut menus, None);
        frame(&mut h, &mut menus, Some([500.0, 434.0])); // the details' Close
        assert!(menus.quit_ask && details(&frame(&mut h, &mut menus, None)));
        frame(&mut h, &mut menus, Some([355.0, 303.0]));
        assert!(!menus.quit_ask && details(&frame(&mut h, &mut menus, None)));
    }

    #[test]
    fn the_results_links_do_not_stack_duplicates_after_a_hall_ghost_race() {
        let mut h = Harness::new();
        let net = NetView::default();
        // A ghost race resets the menus behind it to Races; the Winner's Circle comes on top of that.
        let mut m = h.with(&net, |ctx| {
            let mut m = Menus::new(Route::Races, ctx);
            m.go(Route::Hall { track: Some("TPARK.SIT".into()), selected: None }, false, ctx);
            m.reset_to(Route::Races, ctx);
            m.go(Route::Results, false, ctx);
            m
        }).0;
        // Winner's Circle's Hall of Fame button, then Hall's Continue (Back): back to Races, not a second Hall.
        h.with(&net, |ctx| m.navigate(BarAction::Hall, ctx));
        assert_eq!(m.route(), &Route::Hall { track: None, selected: None });
        assert_eq!(m.stack, vec![Route::Races, Route::Hall { track: None, selected: None }]);
        h.with(&net, |ctx| m.navigate(BarAction::Back, ctx));
        assert_eq!(m.route(), &Route::Races);
        assert_eq!(m.stack, vec![Route::Races]);
        // Winner's Circle's Continue replaces its screen with Races without stacking another Races.
        let mut m = h.with(&net, |ctx| {
            let mut m = Menus::new(Route::Races, ctx);
            m.go(Route::Results, false, ctx);
            m
        }).0;
        h.with(&net, |ctx| m.navigate(BarAction::Continue, ctx));
        assert_eq!(m.route(), &Route::Races);
        assert_eq!(m.stack, vec![Route::Races]);
    }
}
