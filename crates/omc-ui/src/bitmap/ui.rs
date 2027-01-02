//! The bitmap menus' controls: buttons, hotspots on the art, text boxes, drop-down lists, sliders, check boxes and
//! scrolling lists, drawn in the system's fonts as the page's CSS names them (`ttf`, the game's bitmap fonts where none is
//! installed) on the 640 x 480 stage. They stand for the page controls OpenMTM2's
//! screens use (`<button>`, `<input>`, `<select>`, `<table role=listbox>`, styled by `styles/base.css` and
//! `styles/screens.css`), with the focus moved by the keyboard and the gamepad as `src/ui/gamepad-nav.js` moves it.
//!
//! Immediate mode: a screen calls the controls every frame in stage pixels; this keeps the focus, the value being
//! edited and the scroll positions between frames, and turns the stage into window pixels.

use super::draw::{DrawList, Image, Quad, SOLID};
use super::font::Font;
use super::nav::{pick_in_direction, Dir, NavPress, Rect};
use super::shapes::{rounded_box, BoxLook};
use super::ttf::{Family, Style, SystemFonts, PENDING_ATLAS};
use std::collections::HashMap;
use std::sync::Arc;

/// The colours the stage uses (screens.css).
pub mod colors {
    pub const WHITE: [u8; 4] = [255, 255, 255, 255];
    pub const TEXT: [u8; 4] = [0xe8, 0xe4, 0xd8, 255];
    pub const GOLD: [u8; 4] = [0xf2, 0xc1, 0x4e, 255];
    pub const MUTED: [u8; 4] = [0xb9, 0xc3, 0xe0, 255];
    pub const ERROR: [u8; 4] = [0xff, 0x8a, 0x7a, 255];
    pub const GREEN: [u8; 4] = [0x9c, 0xf2, 0x7a, 255];
    pub const SHADOW: [u8; 4] = [0, 0, 0, 200];
}
use colors::*;

/// Which skin draws the stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skin {
    /// The game's own art (`UI\<backdrop>.BMP`), controls over its baked-in openings.
    Classic,
    /// The plain stage that draws what the art would.
    Modern,
}

/// The fonts the menus write with: the system's (`ttf`, as OpenMTM2's page does), and the game's bitmap fonts, the
/// body (FNT1), a small one (FNTO) and the titles (FNT2), for the loading board and where the system has no font.
#[derive(Debug, Clone, Default)]
pub struct Fonts {
    pub body: Option<Font>,
    pub small: Option<Font>,
    pub title: Option<Font>,
    pub system: Option<Arc<SystemFonts>>,
}

/// The kinds of text the stage writes, each one a rule of OpenMTM2's `styles/screens.css`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontKind {
    /// `.stage`: 13 px in the body's font (base.css `:root`).
    Body,
    /// The panels' smaller text (`.stage-panel-aboutText`, `.garage-extra`, `.track-info`, the tables): 11 px.
    Small,
    /// `.stage-title`: italic 800 40 px in the heading's font, 1 px letter-spacing.
    Title,
    /// `.stage-title-plain`: the same, upright and 700.
    TitlePlain,
    /// FNT1 at its own size in 640 x 480 terms (the loading board, as the HUD draws it, in both builds).
    Hud,
    /// The body bold (`button.primary`, `.stage-panel h2`, the dialogs' headings at 15 px).
    Bold,
    /// `.stage-label`: 700 12 px Arial, 0.5 px letter-spacing.
    Label,
    /// `.stage-button`: italic 700 13 px Arial.
    Button,
    /// `.stage-button.go`: the same at 20 px.
    Go,
    /// `.stage-button.primary`: the same at 15 px.
    ButtonPrimary,
    /// `.race-track-table th` and the tables' headings: 700 10 px Arial.
    TableHead,
    /// The body's font at another size (the track list's 10 px, `.stage-panel-list .race-track-table`).
    Px(u8),
    /// The body's font bold at another size (the tables' 9 px headings, `.stage-modern .winners-table th`).
    PxBold(u8),
    /// `.race-track-filter`: 700 at 0.88 em (11.44 px).
    Filter,
    /// A dialog's `<h1>` (base.css `h1` in a `<dialog>`: bold 2 em of the page's 16 px, 0.02 em letter-spacing). The
    /// dialogs are the page's, not the stage's, so the 32 page pixels are turned into stage pixels at the stage's scale.
    DialogTitle,
    /// Arial at a size, bold or not (the About roll's canvas, about.js `fontOf`; the Winner's Circle's lines).
    ArialPx(u8, bool),
    /// A title at a smaller size, slanted (`Title`) or upright (`TitlePlain`): a translated title too long for the
    /// stage's top (OMC's own: the browser's page let it run under the corner buttons).
    TitleAt(u8, bool),
}

impl FontKind {
    /// Stage pixels per font pixel of the bitmap fonts. The 480-line sheets are the race HUD's size; the menus' text
    /// is the page's 13 px in OpenMTM2, so the body is drawn smaller and the titles larger (the 40 px heading).
    pub fn scale(self) -> f32 {
        match self {
            FontKind::Body | FontKind::Bold | FontKind::Label | FontKind::Button => 0.7,
            FontKind::Small | FontKind::TableHead => 0.6,
            FontKind::Title | FontKind::TitlePlain => 1.3,
            FontKind::TitleAt(px, _) => px as f32 / 40.0 * 1.3,
            FontKind::Go => 0.85,
            FontKind::ButtonPrimary => 0.8,
            FontKind::Hud => 1.0,
            FontKind::Filter => 0.62,
            FontKind::DialogTitle => 1.0,
            FontKind::Px(px) | FontKind::PxBold(px) | FontKind::ArialPx(px, _) => px as f32 / 13.0 * 0.7,
        }
    }

    /// The CSS font of the kind; `None` for the bitmap-only loading board.
    pub fn style(self) -> Option<Style> {
        Some(match self {
            FontKind::Body => Style::new(Family::Body, 13.0, false, false),
            FontKind::Small => Style::new(Family::Body, 11.0, false, false),
            FontKind::Title => Style::new(Family::Heading, 40.0, true, true).weighted(800).spaced(1.0),
            FontKind::TitlePlain => Style::new(Family::Heading, 40.0, true, false).spaced(1.0),
            FontKind::TitleAt(px, true) => Style::new(Family::Heading, px as f32, true, true).weighted(800).spaced(px as f32 / 40.0),
            FontKind::TitleAt(px, false) => Style::new(Family::Heading, px as f32, true, false).spaced(px as f32 / 40.0),
            FontKind::Hud => return None,
            FontKind::Bold => Style::new(Family::Body, 13.0, true, false),
            FontKind::Label => Style::new(Family::Arial, 12.0, true, false).spaced(0.5),
            FontKind::Button => Style::new(Family::Arial, 13.0, true, true),
            FontKind::Go => Style::new(Family::Arial, 20.0, true, true),
            FontKind::ButtonPrimary => Style::new(Family::Arial, 15.0, true, true),
            FontKind::TableHead => Style::new(Family::Arial, 10.0, true, false),
            FontKind::Px(px) => Style::new(Family::Body, px as f32, false, false),
            FontKind::PxBold(px) => Style::new(Family::Body, px as f32, true, false),
            FontKind::Filter => Style::new(Family::Body, 13.0 * 0.88, true, false),
            FontKind::DialogTitle => Style::new(Family::Body, 32.0, true, false).spaced(0.64),
            FontKind::ArialPx(px, bold) => Style::new(Family::Arial, px as f32, bold, false),
        })
    }
}

impl Fonts {
    pub fn get(&self, k: FontKind) -> Option<&Font> {
        match k {
            FontKind::Body | FontKind::Hud | FontKind::Bold | FontKind::Label | FontKind::Button => self.body.as_ref(),
            FontKind::Small | FontKind::TableHead | FontKind::Px(_) | FontKind::PxBold(_) | FontKind::ArialPx(..) | FontKind::Filter => self.small.as_ref().or(self.body.as_ref()),
            FontKind::Title | FontKind::TitlePlain | FontKind::TitleAt(..) | FontKind::DialogTitle | FontKind::Go | FontKind::ButtonPrimary => self.title.as_ref().or(self.body.as_ref()),
        }
    }

    /// The system font and its style for the kind, when the system has one.
    fn system(&self, k: FontKind) -> Option<(&SystemFonts, Style)> {
        let sf = self.system.as_deref()?;
        // The loading board's text: the bitmap font, or OpenMTM2's own in its place (`Font::system`, "OpenMTM2 font
        // in-game"), drawn in Russo One at its size.
        if k == FontKind::Hud {
            return Some((sf, self.body.as_ref()?.vector_style(1.0)?));
        }
        Some((sf, k.style()?))
    }
}

/// A key the menus read besides the navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Nav(NavPress),
    /// Physical arrow keys can step a focused dropdown without trapping gamepad navigation.
    Arrow(Dir),
    /// The Escape key: B's way back, and in the menus home to the Start screen (OMC only, user 2026-11-30).
    Escape,
    Backspace,
    Tab,
    ShiftTab,
    PageUp,
    PageDown,
    Home,
    End,
}

/// One frame's input, in window pixels.
#[derive(Debug, Clone, Default)]
pub struct Input {
    pub pointer: Option<[f32; 2]>,
    /// Press, motion while held, and release since the last frame. None means outside the window.
    pub drag_path: Vec<Option<[f32; 2]>>,
    /// The primary button went down this frame.
    pub pressed: bool,
    pub down: bool,
    /// Wheel lines, down positive.
    pub wheel: f32,
    /// Characters typed.
    pub text: String,
    pub keys: Vec<Key>,
    pub now_ms: f64,
}

/// A control's name, stable across frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Id(pub u64);

impl Id {
    pub fn of(key: &str) -> Id {
        // FNV-1a.
        let mut h: u64 = 0xcbf29ce484222325;
        for b in key.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        Id(h)
    }
}

/// What is being edited: a value the D-pad steps until A keeps it or B puts it back.
#[derive(Debug, Clone, PartialEq)]
enum Edit {
    Text { id: Id, buffer: String },
    /// An open drop-down list: the highlighted row, the rows, the first row shown, and the scroll bar's thumb held.
    Select {
        id: Id,
        highlight: usize,
        count: usize,
        top: usize,
        dragging: bool,
    },
    Slider {
        id: Id,
        value: f64,
    },
    /// A combo box being typed in with its list open (`combo`): the text, the highlighted row of the rows shown (none
    /// until the keys or the pointer pick one), the first row shown, and whether its scroll bar is held.
    Combo {
        id: Id,
        buffer: String,
        highlight: Option<usize>,
        top: usize,
        dragging: bool,
    },
}

/// What the controls keep between frames.
#[derive(Debug, Default)]
pub struct UiState {
    pub focus: Option<Id>,
    prev_focusables: Vec<(Id, Rect)>,
    dropdowns: Vec<Id>,
    text_fields: Vec<Id>,
    last_pointer: Option<[f32; 2]>,
    edit: Option<Edit>,
    scroll: HashMap<Id, f32>,
    last_click: Option<(Id, f64, usize)>,
    drag: Option<Id>,
    held_button: Option<(Id, Rect)>,
    /// Where the pointer was on the last frame of a `drag_area` drag.
    drag_at: Option<[f32; 2]>,
    /// The focus ring is drawn once the keyboard or a pad moves it (`pad-nav`).
    pub keyboard: bool,
    /// The focus to take on the next frame (a dialog's main button).
    want_focus: Option<Id>,
    /// Where an open drop-down's list is (`select`, `combo`): the wheel over it scrolls the list alone, not what lies
    /// under it (the Driver Check-in's garage zoomed with the truck list, user 2026-12-15).
    popup_list: Option<Rect>,
    /// The menu sounds the controls asked for this frame, with their gain, for the app to play
    /// (`omc_audio::menu::play_menu_sound`).
    pub sounds: Vec<(&'static str, f32)>,
}

impl UiState {
    /// A new screen: no focus, nothing edited, lists back at their tops.
    pub fn reset(&mut self) {
        let (keyboard, sounds) = (self.keyboard, std::mem::take(&mut self.sounds));
        *self = UiState { keyboard, sounds, ..Default::default() };
    }
}

/// The stage's place in the window: `scale` window pixels per stage pixel, `offset` its top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageMap {
    pub scale: f32,
    pub offset: [f32; 2],
    /// Window pixels per CSS pixel of the page (the display's scale factor): what the page's own, unscaled boxes
    /// (the dialogs) measure in.
    pub css_px: f32,
}

impl Input {
    fn stayed_inside(&self, map: StageMap, bounds: Rect) -> bool {
        let within = |p: &Option<[f32; 2]>| p.is_some_and(|pos| inside(bounds, map.to_stage(pos)));
        if self.drag_path.is_empty() { within(&self.pointer) } else { self.drag_path.iter().all(within) }
    }
}

impl StageMap {
    /// The 640 x 480 stage fitted in a window, centred (`fit`).
    pub fn fit(width: f32, height: f32) -> StageMap {
        let scale = (width / 640.0).min(height / 480.0).max(0.01);
        StageMap { scale, offset: [(width - 640.0 * scale) / 2.0, (height - 480.0 * scale) / 2.0], css_px: 1.0 }
    }

    /// The same, on a display of `css_px` window pixels per CSS pixel.
    pub fn with_css_px(self, css_px: f32) -> StageMap {
        StageMap { css_px: css_px.max(0.1), ..self }
    }

    pub fn to_window(&self, r: Rect) -> Rect {
        [self.offset[0] + r[0] * self.scale, self.offset[1] + r[1] * self.scale, r[2] * self.scale, r[3] * self.scale]
    }

    pub fn to_stage(&self, p: [f32; 2]) -> [f32; 2] {
        [(p[0] - self.offset[0]) / self.scale, (p[1] - self.offset[1]) / self.scale]
    }
}

pub fn inside(r: Rect, p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] < r[0] + r[2] && p[1] < r[1] + r[3]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// How a button looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    /// The page's plain button.
    Normal,
    /// The yellow way in (`.primary`).
    Primary,
    /// The modern stage's bottom bar button (`.stage-button`); `current` pressed.
    Bar { current: bool, go: bool, primary: bool },
    /// Invisible over the art's own button (`.stage-hotspot`).
    Hotspot,
    AnimatedGo,
    ToggleArt { selected: bool },
    /// Text only, as a link (the manual's contents).
    Link { current: bool },
    /// A button in the stage's top corner (`.stage-utility`, `.stage-back`, `.stage-event`); see `utility_rect`.
    Utility,
    /// The X that quits the game, top right (OMC only): the X alone, with the `Utility` box round it only while the
    /// pointer is over it (user 2026-12-03).
    Close,
    /// The window button between Options and the X (OMC only, user 2026-12-14), drawn as the desktop's maximise box,
    /// or its restore pair while `fullscreen`; the `Close` X's look otherwise.
    Window { fullscreen: bool },
    /// The gear that opens Options (OMC only, user 2026-12-14), drawn as the `Window` box is.
    Options,
    /// A tab over a list (`.race-tab`): the Races screen's games.
    Tab { selected: bool },
    /// The modern stage's Computer Opponents (`.stage-modern .stage-panel-opponents .opponents-button`).
    Opponents,
}

/// A CSS `text-shadow`: offset and blur radius in stage pixels, and its colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub color: [u8; 4],
}

/// `text-shadow: 0 1px 3px #000` (`.race-length-label`, `.race-locale`, `.garage-summary`, `.sonic-trucks`).
pub const SOFT_SHADOW: Shadow = Shadow { dx: 0.0, dy: 1.0, blur: 3.0, color: [0, 0, 0, 255] };
/// `text-shadow: 0 1px 2px #000` (`.track-info`).
pub const INFO_SHADOW: Shadow = Shadow { dx: 0.0, dy: 1.0, blur: 2.0, color: [0, 0, 0, 255] };
/// `text-shadow: 1px 1px 0 #000` (the Winner's Circle's and the Hall of Fame's lines).
pub const HARD_SHADOW: Shadow = Shadow { dx: 1.0, dy: 1.0, blur: 0.0, color: [0, 0, 0, 255] };
/// `text-shadow: 1px 1px 0 #fff` (classic blank keys' labels, matching the stock Continue key art).
pub const WHITE_SHADOW: Shadow = Shadow { dx: 1.0, dy: 1.0, blur: 0.0, color: [255, 255, 255, 190] };

/// What a combo box did this frame (`Ui::combo`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ComboEvent {
    /// A row of the options was picked; its text is in the box.
    pub picked: Option<usize>,
    /// What was typed was kept (Enter, or a click elsewhere) without a row: only without `filter`.
    pub entered: bool,
}

/// The options a combo box lists for `typed`: with `filter`, those holding every word typed (any case); else all.
pub fn combo_rows(options: &[String], typed: &str, filter: bool) -> Vec<usize> {
    let words: Vec<String> = typed.to_lowercase().split_whitespace().map(String::from).collect();
    (0..options.len()).filter(|&i| !filter || words.iter().all(|w| options[i].to_lowercase().contains(w.as_str()))).collect()
}

/// What a list did this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListEvent {
    pub clicked: Option<usize>,
    /// A double click, or A / Enter on the focused list.
    pub activated: Option<usize>,
    /// A row's side icon was clicked (`list_in_marks`); the row itself was not picked.
    pub icon_clicked: Option<usize>,
}

/// A frame of the controls.
pub struct Ui<'a> {
    pub input: &'a Input,
    pub state: &'a mut UiState,
    pub out: &'a mut DrawList,
    pub fonts: &'a Fonts,
    pub map: StageMap,
    pub skin: Skin,
    /// The controls drawn from here on take no input (a dialog is open over them).
    pub blocked: bool,
    /// The menus' own box (a message, the question whether to quit) is open over the screen: nothing the screen draws
    /// takes input, whatever it makes of `blocked` for the dialogs of its own.
    pub held: bool,
    /// Drawn under the world (a backdrop behind a truck preview).
    pub under: bool,
    focusables: Vec<(Id, Rect)>,
    popup: Vec<Quad>,
    pointer: Option<[f32; 2]>,
    accept: bool,
    /// B or Escape was pressed and nothing was being edited: the screen's way back.
    pub back: bool,
    /// The way back came from the Escape key (not the pad's B): the menus go home rather than one screen back.
    pub escape: bool,
    /// The stage's X was pressed (`stage::frame`): the menus ask whether to quit (OMC only).
    pub quit: bool,
    tab_step: i32,
    page: i32,
    moved: Option<Dir>,
    dropdown_step: Option<(Id, Dir)>,
    blurred_text: Option<(Id, String)>,
    consumed_click: bool,
    released_button: Option<Id>,
    /// The edit B put back this frame.
    cancelled: Option<Edit>,
}

/// The Races screen's tabs and the page under them (`.race-tab.selected`, `.stage-panel-tabPage`).
const TAB_PAGE: [u8; 4] = [0x1b, 0x23, 0x38, 255];
const TAB_EDGE: [u8; 4] = [0x6c, 0x7f, 0xb3, 255];
const FOCUS_RING: [u8; 4] = [0xf2, 0xc1, 0x4e, 255];
const CANCEL_SOUND: &str = "SILVRON";
pub const IGNITION_SOUND: &str = "ROUNDON";
/// An ordinary button's press (`audio/menu-sounds.js`).
pub const PRESS_SOUND: &str = "CONOPTUP";

impl<'a> Ui<'a> {
    pub fn new(input: &'a Input, state: &'a mut UiState, out: &'a mut DrawList, fonts: &'a Fonts, map: StageMap, skin: Skin) -> Ui<'a> {
        let pointer = input.pointer.map(|p| map.to_stage(p));
        // Only motion can take focus back from Tab. An open popup owns the pointer.
        if skin == Skin::Classic && pointer != state.last_pointer && !input.down {
            if let Some(p) = pointer {
                state.keyboard = false;
                if !state.edit_blocks_clicks() {
                    if let Some(&(id, _)) = state.prev_focusables.iter().rev().find(|(id, r)| {
                        inside(*r, p) && (state.dropdowns.contains(id) || state.text_fields.contains(id))
                    }) {
                        state.focus = Some(id);
                    }
                }
            }
        }
        state.last_pointer = pointer;
        state.text_fields.clear();
        if input.pressed || input.pointer.is_some() && input.wheel != 0.0 {
            state.keyboard = false;
        }
        // Leaving the original hit area cancels the gesture, even if the pointer returns.
        let mut released_button = None;
        if let Some((id, bounds)) = state.held_button {
            if !input.stayed_inside(map, bounds) {
                state.sounds.push((CANCEL_SOUND, 0.6));
                state.held_button = None;
            } else if !input.down || input.pressed {
                if !input.pressed { released_button = Some(id); }
                state.held_button = None;
            }
        }
        let mut ui = Ui {
            input,
            state,
            out,
            fonts,
            map,
            skin,
            blocked: false,
            held: false,
            under: false,
            focusables: Vec::new(),
            popup: Vec::new(),
            pointer,
            accept: false,
            back: false,
            escape: false,
            quit: false,
            tab_step: 0,
            page: 0,
            moved: None,
            dropdown_step: None,
            blurred_text: None,
            consumed_click: false,
            released_button,
            cancelled: None,
        };
        if let Some(id) = ui.state.want_focus.take() {
            ui.state.focus = Some(id);
        }
        for k in &input.keys {
            match k {
                Key::Nav(NavPress::Accept) => ui.accept = true,
                Key::Nav(NavPress::Back) => match ui.state.edit.take() {
                    None => ui.back = true,
                    Some(e) => ui.cancelled = Some(e),
                },
                Key::Escape => match ui.state.edit.take() {
                    None => {
                        ui.back = true;
                        ui.escape = true;
                    }
                    Some(e) => ui.cancelled = Some(e),
                },
                Key::Arrow(d) | Key::Nav(NavPress::Move(d)) => ui.moved = Some(*d),
                Key::Nav(NavPress::TabPrev) | Key::ShiftTab => ui.tab_step -= 1,
                Key::Nav(NavPress::TabNext) | Key::Tab => ui.tab_step += 1,
                Key::PageUp => ui.page -= 1,
                Key::PageDown => ui.page += 1,
                _ => {}
            }
        }
        if ui.moved.is_some() || ui.tab_step != 0 || ui.accept {
            ui.state.keyboard = true;
        }
        // A direction moves the focus, unless a value is being stepped.
        let stepping = matches!(ui.state.edit, Some(Edit::Select { .. }) | Some(Edit::Slider { .. }) | Some(Edit::Combo { .. }));
        if let (Some(dir), false) = (ui.moved, stepping) {
            let list = &ui.state.prev_focusables;
            let from = ui.state.focus.and_then(|f| list.iter().find(|(id, _)| *id == f));
            match from {
                None => ui.state.focus = list.first().map(|(id, _)| *id),
                Some(&(fid, r)) => {
                    // A focused list moves its own selection up and down (see `list`).
                    let own = ui.state.scroll.contains_key(&fid) && matches!(dir, Dir::Up | Dir::Down);
                    if ui.state.dropdowns.contains(&fid) && input.keys.iter().any(|k| matches!(k, Key::Arrow(Dir::Up | Dir::Down))) {
                        ui.dropdown_step = Some((fid, dir));
                    } else if !own {
                        let others: Vec<(Id, Rect)> = list.iter().filter(|(id, _)| *id != fid).copied().collect();
                        let rects: Vec<Rect> = others.iter().map(|(_, r)| *r).collect();
                        if let Some(i) = pick_in_direction(r, &rects, dir) {
                            ui.state.focus = Some(others[i].0);
                            if !ui.skin_is_classic() || !matches!(ui.state.edit, Some(Edit::Text { .. })) { ui.state.edit = None; }
                        }
                    }
                }
            }
        }
        ui.state.dropdowns.clear();
        if ui.tab_step != 0 && !ui.state.prev_focusables.is_empty() {
            let list = &ui.state.prev_focusables;
            let at = ui.state.focus.and_then(|f| list.iter().position(|(id, _)| *id == f));
            let n = list.len() as i32;
            let next = match at {
                Some(i) => (i as i32 + ui.tab_step).rem_euclid(n),
                None => 0,
            };
            ui.state.focus = Some(list[next as usize].0);
            if !ui.skin_is_classic() || !matches!(ui.state.edit, Some(Edit::Text { .. })) { ui.state.edit = None; }
        }
        // Hand the old field its value even when the next field draws first.
        if skin == Skin::Classic && matches!(ui.state.edit, Some(Edit::Text { id, .. }) if Some(id) != ui.state.focus) {
            if let Some(Edit::Text { id, buffer }) = ui.state.edit.take() {
                ui.blurred_text = Some((id, buffer));
            }
        }
        ui
    }

    /// The frame is drawn: the drop-down over everything, the focus list kept for the next frame's moves.
    pub fn finish(self) {
        let popup = self.popup;
        self.out.over.extend(popup);
        // The system fonts' text names the atlas as it is once every glyph of the frame is in it.
        if let Some(sf) = self.fonts.system.as_deref() {
            let pending = |q: &&mut Quad| q.image == PENDING_ATLAS;
            if self.out.under.iter_mut().chain(self.out.over.iter_mut()).any(|q| pending(&q)) {
                let atlas = sf.atlas_image();
                for q in self.out.under.iter_mut().chain(self.out.over.iter_mut()).filter(pending) {
                    q.image = atlas.id;
                }
                self.out.use_image(&atlas);
            }
        }
        // A focus no control has any more is let go.
        if let Some(f) = self.state.focus {
            if !self.focusables.iter().any(|(id, _)| *id == f) && !self.focusables.is_empty() {
                self.state.focus = None;
            }
        }
        self.state.prev_focusables = self.focusables;
    }

    /// A press of the pointer inside `r` this frame, taken by the first control that asks.
    /// Nothing drawn now takes input (`blocked`, `held`).
    pub fn shut(&self) -> bool {
        self.blocked || self.held
    }

    fn click_in(&mut self, r: Rect) -> bool {
        if self.shut() || self.consumed_click || !self.input.pressed || self.state.edit_blocks_clicks() {
            return false;
        }
        let origin = self.input.drag_path.first().copied().unwrap_or(self.input.pointer);
        let hit = origin.is_some_and(|p| inside(r, self.map.to_stage(p)));
        if hit {
            self.consumed_click = true;
        }
        hit
    }

    /// Arm on press, activate on release. A short click may arrive in one frame.
    fn button_pointer(&mut self, id: Id, hit: Rect, sound: &'static str) -> (bool, bool) {
        let clicked = self.click_in(hit);
        if clicked && sound != "none" {
            self.state.sounds.push((sound, 0.6));
        }
        if clicked && !self.input.stayed_inside(self.map, hit) {
            self.state.sounds.push((CANCEL_SOUND, 0.6));
            return (false, false);
        }
        if clicked && self.input.down {
            self.state.held_button = Some((id, hit));
        }
        let released = self.released_button == Some(id) && !self.shut()
            && self.input.stayed_inside(self.map, hit);
        (clicked, released || (clicked && !self.input.down))
    }

    /// The wheel's turn this frame with the pointer over `r` (0 elsewhere): a panel that scrolls (`overflow-y: auto`).
    pub fn wheel_over(&self, r: Rect) -> f32 {
        if !self.shut() && self.pointer.is_some_and(|p| inside(r, p) && !self.state.over_open_list(p)) {
            self.input.wheel
        } else {
            0.0
        }
    }

    pub fn hovered(&self, r: Rect) -> bool {
        !self.shut() && !self.state.keyboard && self.pointer.is_some_and(|p| inside(r, p))
    }

    // Closed dropdowns commit immediately. Open lists keep their highlight until Enter.
    fn step_dropdown(&mut self, id: Id, current: Option<usize>, count: usize) -> Option<usize> {
        self.state.dropdowns.push(id);
        let (target, dir) = self.dropdown_step?;
        if target != id || count == 0 || self.state.focus != Some(id) {
            return None;
        }
        let next = match (current, dir) {
            (None, _) => 0,
            (Some(i), Dir::Up) => i.saturating_sub(1),
            (Some(i), _) => i.saturating_add(1),
        }.min(count - 1);
        (Some(next) != current).then_some(next)
    }

    fn starts_typing(&self, focused: bool) -> bool {
        focused && self.skin_is_classic() && self.state.edit.is_none()
            && (!self.input.text.is_empty() || self.input.keys.contains(&Key::Backspace))
    }

    fn focusable(&mut self, id: Id, r: Rect) -> bool {
        if self.shut() {
            return false;
        }
        self.focusables.push((id, r));
        self.state.focus == Some(id)
    }

    /// A is pressed on the focused control `id`.
    fn accepted(&mut self, id: Id) -> bool {
        if self.accept && !self.shut() && self.state.focus == Some(id) {
            self.accept = false;
            return true;
        }
        false
    }

    /// The focus to give a control on the next frame.
    pub fn request_focus(&mut self, key: &str) {
        if self.held {
            return;
        }
        self.state.want_focus = Some(Id::of(key));
    }

    /// The system font and its style for the kind at this frame's scale (a dialog's title is in page pixels).
    fn sys(&self, k: FontKind) -> Option<(&'a SystemFonts, Style)> {
        let fonts: &'a Fonts = self.fonts;
        let (sf, mut st) = fonts.system(k)?;
        if k == FontKind::DialogTitle {
            // The rest of the dialog is laid out in stage pixels with room for a title of up to 24 of them: past
            // that (a high-DPI display with the stage drawn small) the title stops growing.
            let k = (self.map.css_px / self.map.scale).min(24.0 / 32.0);
            st.px *= k;
            st.spacing *= k;
        }
        Some((sf, st))
    }

    pub fn skin_is_classic(&self) -> bool {
        self.skin == Skin::Classic
    }

    pub fn has_focus(&self) -> bool {
        self.state.focus.is_some()
    }

    // ---- Drawing ----

    fn push(&mut self, q: Quad) {
        if self.under {
            self.out.under.push(q);
        } else {
            self.out.over.push(q);
        }
    }

    /// A flat rectangle in stage pixels.
    pub fn fill(&mut self, r: Rect, color: [u8; 4]) {
        let dst = self.map.to_window(r);
        self.push(Quad { rotate_ccw: false, image: SOLID, src: [0.0, 0.0, 1.0, 1.0], dst, color, smooth: false, clip: None });
    }

    /// A one-pixel frame.
    pub fn frame_rect(&mut self, r: Rect, color: [u8; 4]) {
        let [x, y, w, h] = r;
        let t = (1.0 / self.map.scale).max(0.5);
        for e in [[x, y, w, t], [x, y + h - t, w, t], [x, y, t, h], [x + w - t, y, t, h]] {
            self.fill(e, color);
        }
    }

    /// An image's part `src` (its pixels) into `dst` (stage pixels).
    pub fn image(&mut self, img: &Image, src: Rect, dst: Rect, smooth: bool) {
        self.out.use_image(img);
        let d = self.map.to_window(dst);
        self.push(Quad { rotate_ccw: false, image: img.id, src, dst: d, color: WHITE, smooth, clip: None });
    }

    /// The whole image in `dst`.
    pub fn picture(&mut self, img: &Image, dst: Rect) {
        self.image(img, [0.0, 0.0, img.width as f32, img.height as f32], dst, true);
    }

    /// The page a row of tabs stands on (`ButtonStyle::Tab`, `.stage-panel-tabPage`), drawn after them: its edge runs
    /// under all but the `open` one, which is of one piece with it.
    pub fn tab_page(&mut self, r: Rect, open: Option<Rect>) {
        self.round_box(r, 4.0, 1.0, TAB_PAGE, TAB_PAGE, TAB_EDGE, None);
        if let Some(t) = open {
            self.fill([t[0] + 1.0, r[1] - 0.5, t[2] - 2.0, 2.0], TAB_PAGE);
            // The first tab stands on the page's own corner: one straight edge down, no rounding between.
            if t[0] <= r[0] {
                self.fill([r[0], r[1] - 1.0, 1.0, 6.0], TAB_EDGE);
                self.fill([r[0] + 1.0, r[1] - 0.5, 4.0, 5.0], TAB_PAGE);
            }
        }
    }

    /// A box of its own inside a panel (OMC: Online rooms' sections, the Garage's settings, user 2026-12-14).
    pub fn section_box(&mut self, r: Rect) {
        self.round_box(r, 4.0, 1.0, [16, 22, 36, 200], [12, 16, 28, 200], [108, 127, 179, 150], None);
    }

    /// The panel behind a screen's content (`.stage-panel`).
    pub fn panel(&mut self, r: Rect) {
        // `.stage-panel`: 3 px corners on the art, `.stage-modern .stage-panel` 4 px.
        match self.skin {
            Skin::Classic => self.round_box(r, 3.0, 1.0, [0, 0, 0, 158], [0, 0, 0, 158], [255, 255, 255, 64], None),
            Skin::Modern => self.round_box(r, 4.0, 1.0, [10, 14, 24, 184], [10, 14, 24, 184], [160, 180, 230, 90], None),
        }
    }

    /// A CSS box in stage pixels: `border-radius`, a border, a background from `top` to `bottom` and an inset
    /// highlight line (`box-shadow: inset 0 1px 0`), drawn as one antialiased picture at the window's size.
    #[allow(clippy::too_many_arguments)]
    pub fn round_box(&mut self, r: Rect, radius: f32, border: f32, top: [u8; 4], bottom: [u8; 4], edge: [u8; 4], highlight: Option<[u8; 4]>) {
        let d = self.map.to_window(r);
        let (x0, y0) = (d[0].round(), d[1].round());
        let (x1, y1) = ((d[0] + d[2]).round(), (d[1] + d[3]).round());
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let s = self.map.scale;
        let look = BoxLook { radius: radius * s, border: (border * s).max(if border > 0.0 { 1.0 } else { 0.0 }), top, bottom, edge, highlight: (highlight.unwrap_or([0; 4]), if highlight.is_some() { s.max(1.0) } else { 0.0 }) };
        let img = rounded_box((x1 - x0) as u32, (y1 - y0) as u32, &look);
        self.out.use_image(&img);
        self.push(Quad { rotate_ccw: false, image: img.id, src: [0.0, 0.0, img.width as f32, img.height as f32], dst: [x0, y0, x1 - x0, y1 - y0], color: WHITE, smooth: false, clip: None });
    }

    /// Where a top-corner button goes (`.stage-utility`, `.stage-back`, `.stage-event`): its right edge `right`
    /// stage pixels from the stage's, 10 from the top, `padding: 5px 12px` and a 1 px border round its 13 px label.
    /// The row starts left of the X that quits the game (`quit_rect`, OMC only), so each keeps OpenMTM2's place beside
    /// its neighbours.
    pub fn utility_rect(&self, right: f32, label: &str) -> Rect {
        let w = self.text_width(FontKind::Body, label) + 24.0 + 2.0;
        let h = self.line_height(FontKind::Body) + 10.0 + 2.0;
        let g = self.options_rect();
        [g[0] - 6.0 - (right - 10.0) - w, 10.0, w, h]
    }

    /// The gap between the three corner icons (the gear, the window box and the X; user 2026-12-14: even, the box close
    /// to the X).
    pub const CORNER_GAP: f32 = 2.0;

    /// Small window controls are numbered from the right edge.
    pub fn classic_corner(&self, slot: usize) -> Rect {
        [610.0 - slot as f32 * (20.0 + Self::CORNER_GAP), 10.0, 20.0, 20.0]
    }

    /// The window button, left of the X.
    pub fn window_rect(&self) -> Rect {
        if self.skin_is_classic() { return self.classic_corner(2); }
        let q = self.quit_rect();
        [q[0] - Self::CORNER_GAP - q[3], q[1], q[3], q[3]]
    }

    /// Options occupies the upper right in classic menus.
    pub fn options_rect(&self) -> Rect {
        if self.skin_is_classic() {
            let [x, y, _, h] = self.classic_corner(2);
            let right = self.classic_corner(0);
            return [x, y + h + Self::CORNER_GAP, right[0] + right[2] - x, 19.0];
        }
        let b = self.window_rect();
        [b[0] - Self::CORNER_GAP - b[2], b[1], b[2], b[3]]
    }

    /// The X that quits the game, in the top corner 10 stage pixels from the right (OMC only).
    pub fn quit_rect(&self) -> Rect {
        if self.skin_is_classic() { return self.classic_corner(0); }
        let h = self.line_height(FontKind::Body) + 10.0 + 2.0;
        [640.0 - 10.0 - h, 10.0, h, h]
    }

    pub fn line_height(&self, k: FontKind) -> f32 {
        if let Some((sf, st)) = self.sys(k) {
            return sf.line_height(&st);
        }
        self.fonts.get(k).map(|f| f.line_height as f32 * k.scale()).unwrap_or(12.0)
    }

    pub fn text_width(&self, k: FontKind, text: &str) -> f32 {
        if let Some((sf, st)) = self.sys(k) {
            return sf.width(&st, text);
        }
        self.fonts.get(k).map(|f| f.width(text) as f32 * k.scale()).unwrap_or(text.len() as f32 * 6.0)
    }

    /// Lines no wider than `max` stage pixels (a single longer word stays whole).
    pub fn wrap(&self, k: FontKind, text: &str, max: f32) -> Vec<String> {
        if self.sys(k).is_none() {
            return self.fonts.get(k).map(|f| f.wrap(text, (max / k.scale()).max(1.0) as u32)).unwrap_or_else(|| vec![text.to_string()]);
        }
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split_whitespace() {
            let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && self.text_width(k, &trial) > max {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = trial;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// The text cut to `max` stage pixels with "..." when it is longer (`text-overflow: ellipsis`).
    pub fn ellipsize(&self, k: FontKind, text: &str, max: f32) -> String {
        if self.sys(k).is_none() {
            return self.fonts.get(k).map(|f| f.ellipsize(text, (max / k.scale()).max(0.0) as u32)).unwrap_or_else(|| text.to_string());
        }
        if self.text_width(k, text) <= max {
            return text.to_string();
        }
        let mut out: String = text.to_string();
        while !out.is_empty() && self.text_width(k, &format!("{out}...")) > max {
            out.pop();
        }
        format!("{}...", out.trim_end())
    }

    /// Text with its line's top left at `(x, y)` stage pixels, clipped to `clip` (stage) when given; its width.
    pub fn text_clipped(&mut self, k: FontKind, x: f32, y: f32, text: &str, color: [u8; 4], clip: Option<Rect>) -> f32 {
        #[cfg(test)]
        self.out.texts.push(text.to_string());
        let clip = clip.map(|c| self.map.to_window(c));
        if let Some((sf, st)) = self.sys(k) {
            let mut quads = Vec::new();
            let w = sf.draw(&st, text, x, y, self.map.scale, self.map.offset, color, clip, 0.0, &mut quads);
            for q in quads {
                self.push(q);
            }
            return w;
        }
        let Some(font) = self.fonts.get(k) else { return 0.0 };
        let (space, gap) = font.spacing();
        let sheet = font.sheet.clone();
        let k_scale = k.scale();
        let s = self.map.scale * k_scale;
        // Whole window pixels per font pixel stay sharp; a fraction is filtered.
        let smooth = (s - s.round()).abs() > 0.01;
        let mut cx = x;
        let mut quads = Vec::new();
        for ch in text.chars() {
            if ch == ' ' {
                cx += space as f32 * k_scale;
                continue;
            }
            let Some(g) = font.glyph(ch) else { continue };
            let dst = [self.map.offset[0] + cx * self.map.scale, self.map.offset[1] + y * self.map.scale, g.w as f32 * s, g.h as f32 * s];
            quads.push(Quad { rotate_ccw: false, image: sheet.id, src: [g.x as f32, g.y as f32, g.w as f32, g.h as f32], dst, color, smooth, clip });
            cx += (g.w + gap) as f32 * k_scale;
        }
        self.out.use_image(&sheet);
        for q in quads {
            self.push(q);
        }
        cx - x
    }

    /// Text with a CSS `text-shadow` under it; its width.
    pub fn text_shadowed(&mut self, k: FontKind, x: f32, y: f32, text: &str, color: [u8; 4], shadow: Shadow) -> f32 {
        match self.sys(k) {
            Some((sf, st)) if shadow.blur > 0.0 => {
                let mut quads = Vec::new();
                sf.draw(&st, text, x + shadow.dx, y + shadow.dy, self.map.scale, self.map.offset, shadow.color, None, shadow.blur, &mut quads);
                for q in quads {
                    self.push(q);
                }
            }
            _ => {
                self.text_clipped(k, x + shadow.dx, y + shadow.dy, text, shadow.color, None);
            }
        }
        self.text_clipped(k, x, y, text, color, None)
    }

    /// `text_in` with a CSS `text-shadow`.
    pub fn text_in_shadowed(&mut self, k: FontKind, r: Rect, text: &str, color: [u8; 4], align: Align, shadow: Shadow) {
        self.text_in_with(k, r, text, color, align, Some(shadow));
    }

    /// A classic blank key's label, centred with the light drop shadow of the stock Continue key art.
    pub fn blank_key_label(&mut self, font: FontKind, r: Rect, label: &str, color: [u8; 4]) {
        self.text_in_shadowed(font, r, label, color, Align::Centre, WHITE_SHADOW);
    }

    /// Text at `(x, y)`. In the game's bitmap fonts it takes a dark edge so it reads over the art; the page's own text
    /// has none (screens.css), so the system fonts draw it plain.
    pub fn text(&mut self, k: FontKind, x: f32, y: f32, text: &str, color: [u8; 4]) -> f32 {
        if self.sys(k).is_none() {
            self.text_clipped(k, x + 1.0, y + 1.0, text, SHADOW, None);
        }
        self.text_clipped(k, x, y, text, color, None)
    }

    /// Text in a box: aligned across it, centred down it, cut with "..." when too long.
    pub fn text_in(&mut self, k: FontKind, r: Rect, text: &str, color: [u8; 4], align: Align) {
        self.text_in_with(k, r, text, color, align, None);
    }

    /// Lay out and ellipsize a single line horizontally, then turn it bottom-to-top.
    pub fn vertical_label(&mut self, k: FontKind, r: Rect, text: &str, color: [u8; 4]) {
        let [left, top, _, height] = self.map.to_window(r);
        let start = self.out.over.len();
        self.text_in(k, [r[0], r[1], r[3], r[2]], text, color, Align::Centre);
        for glyph in &mut self.out.over[start..] {
            let [x, y, w, h] = glyph.dst;
            glyph.dst = [left + (y - top), top + height - (x - left) - w, h, w];
            glyph.rotate_ccw = true;
        }
    }

    fn text_in_with(&mut self, k: FontKind, r: Rect, text: &str, color: [u8; 4], align: Align, shadow: Option<Shadow>) {
        if self.sys(k).is_none() && self.fonts.get(k).is_none() {
            #[cfg(test)]
            self.out.texts.push(text.to_string());
            return;
        }
        let shown = self.ellipsize(k, text, (r[2] - 4.0).max(0.0));
        let w = self.text_width(k, &shown);
        let h = self.line_height(k);
        let x = match align {
            Align::Left => r[0] + 2.0,
            Align::Centre => r[0] + (r[2] - w) / 2.0,
            Align::Right => r[0] + r[2] - w - 2.0,
        };
        let (x, y) = (x.round(), (r[1] + (r[3] - h) / 2.0).round());
        match shadow {
            Some(sh) => {
                self.text_shadowed(k, x, y, &shown, color, sh);
            }
            None => {
                self.text(k, x, y, &shown, color);
            }
        }
    }

    /// Lines wrapped to the box's width from its top; returns the height used.
    pub fn paragraph(&mut self, k: FontKind, r: Rect, text: &str, color: [u8; 4]) -> f32 {
        if self.sys(k).is_none() && self.fonts.get(k).is_none() {
            #[cfg(test)]
            self.out.texts.push(text.to_string());
            return 0.0;
        }
        let lines = self.wrap(k, text, r[2]);
        let lh = self.line_height(k) + 2.0;
        let mut y = r[1];
        for l in &lines {
            if y + lh > r[1] + r[3] + 0.5 {
                break;
            }
            self.text(k, r[0], y, l, color);
            y += lh;
        }
        y - r[1]
    }

    fn focus_ring(&mut self, r: Rect) {
        if self.state.keyboard && !self.skin_is_classic() {
            self.frame_rect([r[0] - 2.0, r[1] - 2.0, r[2] + 4.0, r[3] + 4.0], FOCUS_RING);
            self.frame_rect([r[0] - 1.0, r[1] - 1.0, r[2] + 2.0, r[3] + 2.0], FOCUS_RING);
        }
    }

    // ---- Controls ----

    /// A button; true when it was pressed (a click, or A / Enter while it has the focus). It says CONOPTUP when pressed.
    pub fn button(&mut self, key: &str, r: Rect, label: &str, style: ButtonStyle, enabled: bool) -> bool {
        self.button_sound(key, r, label, style, enabled, PRESS_SOUND)
    }

    /// A button with its own sound when pressed (`data-menu-sound`: STARTOFF, GOOFF, or "none" for silence).
    pub fn button_sound(&mut self, key: &str, r: Rect, label: &str, style: ButtonStyle, enabled: bool, sound: &'static str) -> bool {
        self.button_art(key, r, label, style, enabled, sound, None)
    }

    pub fn button_art(&mut self, key: &str, r: Rect, label: &str, style: ButtonStyle, enabled: bool, sound: &'static str, sheet: Option<&Image>) -> bool {
        self.button_art_hit(key, r, r, label, style, enabled, sound, sheet)
    }

    /// A classic four-state oval blank key with its label drawn over it (normal, pressed, hover, disabled), matching
    /// the stock Continue key's lettering and light drop shadow. Unlike a `Hotspot` this draws no hover box of its own,
    /// so the transparent corners of the oval art stay clean. Returns whether it was pressed.
    pub fn classic_oval_key(&mut self, key: &str, r: Rect, label: &str, enabled: bool, sheet: Option<&Image>) -> bool {
        #[cfg(test)]
        self.out.texts.push(label.to_string());
        let id = Id::of(key);
        let focused = enabled && self.focusable(id, r);
        let hover = enabled && self.hovered(r);
        let (clicked, activated) = if enabled { self.button_pointer(id, r, "STARTOFF") } else { (false, false) };
        let held = self.state.held_button.is_some_and(|(owner, _)| owner == id);
        let accepted = enabled && self.accepted(id);
        let pressed = activated || accepted;
        if accepted && !clicked {
            self.state.sounds.push(("STARTOFF", 0.6));
        }
        if clicked {
            self.state.focus = Some(id);
        }
        let lit = hover || (focused && self.state.keyboard);
        let frame = if !enabled { 3 } else if held || accepted || clicked { 1 } else if lit { 2 } else { 0 };
        let color = if !enabled { [76, 76, 80, 255] } else if lit || pressed { [0, 0, 255, 255] } else { [16, 16, 18, 255] };
        if let Some(img) = sheet {
            let fh = img.height as f32 / 4.0;
            self.image(img, [0.0, frame as f32 * fh, img.width as f32, fh], r, true);
        } else {
            let (top, bottom, edge) = if !enabled {
                ([92, 96, 100, 255], [62, 66, 70, 255], [70, 74, 78, 255])
            } else if held || accepted || clicked {
                ([196, 204, 214, 255], [118, 128, 140, 255], [90, 240, 110, 255])
            } else if lit {
                ([176, 184, 194, 255], [104, 114, 126, 255], [226, 232, 240, 255])
            } else {
                ([150, 156, 164, 255], [88, 94, 102, 255], [208, 212, 218, 255])
            };
            self.round_box(r, 5.0, 1.0, top, bottom, edge, Some([255, 255, 255, 54]));
        }
        self.blank_key_label(FontKind::ButtonPrimary, r, label, color);
        if focused && sheet.is_none() {
            self.focus_ring(r);
        }
        pressed
    }

    /// A separate pointer rectangle lets a painted label share its button's actions and hover state.
    #[allow(clippy::too_many_arguments)]
    pub fn button_art_hit(&mut self, key: &str, r: Rect, hit: Rect, label: &str, style: ButtonStyle, enabled: bool, sound: &'static str, sheet: Option<&Image>) -> bool {
        // The tests read a button by its label (a hotspot's is the art's, not drawn).
        #[cfg(test)]
        self.out.texts.push(label.to_string());
        let id = Id::of(key);
        let focused = enabled && self.focusable(id, r);
        let hover = enabled && self.hovered(hit);
        let (clicked, activated) = if enabled { self.button_pointer(id, hit, sound) } else { (false, false) };
        let held = self.state.held_button.is_some_and(|(owner, _)| owner == id);
        let accepted = enabled && self.accepted(id);
        let pressed = activated || accepted;
        if accepted && !clicked && sound != "none" {
            self.state.sounds.push((sound, 0.6));
        }
        if clicked {
            self.state.focus = Some(id);
        }
        let dim = |c: [u8; 4]| if enabled { c } else { [c[0], c[1], c[2], (c[3] as f32 * 0.45) as u8] };
        // The longer strips carry extra animation below the four control states.
        // The Options strip contains four equal frames at higher resolution.
        let height = if style == ButtonStyle::Options { sheet.map_or(r[3], |img| img.height as f32 / 4.0) } else { r[3] };
        let sheet = sheet.filter(|img| img.height as f32 >= height * 4.0);
        match style {
            ButtonStyle::ToggleArt { selected } => {
                let lit = hover || (focused && self.state.keyboard);
                if let Some(img) = sheet {
                    let frame = u8::from(selected) + 2 * u8::from(lit);
                    self.image(img, [0.0, height * frame as f32, img.width as f32, height], r, false);
                } else if selected || lit {
                    let c = if lit { [0, 255, 0, 255] } else { WHITE };
                    self.round_box([r[0] + 5.0, r[1] + 5.0, 15.0, 15.0], 7.5, 1.0, c, c, WHITE, None);
                }
            }
            ButtonStyle::Hotspot | ButtonStyle::AnimatedGo | ButtonStyle::Options if sheet.is_some() => {
                let img = sheet.unwrap();
                let lit = hover || (focused && self.state.keyboard);
                let frame = if !enabled {
                    3
                } else if held || accepted || clicked {
                    1
                } else if style == ButtonStyle::AnimatedGo && img.height as f32 >= height * 12.0 {
                    // Both sweeps use the same clock so hovering preserves the stripe's position.
                    let start = if lit { 8 } else { 4 };
                    start + (self.input.now_ms / 240.0) as usize % 4
                } else if lit { 2 } else { 0 };
                let y = height * frame as f32;
                let width = img.width as f32;
                if style == ButtonStyle::Options && width > 4.0 * height {
                    // Preserve the lettering at 40 stage pixels and squeeze only the steel ends.
                    let edge = (r[2] - 40.0) / 2.0;
                    let quarter = width / 4.0;
                    for (sx, sw, dx, dw) in [
                        (0.0, quarter, 0.0, edge),
                        (quarter, 2.0 * quarter, edge, 40.0),
                        (3.0 * quarter, quarter, edge + 40.0, edge),
                    ] {
                        self.image(img, [sx, y, sw, height], [r[0] + dx, r[1], dw, r[3]], true);
                    }
                } else {
                    self.image(img, [0.0, y, width, height], r, style == ButtonStyle::Options);
                }
            }
            ButtonStyle::Hotspot | ButtonStyle::AnimatedGo => {
                // `.stage-hotspot`: 16 px corners; disabled, darkened with a grey 2 px ring inside.
                if !enabled {
                    self.round_box(r, 16.0, 2.0, [0, 0, 0, 153], [0, 0, 0, 153], [120, 120, 120, 179], None);
                } else if hover {
                    self.round_box(r, 16.0, 0.0, [255, 255, 255, 46], [255, 255, 255, 46], [0; 4], None);
                }
            }
            ButtonStyle::Normal | ButtonStyle::Primary | ButtonStyle::Utility => {
                // base.css `button` (`--panel`, `--panel-edge`, the accent edge on hover) and `button.primary`; in a
                // panel 3 px corners (`.stage-panel button`), in the top corner the page's 8 px on black at 0.72.
                let accent = [0xf2, 0xa5, 0x16, 255];
                let (bg, edge, fg) = match style {
                    ButtonStyle::Primary => (accent, accent, [0x1a, 0x12, 0x06, 255]),
                    ButtonStyle::Utility => ([0, 0, 0, 184], if hover { accent } else { [0x2a, 0x32, 0x3a, 255] }, TEXT),
                    _ => ([0x17, 0x1c, 0x21, 255], if hover { accent } else { [0x2a, 0x32, 0x3a, 255] }, TEXT),
                };
                let radius = if style == ButtonStyle::Utility { 8.0 } else { 3.0 };
                self.round_box(r, radius, 1.0, dim(bg), dim(bg), dim(edge), None);
                let font = if style == ButtonStyle::Primary { FontKind::Bold } else { FontKind::Body };
                self.text_in(font, r, label, dim(fg), Align::Centre);
            }
            ButtonStyle::Close => {
                // No box until the pointer is over it, then the top corner's (`.stage-utility` with the accent edge of
                // `button:hover`); the X keeps a soft shadow to stand out on the classic art.
                if hover {
                    self.round_box(r, 8.0, 1.0, [0, 0, 0, 184], [0, 0, 0, 184], [0xf2, 0xa5, 0x16, 255], None);
                }
                let (w, h) = (self.text_width(FontKind::Bold, label), self.line_height(FontKind::Bold));
                let (x, y) = ((r[0] + (r[2] - w) / 2.0).round(), (r[1] + (r[3] - h) / 2.0).round());
                self.text_shadowed(FontKind::Bold, x, y, label, dim(if hover { WHITE } else { TEXT }), SOFT_SHADOW);
            }
            ButtonStyle::Window { fullscreen } => {
                if hover {
                    self.round_box(r, 8.0, 1.0, [0, 0, 0, 184], [0, 0, 0, 184], [0xf2, 0xa5, 0x16, 255], None);
                }
                let color = dim(if hover { WHITE } else { TEXT });
                // The box: 11 px with a 2 px top edge (the title bar), as the desktop's maximise; full screen shows the
                // restore pair, a smaller box behind and to the top right of the front one.
                let outline = |ui: &mut Self, b: Rect| {
                    ui.fill([b[0] - 1.0, b[1] + 1.0, b[2] + 2.0, b[3] + 2.0], [0, 0, 0, 110]);
                    ui.fill([b[0], b[1], b[2], 2.0], color);
                    ui.fill([b[0], b[1] + b[3] - 1.0, b[2], 1.0], color);
                    ui.fill([b[0], b[1], 1.0, b[3]], color);
                    ui.fill([b[0] + b[2] - 1.0, b[1], 1.0, b[3]], color);
                };
                let (cx, cy) = ((r[0] + r[2] / 2.0).round(), (r[1] + r[3] / 2.0).round());
                if fullscreen {
                    let back = [cx - 3.0, cy - 6.0, 9.0, 9.0];
                    self.fill([back[0], back[1], back[2], 2.0], color);
                    self.fill([back[0] + back[2] - 1.0, back[1], 1.0, back[3]], color);
                    outline(self, [cx - 6.0, cy - 3.0, 9.0, 9.0]);
                } else {
                    outline(self, [cx - 6.0, cy - 6.0, 12.0, 12.0]);
                }
            }
            ButtonStyle::Options => {
                if hover {
                    self.round_box(r, 8.0, 1.0, [0, 0, 0, 184], [0, 0, 0, 184], [0xf2, 0xa5, 0x16, 255], None);
                }
                let color = dim(if hover { WHITE } else { TEXT });
                let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
                self.gear_icon(cx + 0.5, cy + 0.5, [0, 0, 0, 110]);
                self.gear_icon(cx, cy, color);
            }
            ButtonStyle::Opponents => {
                // 12 px corners, the stage buttons' blue gradient and edge, white in the big buttons' italic 700
                // Arial (`.stage-button`, user 2026-12-15) at 12 px, 10 px for a label too long for it.
                self.round_box(r, 12.0, 1.0, dim([0x56, 0x63, 0x7f, 255]), dim([0x2b, 0x33, 0x48, 255]), dim([0x6c, 0x7f, 0xb3, 255]), None);
                let font = if self.text_width(FontKind::ArialPx(12, true), label) <= r[2] - 12.0 { FontKind::ArialPx(12, true) } else { FontKind::ArialPx(10, true) };
                self.text_in(font, r, label, dim(WHITE), Align::Centre);
            }
            ButtonStyle::Tab { selected } => {
                // A folder's tab (`.race-tab`): the open one higher and lit, the others lower and darker. Their feet go
                // under the page (`tab_page`), which is drawn after them.
                if selected {
                    self.round_box([r[0], r[1], r[2], r[3] + 5.0], 5.0, 1.0, TAB_PAGE, TAB_PAGE, TAB_EDGE, None);
                    self.fill([r[0] + 3.0, r[1], r[2] - 6.0, 2.0], GOLD);
                    self.text_in(FontKind::ArialPx(12, true), r, label, GOLD, Align::Centre);
                } else {
                    let bg = if hover { [0x18, 0x20, 0x36, 255] } else { [0x0d, 0x12, 0x20, 255] };
                    let low = [r[0], r[1] + 4.0, r[2], r[3] - 5.0];
                    self.round_box([low[0], low[1], low[2], low[3] + 5.0], 5.0, 1.0, bg, bg, [0x3d, 0x49, 0x68, 255], None);
                    self.text_in(FontKind::ArialPx(11, true), low, label, if hover { [0xdf, 0xe6, 0xff, 255] } else { [0x8f, 0x9b, 0xb8, 255] }, Align::Centre);
                }
            }
            ButtonStyle::Bar { current, go, primary } => {
                // screens.css `.stage-button` and its `:hover`, `.current` and `.primary` gradients, top to bottom; 8 px
                // corners (22 px for GO), the inset highlight of white at 0.25.
                let (top, bottom, edge, fg) = if primary && hover {
                    ([0xff, 0xd5, 0x6a], [0xd8, 0x9c, 0x22], [0xf2, 0xc1, 0x4e, 255], [0x1b, 0x1b, 0x1b, 255])
                } else if primary {
                    ([0xf2, 0xc1, 0x4e], [0xc4, 0x8d, 0x1c], [0xf2, 0xc1, 0x4e, 255], [0x1b, 0x1b, 0x1b, 255])
                } else if current {
                    ([0x2b, 0x33, 0x48], [0x1a, 0x20, 0x30], GOLD, GOLD)
                } else if hover {
                    ([0x6a, 0x7a, 0xa0], [0x36, 0x41, 0x63], [0x6c, 0x7f, 0xb3, 255], WHITE)
                } else {
                    ([0x56, 0x63, 0x7f], [0x2b, 0x33, 0x48], [0x6c, 0x7f, 0xb3, 255], WHITE)
                };
                let rgba = |c: [u8; 3]| [c[0], c[1], c[2], 255];
                let radius = if go { 22.0 } else { 8.0 };
                self.round_box(r, radius, 1.0, dim(rgba(top)), dim(rgba(bottom)), dim(edge), Some(dim([255, 255, 255, 64])));
                // `.stage-button`: italic 700 13 px Arial, 20 px for GO and 15 px for the primary; a label wider than
                // the button (less its 6 px sides) wraps onto lines 1.1 em apart, centred as a block.
                let font = if go {
                    FontKind::Go
                } else if primary {
                    FontKind::ButtonPrimary
                } else {
                    FontKind::Button
                };
                let color = dim(if go { GREEN } else { fg });
                let lines = if self.sys(font).is_some() { self.wrap(font, label, r[2] - 12.0) } else { vec![label.to_string()] };
                if lines.len() > 1 {
                    let step = font.style().map(|st| st.px * 1.1).unwrap_or(14.0);
                    let lh = self.line_height(font);
                    let top = r[1] + (r[3] - step * lines.len() as f32) / 2.0 + (step - lh) / 2.0;
                    for (i, line) in lines.iter().enumerate() {
                        let w = self.text_width(font, line);
                        self.text_clipped(font, (r[0] + (r[2] - w) / 2.0).round(), (top + i as f32 * step).round(), line, color, None);
                    }
                } else {
                    self.text_in(font, r, label, color, Align::Centre);
                }
            }
            ButtonStyle::Link { current } => {
                let c = if current { GOLD } else if hover { WHITE } else { TEXT };
                self.text_in(FontKind::Body, r, label, dim(c), Align::Left);
            }
        }
        if focused && sheet.is_none() {
            self.focus_ring(r);
        }
        pressed
    }

    /// An eight-toothed gear about (`cx`, `cy`), 15 stage pixels across, in half-pixel rows: the ring between the hole
    /// and the body, the teeth out to the rim.
    fn gear_icon(&mut self, cx: f32, cy: f32, color: [u8; 4]) {
        const STEP: f32 = 0.5;
        let (rim, body, hole) = (7.5f32, 5.4f32, 2.3f32);
        let n = (rim * 2.0 / STEP) as i32;
        for row in 0..n {
            let y = -rim + (row as f32 + 0.5) * STEP;
            let mut run: Option<f32> = None;
            for col in 0..=n {
                let x = -rim + (col as f32 + 0.5) * STEP;
                let d = (x * x + y * y).sqrt();
                // A tooth over a third of each eighth of the turn, centred on it.
                let a = y.atan2(x).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * 8.0;
                let tooth = (a.fract() - 0.5).abs() < 0.2;
                let on = col < n && d > hole && (d <= body || (tooth && d <= rim));
                match (on, run) {
                    (true, None) => run = Some(x - STEP / 2.0),
                    (false, Some(x0)) => {
                        self.fill([cx + x0, cy + y - STEP / 2.0, x - STEP / 2.0 - x0, STEP], color);
                        run = None;
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn field_border(&mut self, r: Rect, edge: [u8; 4]) {
        if self.skin != Skin::Classic {
            self.frame_rect(r, edge);
            return;
        }
        let [x, y, w, h] = r;
        for (i, dark, light) in [(0.0, 17, 255), (1.0, 119, 221)] {
            let a = [dark, dark, dark, 255];
            let b = [light, light, light, 255];
            self.fill([x + i, y + i, w - i * 2.0, 1.0], a);
            self.fill([x + i, y + i, 1.0, h - i * 2.0], a);
            self.fill([x + i, y + h - i - 1.0, w - i * 2.0, 1.0], b);
            self.fill([x + w - i - 1.0, y + i, 1.0, h - i * 2.0], b);
        }
    }

    fn option_color(&self, lit: bool) -> [u8; 4] {
        if self.skin_is_classic() {
            if lit { [255, 255, 0, 255] } else { WHITE }
        } else if lit {
            [0x1a, 0x12, 0x06, 255]
        } else {
            TEXT
        }
    }

    fn dropdown_inset(&self) -> f32 {
        if self.skin_is_classic() { 6.0 } else { 4.0 }
    }

    fn dropdown_arrow(&mut self, r: Rect, color: [u8; 4]) {
        let (ax, ay, step, ink) = if self.skin_is_classic() {
            (r[0] + r[2] - 13.0, (r[1] + (r[3] - 4.0) / 2.0).round(), 1.0, WHITE)
        } else {
            (r[0] + r[2] - 10.0, r[1] + r[3] / 2.0 - 1.0, 0.5, color)
        };
        for k in 0..4 {
            self.fill([ax + k as f32, ay + k as f32 * step, 7.0 - 2.0 * k as f32, 1.0], ink);
        }
    }

    fn field_colors(&self, bg: [u8; 4], lit: bool) -> ([u8; 4], [u8; 4], [u8; 4]) {
        if self.skin == Skin::Classic {
            ([0, 0, 0, 255], if lit { [255, 255, 0, 255] } else { WHITE }, [180, 180, 180, 255])
        } else {
            (bg, colors::TEXT, colors::MUTED)
        }
    }

    /// A text box (`<input type=text>`): the click or A opens it for typing, Enter keeps what was typed, Escape puts
    /// it back. True when a new value was kept.
    pub fn text_field(&mut self, key: &str, r: Rect, value: &mut String, max: usize) -> bool {
        self.text_field_styled(key, r, value, max, FontKind::Body, [0x0d, 0x10, 0x13, 230], [0x2a, 0x32, 0x3a, 255], 4.0)
    }

    /// `text_field` in its own font, background, border and left padding (the track filter's `.race-track-filter`).
    #[allow(clippy::too_many_arguments)]
    pub fn text_field_styled(&mut self, key: &str, r: Rect, value: &mut String, max: usize, font: FontKind, bg: [u8; 4], edge: [u8; 4], pad: f32) -> bool {
        let id = Id::of(key);
        let focused = self.focusable(id, r);
        if !self.shut() { self.state.text_fields.push(id); }
        if self.starts_typing(focused) {
            self.state.edit = Some(Edit::Text { id, buffer: value.clone() });
        }
        let clicked = self.click_in(r);
        let editing = matches!(&self.state.edit, Some(Edit::Text { id: e, .. }) if *e == id);
        if !editing && (clicked || self.accepted(id)) {
            self.state.focus = Some(id);
            self.state.edit = Some(Edit::Text { id, buffer: value.clone() });
            return false;
        }
        let mut kept = false;
        if self.blurred_text.as_ref().is_some_and(|(old, _)| *old == id) {
            if let Some((_, buffer)) = self.blurred_text.take() {
                kept = buffer != *value;
                *value = buffer;
            }
        }
        if editing && !self.shut() {
            let leave = self.input.pressed && !self.pointer.is_some_and(|p| inside(r, p));
            if let Some(Edit::Text { buffer, .. }) = &mut self.state.edit {
                for ch in self.input.text.chars() {
                    if !ch.is_control() && buffer.chars().count() < max {
                        buffer.push(ch);
                    }
                }
                if self.input.keys.contains(&Key::Backspace) {
                    buffer.pop();
                }
            }
            let enter = self.accept && self.state.focus == Some(id);
            if enter || leave || self.state.focus != Some(id) {
                self.accept = false;
                if let Some(Edit::Text { buffer, .. }) = self.state.edit.take() {
                    if buffer != *value {
                        *value = buffer;
                        kept = true;
                    }
                }
            }
        }
        let editing = matches!(&self.state.edit, Some(Edit::Text { id: e, .. }) if *e == id);
        let shown = match &self.state.edit {
            Some(Edit::Text { id: e, buffer }) if *e == id => buffer.clone(),
            _ => value.clone(),
        };
        let (paper, ink, _) = self.field_colors(bg, editing || focused || self.hovered(r));
        self.fill(r, paper);
        self.field_border(r, if editing { GOLD } else { edge });
        let k = font;
        let lh = self.line_height(k);
        let y = (r[1] + (r[3] - lh) / 2.0).round();
        let w = self.text_clipped(k, r[0] + pad, y, &shown, ink, Some(r));
        if editing && (self.input.now_ms / 500.0) as i64 % 2 == 0 {
            self.fill([r[0] + pad + 1.0 + w, y, 1.0, lh], ink);
        }
        if focused {
            self.focus_ring(r);
        }
        kept
    }

    /// Up and down arrows stacked in `r` (a number box's spinner, as the browser's `<input type=number>` shows): +1
    /// for a press of the top one, -1 for the bottom one, else 0. The wheel over the arrows steps too.
    pub fn spin_buttons(&mut self, r: Rect) -> i32 {
        let half = (r[3] / 2.0).floor();
        let up = [r[0], r[1], r[2], half];
        let down = [r[0], r[1] + half, r[2], r[3] - half];
        let mut step = 0;
        for (k, (b, dir)) in [(up, 1), (down, -1)].into_iter().enumerate() {
            let hover = self.hovered(b);
            let id = Id::of(if k == 0 { "spinner.up" } else { "spinner.down" });
            if self.button_pointer(id, b, PRESS_SOUND).1 {
                step = dir;
            }
            let edge = if hover { [0xf2, 0xa5, 0x16, 255] } else { [0x2a, 0x32, 0x3a, 255] };
            let (paper, ink, _) = self.field_colors([0x17, 0x1c, 0x21, 255], hover);
            self.fill(b, paper);
            if !self.skin_is_classic() { self.field_border(b, edge); }
            // A small triangle, 1 px rows: 7 wide at its base, 4 rows high, centred.
            let cx = (b[0] + b[2] / 2.0).floor();
            let top = (b[1] + (b[3] - 4.0) / 2.0).round();
            for row in 0..4 {
                let w = if k == 0 { row } else { 3 - row } as f32;
                self.fill([cx - w, top + row as f32, w * 2.0 + 1.0, 1.0], if hover { GOLD } else { ink });
            }
        }
        let wheel = self.wheel_over(r);
        if step == 0 && wheel != 0.0 {
            step = if wheel < 0.0 { 1 } else { -1 };
        }
        step
    }

    /// The text being typed in `key`'s box, while it is open.
    pub fn editing_text(&self, key: &str) -> Option<&str> {
        match &self.state.edit {
            Some(Edit::Text { id, buffer }) | Some(Edit::Combo { id, buffer, .. }) if *id == Id::of(key) => Some(buffer),
            _ => None,
        }
    }

    /// A combo box (OMC only, user 2026-12-14): a text box with its list dropping just below it, as the other drop-downs
    /// draw theirs. A click on the box or A opens it for typing with the list; the arrow at its right shows it too.
    /// With `filter` the typing starts empty and narrows the list to the rows holding every word typed (the text kept
    /// shows faded meanwhile), and only a row picked changes anything; without it the box edits `text` itself and the
    /// list offers rows to put in it. The D-pad or the pointer highlights a row, a click or A/Enter picks it, B/Escape
    /// puts it back, a click elsewhere closes it (keeping what was typed, without `filter`).
    #[allow(clippy::too_many_arguments)]
    pub fn combo(&mut self, key: &str, r: Rect, text: &mut String, max: usize, options: &[String], filter: bool, enabled: bool) -> ComboEvent {
        let id = Id::of(key);
        let focused = enabled && self.focusable(id, r);
        let mut event = ComboEvent::default();
        if enabled && !self.shut() {
            let current = options.iter().position(|o| o == text);
            if let Some(i) = self.step_dropdown(id, current, options.len()) {
                *text = options[i].clone();
                event.picked = Some(i);
            }
        }
        if self.starts_typing(focused) {
            let buffer = if filter { String::new() } else { text.clone() };
            self.state.edit = Some(Edit::Combo { id, buffer, highlight: None, top: 0, dragging: false });
        }
        let open = matches!(&self.state.edit, Some(Edit::Combo { id: e, .. }) if *e == id);
        let row_h = self.line_height(FontKind::Body) + 4.0;
        if !open {
            if enabled && (self.click_in(r) || self.accepted(id)) {
                self.state.focus = Some(id);
                let buffer = if filter { String::new() } else { text.clone() };
                // Opened on the row in the box, when the list has it.
                let at = if filter { None } else { options.iter().position(|o| o == text) };
                self.state.edit = Some(Edit::Combo { id, buffer, highlight: at, top: at.map_or(0, |a| a.saturating_sub(6)), dragging: false });
            }
        } else if !self.shut() {
            let Some(Edit::Combo { buffer: mut buf, highlight: mut h, mut top, dragging: held, .. }) = self.state.edit.clone() else { unreachable!() };
            let mut dragging = held && self.input.down;
            let before = buf.clone();
            for ch in self.input.text.chars() {
                if !ch.is_control() && buf.chars().count() < max {
                    buf.push(ch);
                }
            }
            if self.input.keys.contains(&Key::Backspace) {
                buf.pop();
            }
            let rows = combo_rows(options, &buf, filter);
            if buf != before {
                // Typing starts the list over: the first match highlighted when filtering.
                h = (filter && !rows.is_empty()).then_some(0);
                top = 0;
            }
            let n = rows.len();
            let shown = n.min(12);
            let list_h = shown.max(1) as f32 * row_h + 2.0;
            let below = r[1] + r[3] + list_h <= 478.0;
            let list = [r[0], if below { r[1] + r[3] } else { r[1] - list_h }, r[2].max(120.0), list_h];
            if let Some(d) = self.moved {
                if n > 0 {
                    h = Some(match (d, h) {
                        (Dir::Up | Dir::Left, Some(k)) => k.saturating_sub(1),
                        (Dir::Up | Dir::Left, None) => top.min(n - 1),
                        (_, Some(k)) => (k + 1).min(n - 1),
                        (_, None) => top.min(n - 1),
                    });
                }
            }
            let max_top = n.saturating_sub(shown);
            // Only navigation should reveal the highlight. A mouse hover can
            // remain on a distant row while the user scrolls with the bar.
            if self.moved.is_some() {
                if let Some(k) = h {
                    top = top.clamp((k + 1).saturating_sub(shown), k);
                }
            }
            self.state.popup_list = Some(list);
            if self.pointer.is_some_and(|p| inside(list, p)) && self.input.wheel != 0.0 {
                top = (top as f32 + self.input.wheel * 3.0).round().clamp(0.0, max_top as f32) as usize;
            }
            top = top.min(max_top);
            // The scroll bar, with more rows than are shown, as `select`'s: pressed, its thumb follows the pointer while
            // held, and a press on the bar off the thumb jumps it there (it was drawn only, user 2026-12-15).
            let bar = (n > shown).then(|| [list[0] + list[2] - 9.0, list[1] + 1.0, 8.0, list[3] - 2.0]);
            let thumb_h = bar.map_or(0.0, |b| (b[3] * shown as f32 / n as f32).max(12.0));
            let rows_w = if bar.is_some() { list[2] - 9.0 } else { list[2] };
            let row_at = |p: [f32; 2], top: usize| top + ((p[1] - list[1] - 1.0) / row_h).max(0.0) as usize;
            let mut close = false;
            if self.input.pressed {
                self.consumed_click = true;
                match self.pointer {
                    Some(p) if bar.is_some_and(|b| inside(b, p)) => dragging = true,
                    Some(p) if inside(list, p) => {
                        let k = row_at(p, top);
                        if k < n {
                            event.picked = Some(rows[k]);
                        }
                        close = true;
                    }
                    // A click in the box keeps typing.
                    Some(p) if inside(r, p) => {}
                    _ => {
                        close = true;
                        if !filter && buf != *text {
                            event.entered = true;
                        }
                    }
                }
            } else if let Some(p) = self.pointer.filter(|p| !dragging && inside([list[0], list[1], rows_w, list[3]], *p)) {
                if !self.state.keyboard {
                    let k = row_at(p, top);
                    if k < n {
                        h = Some(k);
                    }
                }
            }
            if let (true, Some(b), Some(p)) = (dragging, bar, self.pointer) {
                let share = ((p[1] - b[1] - thumb_h / 2.0) / (b[3] - thumb_h).max(1.0)).clamp(0.0, 1.0);
                top = (share * max_top as f32).round() as usize;
            }
            // Never accept an invisible choice after manually scrolling.
            h = h.filter(|&k| (top..top + shown).contains(&k));
            if self.accept && self.state.focus == Some(id) {
                self.accept = false;
                match h.filter(|&k| k < n) {
                    Some(k) => event.picked = Some(rows[k]),
                    None => event.entered = !filter,
                }
                close = true;
            }
            if self.state.focus != Some(id) {
                close = true;
            }
            if let Some(k) = event.picked {
                *text = options[k].clone();
            } else if event.entered {
                *text = buf.clone();
            }
            if close {
                self.state.edit = None;
            } else {
                self.state.edit = Some(Edit::Combo { id, buffer: buf.clone(), highlight: h, top, dragging });
                // The open list, drawn over everything, as `select` draws its own.
                let was_under = std::mem::replace(&mut self.under, false);
                let mut q = Vec::new();
                let map = self.map;
                let fill = |q: &mut Vec<Quad>, rr: Rect, c: [u8; 4]| q.push(Quad { rotate_ccw: false, image: SOLID, src: [0.0, 0.0, 1.0, 1.0], dst: map.to_window(rr), color: c, smooth: false, clip: None });
                fill(&mut q, list, if self.skin_is_classic() { [0, 0, 0, 255] } else { [0x10, 0x14, 0x1c, 250] });
                fill(&mut q, [list[0], list[1], list[2], 1.0], GOLD);
                fill(&mut q, [list[0], list[1] + list[3] - 1.0, list[2], 1.0], GOLD);
                fill(&mut q, [list[0], list[1], 1.0, list[3]], GOLD);
                fill(&mut q, [list[0] + list[2] - 1.0, list[1], 1.0, list[3]], GOLD);
                if let Some(b) = bar {
                    fill(&mut q, b, [0x22, 0x28, 0x30, 255]);
                    let y = b[1] + (b[3] - thumb_h) * top as f32 / max_top.max(1) as f32;
                    fill(&mut q, [b[0] + 1.0, y, b[2] - 2.0, thumb_h], if dragging { GOLD } else { MUTED });
                }
                if n == 0 {
                    let rr = [list[0] + 1.0, list[1] + 1.0, rows_w - 2.0, row_h];
                    let before = self.out.over.len();
                    self.text_in(FontKind::Body, [rr[0] + 2.0, rr[1], rr[2] - 4.0, rr[3]], "-", MUTED, Align::Left);
                    q.extend(self.out.over.drain(before..));
                }
                for (k, &opt) in rows.iter().enumerate().skip(top).take(shown) {
                    let rr = [list[0] + 1.0, list[1] + 1.0 + (k - top) as f32 * row_h, rows_w - 2.0, row_h];
                    let lit = h == Some(k);
                    if lit && !self.skin_is_classic() {
                        fill(&mut q, rr, [0xf2, 0xa5, 0x16, 255]);
                    }
                    let before = self.out.over.len();
                    self.text_in(FontKind::Body, [rr[0] + 2.0, rr[1], rr[2] - 4.0, rr[3]], &options[opt], self.option_color(lit), Align::Left);
                    q.extend(self.out.over.drain(before..));
                }
                self.popup.extend(q);
                self.under = was_under;
            }
        }
        // The box: the text kept, or what is being typed with its caret; the arrow at the right.
        let editing = matches!(&self.state.edit, Some(Edit::Combo { id: e, .. }) if *e == id);
        let typed = match &self.state.edit {
            Some(Edit::Combo { id: e, buffer, .. }) if *e == id => Some(buffer.clone()),
            _ => None,
        };
        let dim = |c: [u8; 4]| {
            if enabled {
                c
            } else {
                [c[0], c[1], c[2], c[3] / 2]
            }
        };
        let (paper, ink, arrow) = self.field_colors([0x0d, 0x10, 0x13, 230], open || focused || self.hovered(r));
        self.fill(r, dim(paper));
        self.field_border(r, dim(if editing { GOLD } else { [0x2a, 0x32, 0x3a, 255] }));
        let lh = self.line_height(FontKind::Body);
        let y = (r[1] + (r[3] - lh) / 2.0).round();
        let clip = [r[0], r[1], r[2] - if self.skin_is_classic() { 20.0 } else { 14.0 }, r[3]];
        let text_x = r[0] + self.dropdown_inset();
        match typed {
            Some(t) if filter && t.is_empty() => {
                // The truck kept, faded, until something is typed.
                self.text_clipped(FontKind::Body, text_x, y, text, if self.skin_is_classic() { ink } else { arrow }, Some(clip));
                if (self.input.now_ms / 500.0) as i64 % 2 == 0 {
                    self.fill([text_x, y, 1.0, lh], ink);
                }
            }
            Some(t) => {
                let w = self.text_clipped(FontKind::Body, text_x, y, &t, ink, Some(clip));
                if (self.input.now_ms / 500.0) as i64 % 2 == 0 {
                    self.fill([text_x + 1.0 + w, y, 1.0, lh], ink);
                }
            }
            None => {
                self.text_clipped(FontKind::Body, text_x, y, text, dim(ink), Some(clip));
            }
        }
        self.dropdown_arrow(r, dim(if editing { GOLD } else { arrow }));
        if focused {
            self.focus_ring(r);
        }
        event
    }

    /// A drop-down list (`<select>`): the click or A opens it, the D-pad or the pointer picks, A or a click keeps it,
    /// B puts it back. True when the choice changed.
    pub fn select(&mut self, key: &str, r: Rect, options: &[String], index: &mut usize, enabled: bool) -> bool {
        self.select_captioned(key, r, options, index, enabled, None)
    }

    /// `select` with its own caption in the box instead of the choice (OMC: the Races screen's Type, user 2026-12-14),
    /// centred, in gold while `lit`.
    pub fn select_captioned(&mut self, key: &str, r: Rect, options: &[String], index: &mut usize, enabled: bool, caption: Option<(&str, bool)>) -> bool {
        self.select_in(key, r, options, index, enabled, caption, FontKind::Body)
    }

    pub fn begin_text(&mut self, key: &str, rect: Rect, value: &str) {
        let id = Id::of(key);
        // Register the newly opened field now so finish() retains focus until its first draw.
        self.focusable(id, rect);
        self.state.focus = Some(id);
        self.state.edit = Some(Edit::Text { id, buffer: value.to_owned() });
    }

    pub fn funnel(&mut self, r: Rect, active: bool) {
        let ink = if active || self.hovered(r) { [255, 255, 0, 255] } else { WHITE };
        let x = r[0] + r[2] / 2.0;
        for i in 0..5 {
            let half = 6.0 - i as f32;
            self.fill([x - half, r[1] + 3.0 + i as f32, half * 2.0, 1.0], ink);
        }
        self.fill([x - 1.5, r[1] + 8.0, 3.0, 5.0], ink);
        self.fill([x - 1.5, r[1] + 13.0, 1.5, 1.0], ink);
    }

    /// A simple single-colour trophy for a track with a saved Hall of Fame recording, matching OpenMTM2's SVG icon.
    /// Hovering turns it blue like the classic menu keys' blue hover lettering.
    fn trophy(&mut self, x: f32, y: f32, hovered: bool, classic: bool, selected: bool) {
        const SHAPES: [(f32, f32, f32, f32); 15] = [
            (0.0, 1.0, 1.0, 3.0), (1.0, 1.0, 1.0, 1.0), (1.0, 3.0, 1.0, 1.0),
            (11.0, 1.0, 1.0, 3.0), (10.0, 1.0, 1.0, 1.0), (10.0, 3.0, 1.0, 1.0),
            (2.0, 0.0, 8.0, 1.0), (2.0, 1.0, 8.0, 3.0), (3.0, 4.0, 6.0, 1.0), (4.0, 5.0, 4.0, 1.0),
            (5.0, 6.0, 2.0, 2.0),
            (4.0, 8.0, 4.0, 1.0), (3.0, 9.0, 6.0, 1.0), (2.0, 10.0, 8.0, 1.0), (1.0, 11.0, 10.0, 1.0),
        ];
        let color = if hovered {
            [0, 0, 255, 255]
        } else if classic && !selected {
            [0x8a, 0x65, 0x00, 255]
        } else {
            GOLD
        };
        for &(dx, dy, w, h) in &SHAPES {
            self.fill([x + dx, y + dy, w, h], color);
        }
    }

    /// `select_captioned` in its own font, for its box and its list (OMC: the CPR garage's choices in the size of their
    /// labels, user 2026-12-14).
    #[allow(clippy::too_many_arguments)]
    pub fn select_in(&mut self, key: &str, r: Rect, options: &[String], index: &mut usize, enabled: bool, caption: Option<(&str, bool)>, font: FontKind) -> bool {
        let id = Id::of(key);
        let focused = enabled && self.focusable(id, r);
        let open = matches!(self.state.edit, Some(Edit::Select { id: e, .. }) if e == id);
        let n = options.len();
        let row_h = self.line_height(font) + 4.0;
        // The list opens below, or above when there is no room. A long one scrolls: the wheel, the bar on its right
        // (dragged or clicked), the keys (an HTML <select>'s list, as OpenMTM2's screens have it).
        let shown = n.min(14);
        let list_h = shown as f32 * row_h + 2.0;
        let below = r[1] + r[3] + list_h <= 478.0;
        let track_types = key == "races.type" && self.skin_is_classic();
        let list = if track_types {
            let width = options.iter().map(|s| self.text_width(font, s) + 20.0).fold(122.0, f32::max).min(440.0);
            [r[0], r[1] + r[3], width, list_h]
        } else {
            [r[0], if below { r[1] + r[3] } else { r[1] - list_h }, r[2].max(120.0), list_h]
        };
        let mut changed = false;
        if enabled && !self.shut() {
            if let Some(i) = self.step_dropdown(id, Some(*index), n) {
                *index = i;
                changed = true;
            }
        }
        if open && !self.shut() {
            let Some(Edit::Select { highlight, top: kept, dragging: held, .. }) = self.state.edit.clone() else { unreachable!() };
            self.state.popup_list = Some(list);
            let mut h = highlight;
            let max_top = n.saturating_sub(shown);
            let mut top = kept.min(max_top);
            let mut dragging = held && self.input.down;
            if let Some(d) = self.moved {
                h = match d {
                    Dir::Up | Dir::Left => h.saturating_sub(1),
                    _ => (h + 1).min(n.saturating_sub(1)),
                };
                // The keys keep the highlighted row in view.
                if h < top {
                    top = h;
                } else if h >= top + shown {
                    top = h + 1 - shown;
                }
            }
            // The scroll bar, with more rows than are shown.
            let bar = (n > shown).then(|| [list[0] + list[2] - 9.0, list[1] + 1.0, 8.0, list[3] - 2.0]);
            let thumb_h = bar.map_or(0.0, |b| (b[3] * shown as f32 / n as f32).max(12.0));
            let rows_w = if bar.is_some() { list[2] - 9.0 } else { list[2] };
            if self.pointer.is_some_and(|p| inside(list, p)) && self.input.wheel != 0.0 {
                top = (top as f32 + self.input.wheel * 3.0).round().clamp(0.0, max_top as f32) as usize;
            }
            let row_at = |p: [f32; 2], top: usize| top + ((p[1] - list[1] - 1.0) / row_h).max(0.0) as usize;
            let mut pick = None;
            if self.input.pressed {
                self.consumed_click = true;
                match (self.pointer, bar) {
                    (Some(p), Some(b)) if inside(b, p) => dragging = true,
                    (Some(p), _) if inside(list, p) => pick = Some(row_at(p, top)),
                    _ => self.state.edit = None,
                }
            } else if let Some(p) = self.pointer.filter(|p| !dragging && inside([list[0], list[1], rows_w, list[3]], *p)) {
                if !self.state.keyboard {
                    h = row_at(p, top).min(n.saturating_sub(1));
                }
            }
            // The thumb follows the pointer while held (a click on the bar jumps it there).
            if let (true, Some(b), Some(p)) = (dragging, bar, self.pointer) {
                let share = ((p[1] - b[1] - thumb_h / 2.0) / (b[3] - thumb_h).max(1.0)).clamp(0.0, 1.0);
                top = (share * max_top as f32).round() as usize;
            }
            if self.accept && self.state.focus == Some(id) {
                self.accept = false;
                pick = Some(h);
            }
            if let Some(i) = pick.filter(|&i| i < n) {
                changed = i != *index;
                *index = i;
                self.state.edit = None;
            } else if let Some(Edit::Select { highlight, top: t, dragging: d, .. }) = &mut self.state.edit {
                *highlight = h;
                *t = top;
                *d = dragging;
            }
            if matches!(self.state.edit, Some(Edit::Select { id: e, .. }) if e == id) {
                let was_under = std::mem::replace(&mut self.under, false);
                // The open list, drawn over everything.
                let mut q = Vec::new();
                let map = self.map;
                let fill = |q: &mut Vec<Quad>, rr: Rect, c: [u8; 4]| q.push(Quad { rotate_ccw: false, image: SOLID, src: [0.0, 0.0, 1.0, 1.0], dst: map.to_window(rr), color: c, smooth: false, clip: None });
                fill(&mut q, list, if self.skin_is_classic() { [0, 0, 0, 255] } else { [0x10, 0x14, 0x1c, 250] });
                fill(&mut q, [list[0], list[1], list[2], 1.0], GOLD);
                fill(&mut q, [list[0], list[1] + list[3] - 1.0, list[2], 1.0], GOLD);
                fill(&mut q, [list[0], list[1], 1.0, list[3]], GOLD);
                fill(&mut q, [list[0] + list[2] - 1.0, list[1], 1.0, list[3]], GOLD);
                if let Some(b) = bar {
                    fill(&mut q, b, [0x22, 0x28, 0x30, 255]);
                    let y = b[1] + (b[3] - thumb_h) * top as f32 / max_top.max(1) as f32;
                    fill(&mut q, [b[0] + 1.0, y, b[2] - 2.0, thumb_h], if dragging { GOLD } else { MUTED });
                }
                for (k, opt) in options.iter().enumerate().skip(top).take(shown) {
                    let rr = [list[0] + 1.0, list[1] + 1.0 + (k - top) as f32 * row_h, rows_w - 2.0, row_h];
                    if k == h && !self.skin_is_classic() {
                        fill(&mut q, rr, [0xf2, 0xa5, 0x16, 255]);
                    }
                    let before = self.out.over.len();
                    self.text_in(font, [rr[0] + 2.0, rr[1], rr[2] - 4.0, rr[3]], opt, self.option_color(k == h), Align::Left);
                    q.extend(self.out.over.drain(before..));
                }
                self.popup.extend(q);
                self.under = was_under;
            }
        } else if enabled && (self.click_in(r) || self.accepted(id)) && n > 0 {
            self.state.focus = Some(id);
            let h = (*index).min(n - 1);
            // Opened with the chosen row in view, near the middle.
            let top = h.saturating_sub(n.min(14) / 2).min(n.saturating_sub(n.min(14)));
            self.state.edit = Some(Edit::Select { id, highlight: h, count: n, top, dragging: false });
        }
        let dim = |c: [u8; 4]| if enabled { c } else { [c[0], c[1], c[2], c[3] / 2] };
        let (paper, ink, arrow) = self.field_colors([0x0d, 0x10, 0x13, 230], open || focused || self.hovered(r));
        self.fill(r, dim(paper));
        self.field_border(r, dim(if open { GOLD } else { [0x2a, 0x32, 0x3a, 255] }));
        let label_width = r[2] - if self.skin_is_classic() { 20.0 } else { 14.0 };
        // A narrow one is the arrow alone (a text box's list of names beside it).
        if let Some((text, lit)) = caption {
            // The Races screen's stands over its column's words (`races.rs` `TYPE_INSET`).
            let (left, align) = if key == "races.type" && !self.skin_is_classic() { (crate::bitmap::screens::races::TYPE_INSET, Align::Left) } else { (2.0, Align::Centre) };
            self.text_in(font, [r[0] + left, r[1], label_width + 2.0 - left, r[3]], text, dim(if lit && self.skin != Skin::Classic { GOLD } else { ink }), align);
        } else if r[2] >= 40.0 {
            let label = options.get(*index).cloned().unwrap_or_default();
            // text_in adds two pixels inside its rectangle. Keep the right edge clear of the arrow.
            let left = self.dropdown_inset() - 2.0;
            self.text_in(font, [r[0] + left, r[1], label_width + 2.0 - left, r[3]], &label, dim(ink), Align::Left);
        }
        // The arrow.
        self.dropdown_arrow(r, dim(arrow));
        if focused {
            self.focus_ring(r);
        }
        changed
    }

    #[allow(clippy::too_many_arguments)]
    /// A slider (`<input type=range>`): dragged with the pointer, or taken by A and stepped with the D-pad (A keeps,
    /// B puts it back). True while its value changes.
    pub fn slider(&mut self, key: &str, r: Rect, min: f64, max: f64, step: f64, value: &mut f64, enabled: bool) -> bool {
        let id = Id::of(key);
        let focused = enabled && self.focusable(id, r);
        let before = *value;
        let snap = |v: f64| (((v - min) / step).round() * step + min).clamp(min, max);
        if enabled && self.click_in(r) {
            self.state.drag = Some(id);
            self.state.focus = Some(id);
        }
        if self.state.drag == Some(id) {
            if !self.input.down {
                self.state.drag = None;
            } else if let Some(p) = self.pointer {
                *value = snap(min + ((p[0] - r[0]) / r[2]).clamp(0.0, 1.0) as f64 * (max - min));
            }
        }
        let editing = matches!(self.state.edit, Some(Edit::Slider { id: e, .. }) if e == id);
        if editing {
            if let Some(d) = self.moved {
                *value = snap(*value + if matches!(d, Dir::Right | Dir::Up) { step } else { -step });
            }
            if self.accepted(id) {
                self.state.edit = None;
            }
        } else if enabled && self.accepted(id) {
            self.state.edit = Some(Edit::Slider { id, value: *value });
        }
        // B put it back: `Ui::new` dropped the edit; the value it had is restored.
        if let Some(Edit::Slider { id: e, value: v }) = &self.cancelled {
            if *e == id {
                *value = *v;
            }
        }
        if self.skin_is_classic() && key == "garage.transfer" {
            let [x, y, w, h] = r;
            let t = ((*value - min) / (max - min)).clamp(0.0, 1.0) as f32;
            let pos = (t * (w - 6.0)).round();
            let green = [0, 255, 0, 255];
            let blue = [0, 0, 255, 255];
            self.fill(r, blue);
            self.fill([x, y + 3.0, w, h - 6.0], [0, 0, 0, 255]);
            self.fill([x, y + 3.0, pos, h - 6.0], green);
            self.fill([x + pos, y, 6.0, h], blue);
            self.fill([x + pos + 1.0, y, 4.0, h], if editing { WHITE } else { green });
            if focused && self.state.keyboard { self.frame_rect(r, WHITE); }
            return *value != before;
        }
        let track = [r[0], r[1] + r[3] / 2.0 - 2.0, r[2], 4.0];
        let dim = |c: [u8; 4]| if enabled { c } else { [c[0], c[1], c[2], c[3] / 2] };
        self.fill(track, dim([0x2a, 0x32, 0x3a, 255]));
        let t = if max > min { ((*value - min) / (max - min)).clamp(0.0, 1.0) as f32 } else { 0.0 };
        self.fill([track[0], track[1], track[2] * t, track[3]], dim(GOLD));
        let knob = [r[0] + r[2] * t - 4.0, r[1] + r[3] / 2.0 - 7.0, 8.0, 14.0];
        self.fill(knob, dim(if editing { WHITE } else { GOLD }));
        self.frame_rect(knob, dim([0x1a, 0x12, 0x06, 255]));
        if focused {
            self.focus_ring(r);
        }
        *value != before
    }

    /// A check box with its label at the right. True when it was ticked or cleared.
    pub fn checkbox(&mut self, key: &str, r: Rect, label: &str, value: &mut bool, enabled: bool) -> bool {
        let id = Id::of(key);
        let focused = enabled && self.focusable(id, r);
        let hit = enabled && (self.button_pointer(id, r, "none").1 || self.accepted(id));
        if hit {
            *value = !*value;
            self.state.focus = Some(id);
        }
        let b = [r[0], r[1] + (r[3] - 12.0) / 2.0, 12.0, 12.0];
        self.fill(b, [0x0d, 0x10, 0x13, 230]);
        self.frame_rect(b, if enabled { MUTED } else { [0x60, 0x60, 0x60, 255] });
        if *value {
            self.fill([b[0] + 3.0, b[1] + 3.0, 6.0, 6.0], GOLD);
        }
        self.text_in(FontKind::Body, [r[0] + 16.0, r[1], r[2] - 16.0, r[3]], label, if enabled { TEXT } else { MUTED }, Align::Left);
        if focused {
            self.focus_ring(r);
        }
        hit
    }

    /// Scroll the list `key` so its row `row` is the top one (the list holds it to its range when drawn).
    pub fn scroll_list_to(&mut self, key: &str, row: usize) {
        self.state.scroll.insert(Id::of(key), row as f32);
    }

    /// The first row a scrolling list (`list_rows`) is currently showing.
    pub fn list_scroll_top(&self, key: &str) -> usize {
        self.state.scroll.get(&Id::of(key)).copied().unwrap_or(0.0).floor().max(0.0) as usize
    }

    /// A scrolling list of rows (`<table role=listbox>`): columns at `cols` (their widths, the last takes the rest),
    /// the selected row lit. A click picks a row, a double click (or A on the focused list) activates it; the D-pad
    /// moves the selection while the list has the focus; the wheel scrolls it.
    pub fn list(&mut self, key: &str, r: Rect, rows: &[Vec<String>], cols: &[f32], selected: Option<usize>, enabled: bool) -> ListEvent {
        self.list_in(FontKind::Body, key, r, rows, cols, selected, enabled)
    }

    /// `list` written in `font`.
    #[allow(clippy::too_many_arguments)]
    pub fn list_in(&mut self, font: FontKind, key: &str, r: Rect, rows: &[Vec<String>], cols: &[f32], selected: Option<usize>, enabled: bool) -> ListEvent {
        self.list_rows(font, key, r, rows, cols, selected, enabled, false, None, &[])
    }

    /// `list_in`, with a small gold trophy before each marked row's name (after its track icon) whose `marks` entry is
    /// true. Clicking a row's trophy reports `ListEvent::icon_clicked` instead of picking the row.
    #[allow(clippy::too_many_arguments)]
    pub fn list_in_marks(&mut self, font: FontKind, key: &str, r: Rect, rows: &[Vec<String>], cols: &[f32], selected: Option<usize>, enabled: bool, marks: &[bool]) -> ListEvent {
        self.list_rows(font, key, r, rows, cols, selected, enabled, false, None, marks)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn list_rows(&mut self, font: FontKind, key: &str, r: Rect, rows: &[Vec<String>], cols: &[f32], selected: Option<usize>,
        enabled: bool, reveal: bool, mut icon: Option<&mut dyn FnMut(usize) -> Option<Image>>, marks: &[bool]) -> ListEvent {
        let illustrated = icon.is_some();
        let standings = illustrated && matches!(key, "results.table" | "hall.table");
        let id = Id::of(key);
        let mut ev = ListEvent::default();
        let focused = enabled && self.focusable(id, r);
        let row_h = if illustrated { 25.0 } else { self.line_height(font) + 3.0 };
        let visible = ((r[3] / row_h).floor() as usize).max(1);
        let n = rows.len();
        let max_top = n.saturating_sub(visible) as f32;
        // A list keeps a scroll entry: `Ui::new` reads it to let the D-pad move the selection.
        let mut top = *self.state.scroll.entry(id).or_insert(0.0);
        // Not while a drop-down's list is open: the wheel is its own then.
        let select_open = self.state.edit_blocks_clicks();
        if enabled && !self.shut() && !select_open && self.pointer.is_some_and(|p| inside(r, p)) && self.input.wheel != 0.0 {
            top += if illustrated { self.input.wheel.signum() } else { self.input.wheel * 3.0 };
        }
        if focused && !self.shut() {
            if let Some(d) = self.moved {
                let cur = selected.unwrap_or(0);
                let next = match d {
                    Dir::Up if cur > 0 => Some(cur - 1),
                    Dir::Down if cur + 1 < n => Some(cur + 1),
                    _ => None,
                };
                match next {
                    Some(k) => ev.clicked = Some(k),
                    None => {
                        // At an end the focus leaves the list that way.
                        let others: Vec<(Id, Rect)> = self.state.prev_focusables.iter().filter(|(i, _)| *i != id).copied().collect();
                        let rects: Vec<Rect> = others.iter().map(|(_, r)| *r).collect();
                        if let Some(i) = pick_in_direction(r, &rects, d) {
                            self.state.want_focus = Some(others[i].0);
                        }
                    }
                }
            }
            if self.page != 0 && n > 0 {
                let cur = selected.unwrap_or(0) as i64 + self.page as i64 * visible as i64;
                ev.clicked = Some(cur.clamp(0, n as i64 - 1) as usize);
            }
            if self.accepted(id) {
                ev.activated = selected;
            }
        }
        if let Some(k) = ev.clicked.or(selected.filter(|_| reveal)) {
            if (k as f32) < top {
                top = k as f32;
            } else if k as f32 >= top + visible as f32 {
                top = k as f32 - visible as f32 + 1.0;
            }
        }
        let p = self.pointer;
        // The scroll bar, with more rows than are shown: pressed (a little wider than drawn), its thumb follows the
        // pointer while held, and a press on the bar off the thumb jumps it there (a browser's scroll bar).
        let gutter = 10.0;
        let bar_hit = [r[0] + r[2] - gutter, r[1], gutter, r[3]];
        let thumb_h = (r[3] * visible as f32 / n.max(1) as f32).max(8.0);
        if enabled && n > visible && self.click_in(bar_hit) {
            self.state.focus = Some(id);
            self.state.drag = Some(id);
        }
        let bar_held = self.state.drag == Some(id);
        if bar_held {
            match p.filter(|_| self.input.down && !self.shut() && n > visible) {
                Some(p) => {
                    let share = ((p[1] - r[1] - thumb_h / 2.0) / (r[3] - thumb_h).max(1.0)).clamp(0.0, 1.0);
                    top = (share * max_top).round();
                }
                None => self.state.drag = None,
            }
        }
        top = top.clamp(0.0, max_top);
        let body = [r[0], r[1], r[2] - if illustrated && n > visible { gutter } else { 0.0 }, r[3]];
        let first = top.floor() as usize;
        let drawn = if illustrated { (r[3] / row_h).ceil() as usize } else { visible };
        let mark_w = if marks.iter().any(|&m| m) && !standings { 19.0 } else { 0.0 };
        let mark_x = r[0] + if illustrated { 38.0 } else { 3.0 };
        if enabled && mark_w > 0.0 {
            for (vis, k) in (first..n).take(drawn).enumerate() {
                if !marks.get(k).copied().unwrap_or(false) { continue; }
                if self.click_in([mark_x, r[1] + vis as f32 * row_h, mark_w, row_h]) {
                    ev.icon_clicked = Some(k);
                    break;
                }
            }
        }
        if enabled && self.click_in(body) {
            self.state.focus = Some(id);
            if let Some(p) = p {
                let k = top.floor() as usize + ((p[1] - r[1]) / row_h).floor().max(0.0) as usize;
                if k < n {
                    ev.clicked = Some(k);
                    let now = self.input.now_ms;
                    if let Some((lid, at, lk)) = self.state.last_click {
                        if lid == id && lk == k && now - at < 450.0 {
                            ev.activated = Some(k);
                        }
                    }
                    self.state.last_click = Some((id, now, k));
                }
            }
        }
        self.state.scroll.insert(id, top);
        // Drawn.
        for (vis, k) in (first..n).take(drawn).enumerate() {
            let start = self.out.over.len();
            let rr = [r[0], r[1] + vis as f32 * row_h, body[2], row_h];
            if illustrated && Some(k) == selected {
                self.fill(rr, if standings { [0, 0, 255, 255] } else { [0, 0, 0, 255] });
            } else if Some(k) == selected {
                self.fill(rr, [0xf2, 0xc1, 0x4e, 70]);
                self.frame_rect(rr, [0xf2, 0xc1, 0x4e, 160]);
            } else if self.hovered(rr) {
                self.fill(rr, [255, 255, 255, 24]);
            }
            let mut x = rr[0] + 3.0;
            if let Some(load) = icon.as_mut() {
                let dst = [rr[0] + 1.0, rr[1], if standings { 40.0 } else { 32.0 }, 24.0];
                if let Some(img) = load(k) {
                    self.picture(&img, dst);
                } else {
                    self.fill(dst, [90, 90, 90, 255]);
                    let fallback = if standings { rows[k][0].as_str() } else { "?" };
                    self.text_in(font, dst, fallback, WHITE, Align::Centre);
                }
                x = rr[0] + if standings { cols[0] } else { 38.0 };
            }
            let marked = mark_w > 0.0 && marks.get(k).copied().unwrap_or(false);
            let slot_x = x;
            if marked { x += mark_w; }
            let last = rows[k].len().saturating_sub(1);
            for (c, cell) in rows[k].iter().enumerate().skip(usize::from(standings)) {
                let mut w = if c == last { rr[0] + rr[2] - x - if illustrated { 1.0 } else { 8.0 } } else { cols.get(c).copied().unwrap_or(80.0) };
                if marked && c == 0 && c != last { w = (w - mark_w).max(0.0); }
                let color = if Some(k) == selected { WHITE } else if illustrated { [0, 0, 0, 255] } else { TEXT };
                self.text_in(font, [x, rr[1], w, rr[3]], cell, color, Align::Left);
                x += w;
            }
            if marked {
                // A trophy in the row before the track name, after its icon (a track with a saved Hall of Fame
                // recording). Its 16 x 16 hover box sits in the 19 px slot before the name.
                let hover_h = rr[3].min(16.0);
                let hy = rr[1] + ((rr[3] - hover_h) / 2.0).round();
                let hover = enabled && self.hovered([slot_x, hy, 16.0, hover_h]);
                let ty = hy + ((hover_h - 12.0) / 2.0).round();
                self.trophy(slot_x + 2.0, ty, hover, illustrated, Some(k) == selected);
            }
            // Clip the partial last row, including the trophy and icon, to the bottom of the art.
            if vis >= visible {
                let clip = self.map.to_window([r[0], r[1], body[2], r[3]]);
                for quad in &mut self.out.over[start..] {
                    let c = quad.clip.get_or_insert(clip);
                    c[3] = c[3].min(clip[1] + clip[3] - c[1]).max(0.0);
                }
            }
        }
        // The scroll bar.
        if n > visible {
            let bar = [r[0] + r[2] - 5.0, r[1], 4.0, r[3]];
            self.fill(bar, [255, 255, 255, 30]);
            let lit = bar_held || self.hovered(bar_hit);
            if lit {
                self.fill(bar, [255, 255, 255, 30]);
            }
            let y = r[1] + (r[3] - thumb_h) * if max_top > 0.0 { top / max_top } else { 0.0 };
            self.fill([bar[0], y, bar[2], thumb_h], [0xf2, 0xc1, 0x4e, if lit { 240 } else { 170 }]);
        }
        if focused {
            self.focus_ring(r);
        }
        ev
    }

    /// An area the pointer drags across (OMC only: the Driver Check-in preview's camera): while the press that began in
    /// `r` is held, the pointer's move across since the last frame in stage pixels (right positive); `None` when not
    /// dragged.
    pub fn drag_area(&mut self, key: &str, r: Rect) -> Option<[f32; 2]> {
        let id = Id::of(key);
        if self.click_in(r) {
            self.state.drag = Some(id);
            self.state.drag_at = self.pointer;
        }
        if self.state.drag != Some(id) {
            return None;
        }
        if !self.input.down || self.shut() {
            self.state.drag = None;
            self.state.drag_at = None;
            return None;
        }
        let p = self.pointer?;
        let from = self.state.drag_at.unwrap_or(p);
        self.state.drag_at = Some(p);
        Some([p[0] - from[0], p[1] - from[1]])
    }

    /// The pointer is pressed on an empty part of the stage (nothing took the click).
    pub fn clicked_nothing(&self) -> bool {
        self.input.pressed && !self.consumed_click && !self.shut()
    }
}

impl UiState {
    /// While a drop-down is open its list takes the clicks.
    fn edit_blocks_clicks(&self) -> bool {
        matches!(self.edit, Some(Edit::Select { .. }) | Some(Edit::Combo { .. }))
    }

    /// The pointer `p` is over an open drop-down's list: its wheel is the list's.
    fn over_open_list(&self, p: [f32; 2]) -> bool {
        self.edit_blocks_clicks() && self.popup_list.is_some_and(|l| inside(l, p))
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_label_reads_upwards_in_a_letterboxed_window() {
        let glyph = crate::bitmap::font::Glyph { x: 0, y: 0, w: 5, h: 9 };
        let font = Font::new(1, 5, 9, 9, [('A' as u32, glyph)], &[255; 45]);
        let fonts = Fonts { body: Some(font), ..Default::default() };
        let (mut state, mut out, input) = (UiState::default(), DrawList::default(), Input::default());
        let map = StageMap::fit(1280.0, 720.0);
        let rect = [607.0, 127.0, 21.0, 200.0];
        let [x, y, w, h] = map.to_window(rect);
        let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, map, Skin::Classic);
        ui.vertical_label(FontKind::Bold, rect, "AA", WHITE);
        ui.finish();
        let letters: Vec<_> = out.over.iter().filter(|q| q.color == WHITE).collect();
        assert_eq!(letters.len(), 2);
        assert!(letters[0].dst[1] > letters[1].dst[1]);
        for q in letters {
            let [l, t, width, height] = q.dst;
            assert!(q.rotate_ccw && width > height);
            assert!(l >= x && t >= y && l + width <= x + w && t + height <= y + h);
        }
    }

    #[test]
    fn the_stage_fits_the_window() {
        let m = StageMap::fit(1280.0, 720.0);
        assert_eq!(m.scale, 1.5);
        assert_eq!(m.offset, [160.0, 0.0]);
        assert_eq!(m.to_window([0.0, 0.0, 640.0, 480.0]), [160.0, 0.0, 960.0, 720.0]);
        assert_eq!(m.to_stage([160.0, 0.0]), [0.0, 0.0]);
    }

    #[test]
    fn classic_buttons_draw_one_state_even_on_extended_sheets() {
        let fonts = Fonts::default();
        let rect = [10.0, 10.0, 115.0, 40.0];
        let map = StageMap::fit(640.0, 480.0);
        for height in [160, 480] {
            let img = Image::new(5, 115, height, vec![0; 115 * height as usize * 4]);
            for (hover, down, enabled, y) in [
                (false, false, true, 0.0), (true, true, true, 40.0),
                (true, false, true, 80.0), (true, true, false, 120.0),
            ] {
                let mut state = UiState::default();
                let mut out = DrawList::default();
                let input = Input { pointer: hover.then_some([20.0, 20.0]), pressed: down, down, ..Default::default() };
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, map, Skin::Classic);
                ui.button_art("go", rect, "Ready", ButtonStyle::Hotspot, enabled, PRESS_SOUND, Some(&img));
                ui.finish();
                assert_eq!(out.over.len(), 1);
                assert_eq!(out.over[0].src, [0.0, y, 115.0, 40.0]);
                assert_eq!(out.over[0].dst, rect);
            }
        }
    }

    #[test]
    fn dragging_off_and_back_between_frames_cancels_a_normal_button() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let here = Some([20., 20.]);
        let input = Input { pointer: here, pressed: true, drag_path: vec![here, Some([90., 20.]), here], ..Default::default() };
        let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640., 480.), Skin::Classic);
        assert!(!ui.button("test", [10., 10., 40., 20.], "Test", ButtonStyle::Normal, true));
        ui.finish();
        assert_eq!(state.sounds, vec![(PRESS_SOUND, 0.6), ("SILVRON", 0.6)]);
    }

    #[test]
    fn corner_buttons_hover_blue_and_activate_only_on_release_inside() {
        let mut state = UiState::default();
        let fonts = Fonts::default();
        let img = Image::new(8, 20, 80, vec![0; 20 * 80 * 4]);
        for (x, pressed, down, row, activate) in [
            (576.0, false, false, 2, false),
            (576.0, true, true, 1, false),
            (576.0, false, true, 1, false),
            (598.0, false, true, 0, false),
            (576.0, false, false, 2, false),
            (576.0, true, true, 1, false),
            (576.0, false, false, 2, true),
            (576.0, false, false, 2, false),
        ] {
            let input = Input { pointer: Some([x, 20.0]), pressed, down, ..Default::default() };
            let mut out = DrawList::default();
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Classic);
            let hit = ui.button_art("frame.window", ui.window_rect(), "", ButtonStyle::Hotspot, true, PRESS_SOUND, Some(&img));
            assert_eq!(hit, activate);
            ui.finish();
            assert_eq!(out.over[0].src[1], row as f32 * 20.0);
            let expected = if x == 598.0 { vec![(CANCEL_SOUND, 0.6)] }
                else if pressed { vec![(PRESS_SOUND, 0.6)] } else { vec![] };
            assert_eq!(std::mem::take(&mut state.sounds), expected);
        }
    }

    #[test]
    fn ignition_turns_on_press_and_activates_on_release_inside() {
        let mut state = UiState::default();
        let fonts = Fonts::default();
        let img = Image::new(8, 50, 200, vec![0; 50 * 200 * 4]);
        for (x, pressed, down, row, activate) in [
            (80.0, false, false, 2, false),
            (80.0, true, true, 1, false),
            (80.0, false, true, 1, false),
            (150.0, false, true, 0, false),
            (160.0, false, true, 0, false),
            (150.0, false, false, 0, false),
            (80.0, true, true, 1, false),
            (80.0, false, false, 2, true),
        ] {
            let input = Input { pointer: Some([x, 430.0]), pressed, down, ..Default::default() };
            let mut out = DrawList::default();
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Classic);
            assert_eq!(ui.button_art("key", [62.0, 405.0, 50.0, 50.0], "", ButtonStyle::Hotspot, true, IGNITION_SOUND, Some(&img)), activate);
            ui.finish();
            let expected = if pressed { vec![("ROUNDON", 0.6)] }
                else if down && x == 150.0 { vec![(CANCEL_SOUND, 0.6)] }
                else { vec![] };
            assert_eq!(std::mem::take(&mut state.sounds), expected);
            assert_eq!(out.over[0].src[1], row as f32 * 50.0);
        }
    }

    #[test]
    fn go_keeps_the_sweep_phase_when_hovered() {
        let fonts = Fonts::default();
        let map = StageMap::fit(640.0, 480.0);
        let img = Image::new(5, 115, 480, vec![0; 115 * 480 * 4]);
        for step in 0..8 {
            for hover in [false, true] {
                let mut state = UiState::default();
                let mut out = DrawList::default();
                let input = Input { now_ms: step as f64 * 240.0, pointer: hover.then_some([20.0, 20.0]), ..Default::default() };
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, map, Skin::Classic);
                ui.button_art("go", [10.0, 10.0, 115.0, 40.0], "GO", ButtonStyle::AnimatedGo, true, PRESS_SOUND, Some(&img));
                ui.finish();
                let first = if hover { 8 } else { 4 };
                assert_eq!(out.over[0].src[1], ((first + step % 4) * 40) as f32);
            }
        }
    }

    #[test]
    fn the_track_list_reveals_a_late_selection_and_loads_only_visible_icons() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let input = Input::default();
        let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Classic);
        let rows = vec![vec!["Track".to_string()]; 30];
        let mut seen = Vec::new();
        ui.list_rows(FontKind::Px(12), "tracks", [42.0, 141.0, 274.0, 189.0], &rows, &[], Some(22), true, true,
            Some(&mut |k| { seen.push(k); None }), &[]);
        ui.finish();
        assert_eq!(seen, [16, 17, 18, 19, 20, 21, 22, 23]);
        let last = out.over.iter().find(|q| q.dst == [43.0, 316.0, 32.0, 24.0]).unwrap();
        assert_eq!(last.clip, Some([42.0, 141.0, 264.0, 189.0]));
        assert!(out.over.iter().any(|q| q.dst == [311.0, 141.0, 4.0, 189.0]));
    }

    #[test]
    fn menu_hover_and_focus_are_silent_but_press_plays_once() {
        let fonts = Fonts::default();
        for skin in [Skin::Classic, Skin::Modern] {
            let mut state = UiState::default();
            for (keyboard, pressed) in [(false, false), (true, false), (false, true)] {
                state.keyboard = keyboard;
                state.focus = Some(Id::of("test"));
                let input = Input { pointer: (!keyboard).then_some([15.0, 15.0]), pressed, ..Default::default() };
                let mut out = DrawList::default();
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), skin);
                ui.button("test", [10.0, 10.0, 40.0, 20.0], "Test", ButtonStyle::Normal, true);
                ui.finish();
                assert_eq!(state.sounds, if pressed { vec![(PRESS_SOUND, 0.6)] } else { vec![] });
            }
        }
    }

    #[test]
    fn opening_the_filter_keeps_focus_for_immediate_typing() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let map = StageMap::fit(640.0, 480.0);
        let rect = [42.0, 98.0, 152.0, 22.0];
        let click = Input { pointer: Some([180.0, 130.0]), pressed: true, ..Default::default() };
        let mut ui = Ui::new(&click, &mut state, &mut out, &fonts, map, Skin::Classic);
        assert!(ui.button("search", [171.0, 124.0, 22.0, 17.0], "", ButtonStyle::Hotspot, true));
        ui.begin_text("filter", rect, "");
        ui.finish();
        let mut value = String::new();
        for (letter, expected) in [("M", "M"), ("u", "Mu")] {
            let input = Input { text: letter.into(), ..Default::default() };
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, map, Skin::Classic);
            ui.text_field("filter", rect, &mut value, 40);
            assert_eq!(ui.editing_text("filter"), Some(expected));
            ui.finish();
        }
    }

    #[test]
    fn classic_hover_accepts_the_first_key_and_a_parked_mouse_respects_tab() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let map = StageMap::fit(640.0, 480.0);
        let mut value = String::new();
        let mut index = 0;
        let options = ["A".to_owned(), "B".to_owned()];
        let mut draw = |input: Input| {
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, map, Skin::Classic);
            ui.text_field("name", [0., 0., 80., 20.], &mut value, 10);
            ui.select("weather", [0., 40., 80., 20.], &options, &mut index, true);
            ui.finish();
            state.focus
        };
        draw(Input::default());
        let pointer = Some([5., 10.]);
        assert_eq!(draw(Input { pointer, text: "X".into(), ..Default::default() }), Some(Id::of("name")));
        let pointer = Some([5., 50.]);
        assert_eq!(draw(Input { pointer, keys: vec![Key::Arrow(Dir::Down)], ..Default::default() }), Some(Id::of("weather")));
        draw(Input { pointer, keys: vec![Key::Tab], ..Default::default() });
        assert_eq!(draw(Input { pointer, ..Default::default() }), Some(Id::of("name")));
        assert_eq!(value, "X");
        assert_eq!(index, 1);
    }

    #[test]
    fn dropdown_arrows_step_and_tab_leaves() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let map = StageMap::fit(640.0, 480.0);
        let options = ["A".to_owned(), "B".to_owned()];
        let mut index = 0;
        let mut text = options[0].clone();
        let initial = Input::default();
        let mut ui = Ui::new(&initial, &mut state, &mut out, &fonts, map, Skin::Modern);
        ui.select("select", [0., 0., 80., 20.], &options, &mut index, true);
        ui.finish();
        for (key, focus, expected, name) in [
            (Key::Tab, "select", 0, "A"),
            (Key::Arrow(Dir::Down), "select", 1, "A"),
            (Key::Arrow(Dir::Down), "select", 1, "A"),
            (Key::Arrow(Dir::Up), "select", 0, "A"),
            (Key::Tab, "combo", 0, "A"),
            (Key::Arrow(Dir::Down), "combo", 0, "B"),
            (Key::Arrow(Dir::Up), "combo", 0, "A"),
            (Key::Nav(NavPress::Move(Dir::Up)), "select", 0, "A"),
        ] {
            let input = Input { keys: vec![key], ..Default::default() };
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, map, Skin::Modern);
            ui.select("select", [0., 0., 80., 20.], &options, &mut index, true);
            ui.combo("combo", [0., 40., 80., 20.], &mut text, 20, &options, true, true);
            ui.finish();
            assert_eq!(state.focus, Some(Id::of(focus)));
            assert_eq!(index, expected);
            assert_eq!(text, name);
        }
    }

    #[test]
    fn a_click_presses_a_button_and_the_keys_move_the_focus() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let map = StageMap::fit(640.0, 480.0);
        let click = Input { pointer: Some([20.0, 20.0]), pressed: true, ..Default::default() };
        {
            let mut ui = Ui::new(&click, &mut state, &mut out, &fonts, map, Skin::Modern);
            assert!(ui.button("a", [10.0, 10.0, 50.0, 20.0], "A", ButtonStyle::Normal, true));
            assert!(!ui.button("b", [10.0, 50.0, 50.0, 20.0], "B", ButtonStyle::Normal, true));
            ui.finish();
        }
        assert_eq!(state.focus, Some(Id::of("a")));
        let down = Input { keys: vec![Key::Nav(NavPress::Move(Dir::Down))], ..Default::default() };
        {
            let mut ui = Ui::new(&down, &mut state, &mut out, &fonts, map, Skin::Modern);
            ui.button("a", [10.0, 10.0, 50.0, 20.0], "A", ButtonStyle::Normal, true);
            ui.button("b", [10.0, 50.0, 50.0, 20.0], "B", ButtonStyle::Normal, true);
            ui.finish();
        }
        assert_eq!(state.focus, Some(Id::of("b")));
        let enter = Input { keys: vec![Key::Nav(NavPress::Accept)], ..Default::default() };
        let mut ui = Ui::new(&enter, &mut state, &mut out, &fonts, map, Skin::Modern);
        assert!(!ui.button("a", [10.0, 10.0, 50.0, 20.0], "A", ButtonStyle::Normal, true));
        assert!(ui.button("b", [10.0, 50.0, 50.0, 20.0], "B", ButtonStyle::Normal, true));
    }

    #[test]
    fn a_select_opens_steps_and_keeps() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let map = StageMap::fit(640.0, 480.0);
        let opts: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let mut i = 0;
        state.focus = Some(Id::of("s"));
        for keys in [vec![Key::Nav(NavPress::Accept)], vec![Key::Nav(NavPress::Move(Dir::Down))], vec![Key::Nav(NavPress::Move(Dir::Down))], vec![Key::Nav(NavPress::Accept)]] {
            let input = Input { keys, ..Default::default() };
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, map, Skin::Modern);
            ui.select("s", [10.0, 10.0, 100.0, 20.0], &opts, &mut i, true);
            ui.finish();
        }
        assert_eq!(i, 2);
    }

    #[test]
    fn a_long_select_scrolls_by_the_wheel_and_its_bar() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let map = StageMap::fit(640.0, 480.0);
        let opts: Vec<String> = (0..60).map(|k| format!("truck {k}")).collect();
        let mut i = 0;
        let top = |state: &UiState| match state.edit {
            Some(Edit::Select { top, .. }) => top,
            _ => usize::MAX,
        };
        let frame = |state: &mut UiState, out: &mut DrawList, input: Input, i: &mut usize| {
            let mut ui = Ui::new(&input, state, out, &fonts, map, Skin::Modern);
            ui.select("s", [10.0, 10.0, 200.0, 20.0], &opts, i, true);
            ui.finish();
        };
        frame(&mut state, &mut out, Input { pointer: Some([20.0, 20.0]), pressed: true, down: true, ..Default::default() }, &mut i);
        assert_eq!(top(&state), 0);
        // The wheel over the open list: three rows a line.
        frame(&mut state, &mut out, Input { pointer: Some([50.0, 60.0]), wheel: 2.0, ..Default::default() }, &mut i);
        assert_eq!(top(&state), 6);
        // The bar's foot, held: the last rows.
        let foot = [10.0 + 200.0 - 5.0, 30.0 + 14.0 * (fonts_row(&fonts)) - 2.0];
        frame(&mut state, &mut out, Input { pointer: Some(foot), pressed: true, down: true, ..Default::default() }, &mut i);
        assert_eq!(top(&state), 60 - 14);
        // Let go, then a click on a row picks it.
        frame(&mut state, &mut out, Input { pointer: Some(foot), ..Default::default() }, &mut i);
        frame(&mut state, &mut out, Input { pointer: Some([50.0, 32.0]), pressed: true, down: true, ..Default::default() }, &mut i);
        assert_eq!(i, 46);
        assert!(state.edit.is_none());
    }

    #[test]
    fn a_long_combo_scrolls_by_its_bar_and_keeps_the_wheel_from_what_lies_under_it() {
        // The Driver Check-in's truck list (user 2026-12-15): its bar was drawn only, and the wheel over the open list
        // also zoomed the garage under it.
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let map = StageMap::fit(640.0, 480.0);
        let opts: Vec<String> = (0..60).map(|k| format!("truck {k}")).collect();
        let top = |state: &UiState| match state.edit {
            Some(Edit::Combo { top, .. }) => top,
            _ => usize::MAX,
        };
        let under = [0.0, 0.0, 640.0, 480.0];
        let frame = |state: &mut UiState, out: &mut DrawList, input: Input, text: &mut String| -> (ComboEvent, f32) {
            let mut ui = Ui::new(&input, state, out, &fonts, map, Skin::Modern);
            let ev = ui.combo("c", [10.0, 10.0, 200.0, 20.0], text, 40, &opts, true, true);
            // A garage drawn after the list, over the whole screen, as the Driver Check-in's preview is.
            let zoom = ui.wheel_over(under);
            ui.finish();
            (ev, zoom)
        };
        let mut text = String::new();
        frame(&mut state, &mut out, Input { pointer: Some([20.0, 20.0]), pressed: true, down: true, ..Default::default() }, &mut text);
        assert_eq!(top(&state), 0);
        // The wheel over the open list scrolls it and is not the garage's; elsewhere it is.
        let (_, zoom) = frame(&mut state, &mut out, Input { pointer: Some([50.0, 60.0]), wheel: 2.0, ..Default::default() }, &mut text);
        assert_eq!((top(&state), zoom), (6, 0.0));
        let (_, zoom) = frame(&mut state, &mut out, Input { pointer: Some([400.0, 400.0]), wheel: 2.0, ..Default::default() }, &mut text);
        assert_eq!(zoom, 2.0);
        // The bar's foot, pressed and held: the last rows, the list still open.
        let row_h = fonts_row(&fonts);
        let foot = [10.0 + 200.0 - 5.0, 30.0 + 12.0 * row_h - 2.0];
        let (ev, _) = frame(&mut state, &mut out, Input { pointer: Some(foot), pressed: true, down: true, ..Default::default() }, &mut text);
        assert_eq!((top(&state), ev.picked), (60 - 12, None));
        // Release over the bar with a row highlighted above the visible range.
        // The list must stay where we left it, including on the next idle frame.
        for _ in 0..2 {
            let (ev, _) = frame(&mut state, &mut out, Input { pointer: Some(foot), ..Default::default() }, &mut text);
            assert_eq!((top(&state), ev.picked), (48, None));
        }
        frame(&mut state, &mut out, Input { pointer: Some(foot), pressed: true, down: true, ..Default::default() }, &mut text);
        // Dragged up to the bar's head, still held: the first rows.
        frame(&mut state, &mut out, Input { pointer: Some([foot[0], 31.0]), down: true, ..Default::default() }, &mut text);
        assert_eq!(top(&state), 0);
        // Let go, then a click on a row picks it.
        frame(&mut state, &mut out, Input { pointer: Some([foot[0], 31.0]), ..Default::default() }, &mut text);
        let (ev, _) = frame(&mut state, &mut out, Input { pointer: Some([50.0, 32.0]), pressed: true, down: true, ..Default::default() }, &mut text);
        assert_eq!(ev.picked, Some(0));
        assert!(state.edit.is_none());
    }

    fn fonts_row(fonts: &Fonts) -> f32 {
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let input = Input::default();
        let ui = Ui::new(&input, &mut state, &mut out, fonts, StageMap::fit(640.0, 480.0), Skin::Modern);
        ui.line_height(FontKind::Body) + 4.0
    }

    #[test]
    fn a_text_box_keeps_what_is_typed() {
        let fonts = Fonts::default();
        let mut state = UiState::default();
        let mut out = DrawList::default();
        let map = StageMap::fit(640.0, 480.0);
        let mut v = String::from("Driver");
        let frames = [
            Input { pointer: Some([20.0, 20.0]), pressed: true, ..Default::default() },
            Input { text: "XY".into(), keys: vec![Key::Backspace], ..Default::default() },
            Input { keys: vec![Key::Nav(NavPress::Accept)], ..Default::default() },
        ];
        let mut kept = false;
        for f in &frames {
            let mut ui = Ui::new(f, &mut state, &mut out, &fonts, map, Skin::Modern);
            kept |= ui.text_field("t", [10.0, 10.0, 100.0, 20.0], &mut v, 16);
            ui.finish();
        }
        assert!(kept);
        assert_eq!(v, "DriverX");
    }
}
