//! What the three multiplayer screens (`net_connect`, `rooms`, `multiplayer`) draw alike: the cards' headings and
//! rows (OpenMTM2 `styles/screens.css`, `.net-card h2`, `.net-card h3`, `.net-field`, `.net-message`), a text box that
//! tells when Enter was pressed in it (the pages' `keydown` Enter handlers), and the padlock and speaker marks that
//! stand for the pages' emoji (the menus' fonts have no emoji).

use crate::bitmap::nav::{NavPress, Rect};
use crate::bitmap::ui::{colors, FontKind, Key, Ui};

/// `.net-card h2` (bold, `margin: 2px 0 4px`); `big` is `.net-card-main h2` (1.3 em). Returns the height used.
pub fn heading(ui: &mut Ui, x: f32, y: f32, text: &str, big: bool) -> f32 {
    let font = if big { FontKind::PxBold(17) } else { FontKind::PxBold(15) };
    ui.text(font, x, y + 2.0, text, colors::WHITE);
    ui.line_height(font) + 6.0
}

/// `.net-card h3`: 13 px bold `#f2c14e`, `margin: 6px 0 4px`. Returns the height used.
pub fn subheading(ui: &mut Ui, x: f32, y: f32, text: &str) -> f32 {
    ui.text(FontKind::PxBold(13), x, y + 6.0, text, colors::GOLD);
    ui.line_height(FontKind::PxBold(13)) + 10.0
}

/// A `.net-field` label left of its control, centred down `r`; returns the label's width with the 6 px gap.
pub fn label(ui: &mut Ui, x: f32, r_y: f32, h: f32, text: &str) -> f32 {
    let lh = ui.line_height(FontKind::Body);
    ui.text(FontKind::Body, x, (r_y + (h - lh) / 2.0).round(), text, colors::TEXT);
    ui.text_width(FontKind::Body, text) + 6.0
}

/// `.net-message`: the line under the cards, red for an error.
pub fn message(ui: &mut Ui, x: f32, y: f32, w: f32, message: Option<&(String, bool)>) {
    if let Some((text, error)) = message {
        ui.paragraph(FontKind::Body, [x, y, w, 40.0], text, if *error { colors::ERROR } else { colors::TEXT });
    }
}

/// A text box (`ui.text_field`) and whether Enter was pressed in it this frame (its `keydown` Enter): the box keeps
/// what was typed, then the screen acts on it.
pub fn field_entered(ui: &mut Ui, key: &str, r: Rect, value: &mut String, max: usize) -> bool {
    let editing = ui.editing_text(key).is_some();
    let enter = ui.input.keys.contains(&Key::Nav(NavPress::Accept));
    ui.text_field(key, r, value, max);
    editing && enter && ui.editing_text(key).is_none()
}

/// The padlock of a room with a password (the page's "🔒"), 8 x 10 stage pixels at `(x, y)`.
pub fn padlock(ui: &mut Ui, x: f32, y: f32, color: [u8; 4]) {
    // The shackle, then the body.
    ui.fill([x + 1.5, y, 5.0, 1.2], color);
    ui.fill([x + 1.5, y, 1.2, 4.5], color);
    ui.fill([x + 5.3, y, 1.2, 4.5], color);
    ui.fill([x, y + 4.0, 8.0, 6.0], color);
}

/// The speaker of the Mute button (the page's "🔈", and "🔇" when muted: crossed out), 10 x 9 stage pixels.
pub fn speaker(ui: &mut Ui, x: f32, y: f32, muted: bool, color: [u8; 4]) {
    ui.fill([x, y + 3.0, 2.0, 3.0], color);
    for (i, h) in [3.0f32, 5.0, 7.0, 9.0].into_iter().enumerate() {
        ui.fill([x + 2.0 + i as f32, y + (9.0 - h) / 2.0, 1.0, h], color);
    }
    if muted {
        for k in 0..4 {
            let k = k as f32;
            ui.fill([x + 7.0 + k * 0.8, y + 2.5 + k, 1.0, 1.0], colors::ERROR);
            ui.fill([x + 7.0 + k * 0.8, y + 5.5 - k, 1.0, 1.0], colors::ERROR);
        }
    } else {
        ui.fill([x + 7.5, y + 3.0, 1.0, 3.0], color);
    }
}

/// `"<<1>>'s Truckin' Game"` (`sessionName`, the game's RC 11000).
pub fn session_name(driver: &str) -> String {
    format!("{driver}'s Truckin' Game")
}

#[cfg(test)]
pub mod test_support {
    //! A menu frame without the app: no art, a default player, the net view given.
    use crate::bitmap::context::{Art, GameData, MenuAction, MenuContext, RaceConfig, RaceResults};
    use crate::bitmap::draw::{DrawList, Image};
    use crate::bitmap::menus::Nav;
    use crate::bitmap::net::NetView;
    use crate::bitmap::screens::Screen;
    use crate::bitmap::ui::{Fonts, Input, Skin, StageMap, Ui, UiState};
    use omc_rules::catalog::Catalog;

    pub struct NoArt;
    impl Art for NoArt {
        fn ui_image(&mut self, _: &str) -> Option<Image> {
            None
        }
        fn track_picture(&mut self, _: &str) -> Option<Image> {
            None
        }
        fn ui_text(&mut self, _: &str) -> Option<String> {
            None
        }
        fn text_file(&mut self, _: &str) -> Option<String> {
            None
        }
    }

    pub fn data() -> GameData {
        GameData {
            settings: Default::default(),
            profiles: omc_rules::profile::normalize_profiles(Some(&serde_json::json!({ "drivers": [{ "name": "Ann" }] }))),
            hall: omc_rules::hall_of_fame::empty_hall(),
            hall_replays: Default::default(),
            own_tournaments: Vec::new(),
            stock_tournaments: Vec::new(),
            tournament: None,
            drag_weekend: None,
            dirty: Default::default(),
        }
    }

    /// The menus' state between frames: the screen's controls and the player's data.
    pub struct Harness {
        pub state: UiState,
        pub data: GameData,
        pub catalog: Catalog,
        pub race_config: Option<RaceConfig>,
        /// What the app hands the screens as the latest race's results.
        pub results: Option<RaceResults>,
        pub now: f64,
        /// The message table the screens write in (English: none).
        pub strings: omc_rules::strings::Strings,
        /// What the last `frame` wrote.
        pub texts: Vec<String>,
    }

    impl Default for Harness {
        fn default() -> Harness {
            Harness::new()
        }
    }

    impl Harness {
        pub fn new() -> Harness {
            Harness { state: UiState::default(), data: data(), catalog: Catalog::default(), race_config: None, results: None, now: 1000.0, strings: Default::default(), texts: Vec::new() }
        }

        /// Runs `f` with a context over the harness's state; the actions the screens asked for.
        pub fn with<R>(&mut self, net: &NetView, f: impl FnOnce(&mut MenuContext) -> R) -> (R, Vec<MenuAction>) {
            let mut art = NoArt;
            let mut random = || 0.5;
            let mut ctx = MenuContext {
                art: &mut art,
                catalog: &self.catalog,
                data: &mut self.data,
                race_config: &mut self.race_config,
                results: self.results.as_ref(),
                product: ("OMC", "0"),
                build: "b0",
                fullscreen: false,
                features: omc_rules::mounts::GameFeatures { classic_ui: true, cockpit3d: false },
                field_size: &|_, _, _| 8,
                preview: None,
                preview_second: None,
                actions: Vec::new(),
                sounds: Vec::new(),
                looped: None,
                file: None,
                now_ms: self.now,
                today: "2026-01-01".into(),
                random: &mut random,
                net,
                strings: &self.strings,
                vr_available: false,
                vr_active: false,
            };
            let r = f(&mut ctx);
            (r, std::mem::take(&mut ctx.actions))
        }

        /// One frame of `screen` with `input` (a click at a stage point when `click` is given), on the modern stage.
        pub fn frame(&mut self, screen: &mut dyn Screen, net: &NetView, click: Option<[f32; 2]>, text: &str, keys: Vec<crate::bitmap::ui::Key>) -> (Nav, Vec<MenuAction>) {
            self.now += 16.0;
            let input = Input { pointer: click, pressed: click.is_some(), text: text.into(), keys, now_ms: self.now, ..Default::default() };
            let fonts = Fonts::default();
            let mut out = DrawList::default();
            let mut state = std::mem::take(&mut self.state);
            let r = self.with(net, |ctx| {
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Modern);
                let nav = screen.ui(&mut ui, ctx);
                ui.finish();
                nav
            });
            self.state = state;
            self.texts = out.texts;
            r
        }
    }
}
