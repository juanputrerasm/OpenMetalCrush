//! The race HUD in the game's look, as OpenMTM2's race view draws it over the 3D picture (`src/ui/screens/race.js`
//! `layoutHud`, `showRace`, the frame's gauges, cockpit, finder, map and name tags):
//! - the timing board in the Small LCD font (`createTextPanel`, `src/render/bitmap-text.js`), placed as Community
//!   Patch 3 places it;
//! - the speedometer, tachometer and gear strip (`src/render/race-gauges.js`);
//! - the cockpit view's dashboard and the finder (`src/render/cockpit.js`);
//! - the caption bar (`src/render/caption.js`);
//! - the course map, MTM2's (`src/render/minimap.js`) or OpenMTM2's strip (`src/render/open-map.js`);
//! - the names over the trucks (`src/render/name-tags.js`).
//!
//! The rear-view mirror's live picture (race.js `renderMirror`, render/cockpit3d.js `drawMirror`) is the renderer's;
//! the HUD puts it over the dashboard where it goes, mirrored left to right. Where the 3D cockpit
//! (`src/render/cockpit3d.js`) is shown, the 2D dashboard is not drawn.

use crate::hud_art::{CockpitArt, HudArt};
use crate::hud_draw::{Canvas, Panel, Rgb, Row, BLACK, HUD_GREY};
use omc_render::{Anchor, CameraInput, Hud, HudPanel, HudText};
use omc_rules::hud::caption::{self, Caption};
use omc_rules::hud::cockpit::{finder_angle, finder_lined_up, panel_for_look, wheel_frame};
use omc_rules::hud::course_map::{self as cm, CourseEntry, MapTruck};
use omc_rules::hud::gauges::{self, gauge_layout, hud_font_scale, name_tag_scale};
use omc_rules::options_lists::hud_text_scale;
use omc_rules::race_setup::format_race_time as game_time;
use omc_rules::settings::{MapStyle, Settings, Units};
use omc_sim::session::RaceView;
use omc_ui::bitmap::font::Font;
use std::time::Instant;

const WHITE: [u8; 4] = [255, 255, 255, 255];
const YELLOW: [u8; 4] = [255, 220, 60, 255];
/// The rpm at which the cockpit's shift light comes on (game/vr/cab.js `SHIFT_LIGHT_RPM`).
const SHIFT_LIGHT_RPM: f64 = 7500.0;
/// Feet above a truck's origin where its name hangs (name-tags.js `ABOVE_FT`).
pub(crate) const TAG_ABOVE_FT: f64 = 9.0;
/// Over a truck's place, ft: its body, which hides the tag only when it is out of sight too (`name_sight`).
pub(crate) const BODY_UP_FT: f64 = 3.0;

/// m:ss.cc, the results list's time (the app's own results panel).
pub fn format_race_time(s: f64) -> String {
    let cs = (s.max(0.0) * 100.0).floor() as u64;
    format!("{}:{:02}.{:02}", cs / 6000, (cs / 100) % 60, cs % 100)
}

fn text(s: impl Into<String>, at: [f32; 2], size: f32, color: [u8; 4], anchor: Anchor) -> HudText {
    HudText { text: s.into(), at, size, color, anchor }
}

/// A checkpoint gate as the map and the finder use it (race.js `mapGates`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapGate {
    pub pos: [f64; 3],
    pub psi: f64,
    pub half: f64,
    /// Where the drawn course crosses it, feet from `pos` along its width (`course_map::gate_crossing`).
    pub crossing: f64,
}

/// What a race gives the HUD once: the art, the course, the gates.
#[derive(Clone, Default)]
pub struct HudRace {
    pub art: HudArt,
    pub course: Vec<CourseEntry>,
    pub gates: Vec<Option<MapGate>>,
    /// A one-way course (a rally from A to B).
    pub open: bool,
    /// Each grid slot's truck name (the catalogue's).
    pub truck_names: Vec<String>,
    /// The world the map folds at (race.js `worldFtOf(build)`: 8192 ft, or a version 6 track's own).
    pub world_ft: f64,
}

impl HudRace {
    pub fn new(art: HudArt, course: &[openphotex_sim::mtm2::SitStraightInput], checkpoints: &[openphotex_sim::mtm2::Mtm2Checkpoint], open: bool, truck_names: Vec<String>, world_ft: f64) -> HudRace {
        let course: Vec<CourseEntry> = course.iter().map(|s| CourseEntry { ctype: (s.ctype != 0).then_some(s.ctype), start: s.start_ft, end: s.end_ft }).collect();
        let line = cm::course_loop(&course, world_ft);
        let gates = checkpoints
            .iter()
            .map(|c| {
                let (pos, psi, half) = (c.gate.position, c.gate.angles[2], c.gate.size[0] / 2.0);
                Some(MapGate { pos, psi, half, crossing: cm::gate_crossing(pos, psi, half, &line, open, world_ft) })
            })
            .collect();
        HudRace {
            art,
            course,
            gates,
            open,
            truck_names,
            world_ft,
        }
    }
}

/// The course the maps draw: the SIT's course 0 (`build.sim.course`), whichever course the trucks race (the
/// Professional one on a track that has it; user 2026-12-06). A race with no course to show (`raced` empty, as a mode
/// that clears it) keeps none, and a track without a course 0 shows the raced one.
pub fn map_course(course0: &[omc_assets::sim_data::Straight], raced: Option<&[openphotex_sim::mtm2::SitStraightInput]>) -> Vec<openphotex_sim::mtm2::SitStraightInput> {
    let raced = raced.unwrap_or_default();
    if raced.is_empty() || course0.is_empty() {
        return raced.to_vec();
    }
    course0
        .iter()
        .map(|s| openphotex_sim::mtm2::SitStraightInput {
            start_ft: s.start_ft,
            end_ft: s.end_ft,
            ctype: s.ctype as i32,
            cspeed_type: s.cspeed_type as i32,
            cdec_point: s.cdec_point,
            cspeed: s.cspeed,
            speed_limit: 0.0,
            track_width_ft: 0.0,
        })
        .collect()
}

/// A truck as the HUD sees it this frame.
#[derive(Debug, Clone, Default)]
pub struct HudTruck {
    /// Where it is drawn, game feet (the copy nearest the camera).
    pub pos: [f64; 3],
    pub heading: f64,
    pub truck_name: String,
    pub driver: String,
    /// The ground or a fixed object stands between the camera and the truck: no name tag (`name_sight`).
    pub hidden: bool,
}

/// A recorded Hall of Fame ghost car as the course map shows it, drawn like another competitor (no place, no
/// extension mark); its `driver` is already renamed `Ghost <name>` when it matches the human driver.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapGhost {
    pub pos: [f64; 3],
    pub heading: f64,
    pub truck_name: String,
    pub driver: String,
}

/// What the replay screen's own layer draws (`RaceHud::replay_layer`).
pub struct ReplayLayer<'a> {
    pub settings: &'a Settings,
    /// The window in device pixels, and device pixels a point.
    pub size: [f64; 2],
    pub ppp: f64,
    pub dt: f64,
    pub camera: CameraInput,
    pub trucks: &'a [HudTruck],
    /// The truck the camera is on, the view, and whether the camera flies free.
    pub watched: usize,
    pub view: u32,
    pub flying: bool,
    /// The Names key's mode (`namesMode`).
    pub names_mode: u32,
    /// The replay's caption, and a message for it said since the last frame (text, seconds).
    pub caption: &'a mut Caption,
    pub said: Option<(String, f64)>,
    /// The free camera's list of keys, when shown.
    pub keys: &'a [String],
    /// The controls' bar's height, points.
    pub bar_height: f64,
}

pub struct HudState<'a> {
    pub race: Option<&'a RaceView>,
    pub results: Option<&'a RaceView>,
    pub settings: &'a Settings,
    /// The window in device pixels, and device pixels a point.
    pub size: [f64; 2],
    pub ppp: f64,
    pub dt: f64,
    pub camera: CameraInput,
    pub trucks: &'a [HudTruck],
    /// Ghost trucks' name tags, laid over their drawn poses like another competitor.
    pub ghosts: &'a [HudTruck],
    /// The truck the camera is on (the gauges' and the map's) and the player's (-1: a spectator).
    pub watched: usize,
    pub player: Option<usize>,
    pub speed_ft: f64,
    pub rpm: f64,
    pub gear: i32,
    /// The watched truck's lamp switch, also driving the 2D shifter backlight.
    pub instruments_on: bool,
    /// The watched truck's forward gears (`gears`: an Evo vehicle's own), for the gear strip.
    pub gears: i32,
    /// The player's transfer case for the indicator over the gear strip (race.js `driveHud`): Some only for a 4x4
    /// Evolution vehicle under Evo physics, out of the free camera.
    pub drive: Option<i32>,
    /// The player's Evolution vehicle's engine counters over that, with the gauges (race.js `engineHuds`).
    pub engine: Option<&'a omc_rules::evo_engine::Figures>,
    pub steer: f64,
    /// The view: 0 is the cockpit.
    pub view: u32,
    /// The cockpit's G state (0 the cockpit, 1 the gauges, 2 neither).
    pub cockpit_mode: u32,
    /// The head's turn in the cockpit (game angle units).
    pub look: u32,
    /// The camera flies free (a watched race): the timing board gives way, the names stay.
    pub flying: bool,
    /// The free camera's lap and clock are shown (the O key's cycle, race.js `flyShows`).
    pub fly_board: bool,
    pub fps: Option<f64>,
    pub paused: bool,
    pub names: &'a [String],
    /// The Names key's mode this race (`namesMode`: an extension's race starts with the drivers').
    pub names_mode: u32,
    /// The extension mode's part (`race_mode`): its board, its labels' lines and colours.
    pub mode: Option<&'a crate::race_mode::ModeHud>,
    /// Wheels damage's view (`wheelsNow`): the board's damage line and the names' percent.
    pub wheels: Option<&'a serde_json::Value>,
    pub tr: &'a dyn Fn(&str) -> String,
    /// The race is over and the trucks still racing are timed: the board's steps so far (race.js `finish`).
    pub finishing: Option<u32>,
    /// "Race : <name>" and "Skill : <level>" over the board's bar.
    pub race_skill: (&'a str, &'a str),
    /// Extra lines in the top left (GOLD's FRAME and Z mode panels), and the fly camera's list of keys.
    pub overlay: &'a [String],
    /// The latest distance or FOV zoom, immediately visible below the chat feed.
    pub zoom_readout: Option<&'a str>,
    /// The 3D cockpit is shown in place of the 2D one.
    pub cockpit3d: bool,
    /// What the imported mutators draw (`imported_mutators::HudMark`).
    pub extensions: &'a [omc_sim::imported_mutators::HudMark],
    /// Where the mirror's picture goes, `[x, y, w, h]` window pixels, and its size in texels.
    pub mirror: Option<([f32; 4], [u32; 2])>,
    /// Ghost cars, shown on the course map like another competitor.
    pub map_ghosts: Vec<MapGhost>,
}

/// What imported mutators draw on the screen (OpenMTM2 `src/render/extension-hud.js`), which is 480 high for them.
fn extension_marks(c: &mut Canvas, s: &HudState) {
    use omc_sim::imported_mutators::HudShape as Shape;
    let k = s.size[1] / 480.0;
    for m in s.extensions {
        let color = m.color.map(|v| (v * 255.0).round() as u8);
        let at = |p: [f64; 2]| [s.size[0] * f64::from(m.from[0]) / 2.0 + p[0] * k, s.size[1] * f64::from(m.from[1]) / 2.0 + p[1] * k];
        match &m.shape {
            Shape::Rect { at: p, size } => {
                let [x, y] = at(*p);
                c.rect([x, y, size[0] * k, size[1] * k], color, m.opacity);
            }
            Shape::Line { from, to, width } => c.line(at(*from), at(*to), width * k, color, m.opacity, false),
            Shape::Circle { at: p, radius, width } if *width > 0.0 => c.ring(at(*p), radius * k, width * k, color, m.opacity),
            Shape::Circle { at: p, radius, .. } => c.disc(at(*p), radius * k, color, m.opacity),
            Shape::Text { at: p, size, align, text: words } => {
                let [x, y] = at(*p).map(|v| (v / s.ppp) as f32);
                let anchor = [Anchor::LeftAt, Anchor::CentredAt, Anchor::RightAt][usize::from(*align).min(2)];
                let [r, g, b] = color;
                c.hud.texts.push(text(words.clone(), [x, y], (size * k / s.ppp) as f32, [r, g, b, (m.opacity * 255.0).round() as u8], anchor));
            }
        }
    }
}

/// Chase-style instruments replace a missing dashboard, not a rendered 3D cab.
/// The G cycle remains full cockpit (0), overlay gauges (1), and neither (2).
fn overlay_gauges_visible(flying: bool, cockpit3d: bool, cockpit_view: bool, mode: u32, has_2d: bool, dashboard: bool) -> bool {
    if flying || cockpit3d {
        false
    } else if cockpit_view {
        mode == 1 || mode == 0 && !has_2d
    } else {
        dashboard
    }
}

/// The HUD's state between frames: the caption's message, the OpenMTM2 map's eased turn and zoom, the classic
/// map's pulse.
pub struct RaceHud {
    pub race: HudRace,
    caption: Caption,
    caption_from: Option<Instant>,
    eased: Option<f64>,
    last_focus: usize,
    last_pos: Option<[f64; 2]>,
    zoom_now: Option<f64>,
    blink: f64,
}

impl RaceHud {
    pub fn new(race: HudRace) -> RaceHud {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        RaceHud { race, caption: Caption::new(seed), caption_from: None, eased: None, last_focus: usize::MAX, last_pos: None, zoom_now: None, blink: 0.0 }
    }

    /// A race message for the caption bar (`caption.show`); the same message again renews its time.
    pub fn say(&mut self, msg: &str, seconds: f64, at: Instant) {
        if self.caption_from == Some(at) {
            return;
        }
        self.caption_from = Some(at);
        let Some(font) = self.race.art.message.clone() else { return };
        let advance = |ch: char, last: bool| advance_of(&font, ch, last);
        self.caption.show(msg, seconds, &advance);
    }

    /// The caption bar shows a message now (caption.js `active`).
    pub fn caption_active(&self) -> bool {
        self.caption.active()
    }

    pub fn build(&mut self, s: &HudState) -> Hud {
        let mut hud = Hud::default();
        let [w, h] = s.size;
        if w < 1.0 || h < 1.0 {
            return hud;
        }
        let scale = hud_font_scale(h);
        // Options' HUD text size (OMC only): the board's, the drive mode's and the loading board's text; the version
        // mark below keeps its own size.
        let text_scale = scale * hud_text_scale(s.settings.hud_text_size);
        let cockpit_view = s.view == 0 && !s.flying;
        let art = self.race.art.clone();
        if let (Some(count), None) = (s.finishing, s.results) {
            let mut c = Canvas::new(&mut hud, s.size);
            loading_board(&mut c, &art, count, &(s.tr)("Determining times for remaining trucks..."), s.race_skill, text_scale);
            drop(c);
            return hud;
        }
        {
            let mut c = Canvas::new(&mut hud, s.size);
            // Stacked as race.js stacks its canvases: the cockpit and the map under the board, the gauges and the
            // caption over them.
            if cockpit_view {
                if let Some(cp) = art.cockpit.as_deref().filter(|c| c.layout.is_some() && s.cockpit_mode == 0 && !s.cockpit3d) {
                    dashboard(&mut c, cp, &art, s);
                }
                // The mirror's picture over the dashboard (its own layer in race.js), turned half a circle: the
                // picture of the view back, mirrored left to right. Over black: a cut-out's edges leave less than a whole
                // alpha in that picture, and what is behind the mirror would show through every leaf.
                if let Some((dst, [tw, th])) = s.mirror {
                    c.hud.shapes.push(omc_render::HudShape::Rect { rect: dst, color: [0, 0, 0, 255] });
                    c.hud.shapes.push(omc_render::HudShape::Image { image: omc_render::MIRROR_IMAGE, src: [tw as f32, 0.0, -(tw as f32), th as f32], dst, color: [255; 4] });
                }
            }
            self.map(&mut c, &art, s);
            name_tags(&mut c, &art, s);
            // Use the actual rendered cockpit, even for a FreePack truck without any 2D dashboard art.
            let has_2d = art.cockpit.as_ref().is_some_and(|c| c.layout.is_some());
            let gauges_on = overlay_gauges_visible(s.flying, s.cockpit3d, cockpit_view, s.cockpit_mode, has_2d, s.settings.dashboard);
            if gauges_on {
                gauges_draw(&mut c, &art, s, scale);
                engine_hud(&mut c, &art, s, text_scale);
            }
            drive_hud(&mut c, &art, s, text_scale);
            // The finder in every view while the cockpit art is loaded (race.js `cockpit.setFinder`, the `.race-finder`
            // canvas over the race view whatever the camera), hidden by Options, a Summit Rumble, free roam or the mode.
            if let Some(cp) = art.cockpit.as_deref() {
                let from = c.hud.shapes.len();
                finder(&mut c, cp, &art, s, &self.race.gates, scale);
                // Over the FPS counter, as OpenMTM2's ring shows over it.
                let ring = c.hud.shapes.split_off(from);
                c.hud.over.extend(ring);
            }
            timing_board(&mut c, &art, s, text_scale);
            // Put away with the times, and where the camera flies free.
            if s.settings.timing_hud && !s.flying && s.results.is_none() {
                extension_marks(&mut c, s);
            }
            if let Some(d) = s.race.and_then(|r| r.drag.as_ref()) {
                drag_tree(&mut c, d, s);
            }
            if !s.paused {
                self.caption.update(s.dt);
            }
            self.caption_draw(&mut c, &art);
        }
        for (i, line) in s.overlay.iter().enumerate() {
            hud.texts.push(text(line.clone(), [16.0, 160.0 + i as f32 * 18.0], 15.0, WHITE, Anchor::TopLeft));
        }
        if let Some(zoom) = s.zoom_readout {
            hud.texts.push(text(zoom, [12.0, 10.0], 15.0, WHITE, Anchor::BottomLeft));
        }
        if let Some(f) = s.fps {
            hud.texts.push(text(format!("{f:.0} fps"), [12.0, 10.0], 14.0, WHITE, Anchor::TopRight));
        }
        if let Some(r) = s.results {
            results(&mut hud, r, s.names);
        }
        crate::hud_draw::watermark(&mut hud, s.size, s.ppp, art.hud.as_deref(), 0.0);
        hud
    }

    fn caption_draw(&self, c: &mut Canvas, art: &HudArt) {
        Self::draw_caption(c, art, &self.caption);
    }

    /// The replay screen's own layer (replay.js): the names over the trucks (`nameTags`), its own caption bar
    /// (`createCaption`) over the controls' bar (`.replay-view .race-caption`: the view less 44 px), the free camera's
    /// list of keys, and the version mark lifted over the bar (`liftWatermark`).
    pub fn replay_layer(&self, hud: &mut Hud, l: ReplayLayer) {
        let [w, h] = l.size;
        if w < 1.0 || h < 1.0 {
            return;
        }
        let art = &self.race.art;
        let tr = |s: &str| s.to_string();
        let s = HudState {
            race: None,
            results: None,
            settings: l.settings,
            size: l.size,
            ppp: l.ppp,
            dt: l.dt,
            camera: l.camera,
            trucks: l.trucks,
            ghosts: &[],
            watched: l.watched,
            player: None,
            speed_ft: 0.0,
            rpm: 0.0,
            gear: 0,
            instruments_on: false,
            gears: 0,
            drive: None,
            engine: None,
            steer: 0.0,
            view: l.view,
            cockpit_mode: 0,
            look: 0,
            flying: l.flying,
            fly_board: false,
            fps: None,
            paused: false,
            names: &[],
            names_mode: l.names_mode,
            mode: None,
            wheels: None,
            tr: &tr,
            finishing: None,
            race_skill: ("", ""),
            overlay: &[],
            zoom_readout: None,
            cockpit3d: false,
            extensions: &[],
            mirror: None,
            map_ghosts: Vec::new(),
        };
        name_tags(&mut Canvas::new(hud, l.size), art, &s);
        if let (Some((text, seconds)), Some(font)) = (l.said, art.message.clone()) {
            let advance = |ch: char, last: bool| advance_of(&font, ch, last);
            l.caption.show(&text, seconds, &advance);
        }
        l.caption.update(l.dt);
        Self::draw_caption(&mut Canvas::new(hud, [w, (h - (44.0 * l.ppp).round()).max(1.0)]), art, l.caption);
        for (i, line) in l.keys.iter().enumerate() {
            hud.texts.push(text(line.clone(), [16.0, 160.0 + i as f32 * 18.0], 15.0, WHITE, Anchor::TopLeft));
        }
        crate::hud_draw::watermark(hud, l.size, l.ppp, art.hud.as_deref(), l.bar_height);
    }

    /// The caption bar (caption.js `draw`).
    fn draw_caption(c: &mut Canvas, art: &HudArt, caption: &Caption) {
        let (Some(m), Some(font)) = (caption.message.as_ref(), art.message.as_deref()) else { return };
        // The 640 x 480 canvas kept in shape at the bottom of the view (`object-fit: contain`).
        let [w, h] = [c_size(c).0, c_size(c).1];
        let k = (w / caption::W).min(h / caption::H);
        let (ox, oy) = ((w - caption::W * k) / 2.0, h - caption::H * k);
        let at = |x: f64, y: f64| [ox + x * k, oy + y * k];
        let pose = m.pose();
        let (bw, bh) = (m.layout.width, m.layout.height);
        if pose.bar {
            let bar = caption::BAR;
            let a = bar[3] as f64 / 255.0;
            if pose.row_offset(0) == pose.row_offset(1) {
                let p = at(pose.x.round() + pose.row_offset(0), pose.y.round());
                c.rect([p[0], p[1], bw * k, bh * k], [bar[0], bar[1], bar[2]], a);
            } else {
                for r in 0..bh as usize {
                    let p = at((pose.x + pose.row_offset(r)).round(), pose.y.round() + r as f64);
                    c.rect([p[0], p[1], bw * k, k], [bar[0], bar[1], bar[2]], a);
                }
            }
        }
        let count: usize = m.layout.lines.iter().map(|l| l.text.chars().count()).sum();
        let mut index = 0;
        for (row, line) in m.layout.lines.iter().enumerate() {
            let n = line.text.chars().count();
            let mut x = pose.x + (bw - line.width) / 2.0;
            let top = pose.y + (caption::BAR_HEIGHT - caption::LINE_HEIGHT) / 2.0 + row as f64 * caption::LINE_HEIGHT;
            for (i, ch) in line.text.chars().enumerate() {
                let l = pose.letter(index, count);
                index += 1;
                if l.alpha > 0.0 && ch != ' ' {
                    let saved = c.alpha;
                    c.alpha *= l.alpha;
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    let (lx, ly) = ((x + l.dx).round(), (top + l.dy).round());
                    let p = at(lx + 1.0, ly + 1.0);
                    c.text(font, s, p[0], p[1], BLACK, k);
                    let p = at(lx, ly);
                    c.text(font, s, p[0], p[1], [0xf0, 0xf0, 0xf0], k);
                    c.alpha = saved;
                }
                x += advance_of(font, ch, i + 1 == n);
            }
        }
    }

    /// The course map the Map key shows.
    fn map(&mut self, c: &mut Canvas, art: &HudArt, s: &HudState) {
        let st = s.settings;
        let Some(me) = s.trucks.get(s.watched).or(s.trucks.first()) else { return };
        let summit = s.race.is_some_and(|r| r.summit.is_some());
        let places: Vec<Option<u32>> = (0..s.trucks.len()).map(|i| s.race.and_then(|r| r.trucks.get(i)).map(|t| t.place).or(Some(i as u32 + 1))).collect();
        let free_roam = s.race.is_none();
        // Not in a mode that plays without the track's race, nor where the mode's finder points nowhere (race.js
        // `mapCheckpoints`).
        let mode_state = s.mode.and_then(|m| m.state.as_ref());
        let mode_hides = s.mode.is_some_and(|m| !m.keeps_race)
            || mode_state.is_some_and(|st| omc_rules::extensions::race_loader::extension_finder_target(Some(st), s.watched, &[]) == omc_rules::extensions::race_loader::Finder::Hidden);
        let gates: Vec<Option<MapGate>> = if st.map_checkpoint && !summit && !free_roam && !mode_hides { self.race.gates.clone() } else { Vec::new() };
        // The trucks' colours and markers, and the other things a mode marks (minimap.js `set`'s `color`, `marker`,
        // `points`).
        let mark_of = |i: usize| s.mode.and_then(|m| m.map_marks.get(i).copied().flatten());
        let points: &[([f64; 3], Rgb)] = s.mode.map_or(&[], |m| &m.map_points);
        // The free camera chases no checkpoint: every one is drawn as the others are (user 2026-12-18).
        let current = s.race.and_then(|r| r.trucks.get(s.watched)).filter(|t| !t.finished && !s.flying).map(|t| t.checkpoint);
        let world = self.race.world_ft;
        match st.map_style {
            MapStyle::Classic => {
                let mode = cm::map_mode(st.minimap);
                if mode == cm::MAP_OFF {
                    return;
                }
                let (w, h) = c_size(c);
                c.alpha = 1.0 - cm::map_transparency(st.map_transparency);
                let k = h / 480.0 * cm::MAP_PIXELS_PER_FOOT;
                let (cx, cy) = (w * cm::MAP_ORIGIN[0], h * cm::MAP_ORIGIN[1]);
                let line = (h / 480.0).max(1.0) * cm::map_line_scale(st.map_line_width);
                let px = |x: f64, z: f64, wrap: bool| {
                    let [r, u] = cm::to_map_frame(x, z, me.pos[0], me.pos[2], me.heading, wrap, world);
                    [cx + r * k, cy - u * k]
                };
                let near = |x: f64, z: f64| cm::nearest_to_player(x, z, me.pos[0], me.pos[2], world);
                let road = cm::course_loop(&self.race.course, world);
                if road.len() > 2 {
                    let offsets = cm::edge_offsets(&road, cm::MAP_HALF_WIDTH_FT, self.race.open, world);
                    let runs = cm::wrap_runs(&road, !self.race.open, me.pos[0], me.pos[2], world);
                    for sign in [1.0, -1.0] {
                        for run in &runs {
                            let pts: Vec<[f64; 2]> = run.iter().map(|p| px(p.x + sign * offsets[p.i][0], p.z + sign * offsets[p.i][1], false)).collect();
                            c.path(&pts, line, [225, 225, 225], 0.85, None);
                        }
                    }
                    if self.race.open {
                        for i in [0, road.len() - 1] {
                            let [lx, lz] = near(road[i][0], road[i][1]);
                            let (a, b) = (px(lx + offsets[i][0], lz + offsets[i][1], false), px(lx - offsets[i][0], lz - offsets[i][1], false));
                            c.line(a, b, line, [225, 225, 225], 0.85, false);
                        }
                    }
                }
                self.blink = (self.blink + s.dt * 2.0) % 2.0;
                let pulse = (120.0 + 135.0 * if self.blink < 1.0 { self.blink } else { 2.0 - self.blink }).round() as u8;
                let unit = (h / 480.0).max(1.0);
                for (p, colour) in points {
                    let [x, y] = px(p[0], p[2], true);
                    if x < 4.0 * unit || y < 4.0 * unit || x > w - 4.0 * unit || y > h - 4.0 * unit {
                        continue;
                    }
                    c.disc([x, y], 3.0 * unit, BLACK, 1.0);
                    c.disc([x, y], 2.0 * unit, *colour, 1.0);
                }
                // The checkpoints: a bar across the road at each gate, the next one kept at the map's edge.
                for (i, g) in gates.iter().enumerate() {
                    let Some(g) = g else { continue };
                    let across = if g.half > 0.0 { g.half } else { cm::MAP_HALF_WIDTH_FT };
                    let (dx, dz) = (g.psi.cos() * across, -g.psi.sin() * across);
                    let [gx, gz] = near(g.pos[0], g.pos[2]);
                    let (mut a, mut b) = (px(gx - dx, gz - dz, false), px(gx + dx, gz + dz, false));
                    let next = Some(i) == current;
                    if next {
                        let [x, y] = px(g.pos[0], g.pos[2], true);
                        let edge = across * k + line;
                        if x < edge || y < edge || x > w - edge || y > h - edge {
                            let (ex, ey) = (x - cx, y - cy);
                            let f = (if ex > 0.0 { w - edge - cx } else { cx - edge } / ex.abs().max(1e-6)).min(if ey > 0.0 { h - edge - cy } else { cy - edge } / ey.abs().max(1e-6));
                            let (mx, my) = (cx + ex * f - x, cy + ey * f - y);
                            a = [a[0] + mx, a[1] + my];
                            b = [b[0] + mx, b[1] + my];
                        }
                    }
                    let col = if next { cm::NEXT_CHECKPOINT_COLOR } else { cm::CHECKPOINT_COLOR };
                    c.line(a, b, line, [col[0], col[1], col[2]], col[3] as f64 / 255.0, false);
                }
                let names = 1.0 - cm::name_transparency(st.name_transparency);
                let off_map = |[x, y]: [f64; 2]| x < 6.0 * unit || y < 7.0 * unit || x > w - 6.0 * unit || y > h - 7.0 * unit;
                let cross = |c: &mut Canvas, [x, y]: [f64; 2], colour: Rgb| {
                    for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                        c.rect([x + (dx - 0.5) * unit, y + (dy - 0.5) * unit, unit, unit], colour, 1.0);
                    }
                };
                let map_label = |c: &mut Canvas, text: &str, [x, y]: [f64; 2], colour: Rgb| {
                    let Some(font) = art.hud.as_deref().filter(|_| !text.is_empty()) else { return };
                    let saved = c.alpha;
                    c.alpha *= names;
                    let sc = unit * 0.6;
                    let (left, top) = (x - Canvas::width(font, text, sc) / 2.0, y + 3.0 * unit);
                    c.text(font, text, left + unit, top + unit, BLACK, sc);
                    c.text(font, text, left, top, colour, sc);
                    c.alpha = saved;
                };
                for g in &s.map_ghosts {
                    let at = px(g.pos[0], g.pos[2], true);
                    if off_map(at) {
                        continue;
                    }
                    cross(c, at, [pulse; 3]);
                    let text = cm::map_label(mode, &MapTruck { truck: &g.truck_name, driver: &g.driver, place: None, summit });
                    map_label(c, &text, at, cm::map_label_color(s.trucks.len(), s.player));
                }
                for i in (0..s.trucks.len()).rev() {
                    let t = &s.trucks[i];
                    let [mut x, mut y] = px(t.pos[0], t.pos[2], true);
                    let off = off_map([x, y]);
                    let mark = mark_of(i);
                    let arrow = mark.is_some_and(|m| m.1);
                    if off && !arrow {
                        continue;
                    }
                    if arrow {
                        // A marked truck is never lost: off the map it stays at the edge, on the line from the map's
                        // centre to it.
                        if off {
                            let (ex, ey, edge) = (x - cx, y - cy, 10.0 * unit);
                            let f = (if ex > 0.0 { w - edge - cx } else { cx - edge } / ex.abs().max(1e-6)).min(if ey > 0.0 { h - edge - cy } else { cy - edge } / ey.abs().max(1e-6));
                            x = cx + ex * f;
                            y = cy + ey * f;
                        }
                        let r = if self.blink < 1.0 { 5.0 } else { 4.0 } * unit;
                        diamond(c, [x, y], r + unit, BLACK);
                        diamond(c, [x, y], r, mark.map_or([0xff, 0xa2, 0x1f], |m| m.0));
                        if off {
                            continue;
                        }
                    } else {
                        cross(c, [x, y], mark.map_or([pulse; 3], |m| m.0));
                    }
                    let text = cm::map_label(mode, &MapTruck { truck: &t.truck_name, driver: &t.driver, place: places[i], summit });
                    map_label(c, &text, [x, y], cm::map_label_color(i, s.player));
                }
                c.alpha = 1.0;
            }
            MapStyle::Openmtm2 => {
                let mode = cm::open_map_mode(st.open_map_mode);
                if mode == cm::MAP_OFF {
                    return;
                }
                let (vw, vh) = c_size(c);
                // `.race-openmap`: right 9vh, top 16vh, 22vh x 44vh, at most 32vw wide.
                let (sw, sh) = ((0.22 * vh).min(0.32 * vw), 0.44 * vh);
                let (ox, oy) = (vw - 0.09 * vh - sw, 0.16 * vh);
                c.alpha = 1.0 - cm::map_transparency(st.map_transparency);
                let focus = s.watched;
                let jumped = self.last_pos.is_some_and(|p| (me.pos[0] - p[0]).hypot(me.pos[2] - p[1]) > cm::OPEN_MAP_SNAP_FT);
                let eased = match self.eased {
                    Some(e) if focus == self.last_focus && !jumped => cm::ease_angle(e, me.heading, s.dt, cm::OPEN_MAP_TURN_S),
                    _ => me.heading,
                };
                self.eased = Some(eased);
                self.last_focus = focus;
                self.last_pos = Some([me.pos[0], me.pos[2]]);
                let target = cm::open_map_zoom(st.open_map_zoom);
                let mut zoom = self.zoom_now.unwrap_or(target);
                if s.dt > 0.0 {
                    zoom *= ((target / zoom).ln() * (1.0 - (-s.dt / cm::OPEN_MAP_ZOOM_S).exp())).exp();
                }
                self.zoom_now = Some(zoom);
                let u = sh / 475.0;
                let span = cm::OPEN_MAP_SPAN_FT / zoom;
                let k = sh / span;
                let eye = span * cm::OPEN_MAP_EYE;
                let (cx, cy) = (sw * cm::OPEN_MAP_ORIGIN[0], sh * cm::OPEN_MAP_ORIGIN[1]);
                let screen = |r: f64, a: f64| cm::tilt_project(r, a, cm::OPEN_MAP_TILT, eye).map(|p| [cx + p[0] * k, cy - p[1] * k]);
                let frame = |x: f64, z: f64, wrap: bool| cm::to_map_frame(x, z, me.pos[0], me.pos[2], eased, wrap, world);
                let fade = |x: f64, y: f64| cm::strip_fade(y / sh, cm::FADE_TOP, cm::FADE_BOTTOM) * cm::strip_fade(x / sw, cm::FADE_SIDE, cm::FADE_SIDE);
                let min_ahead = (eye * 0.2 - eye) / cm::OPEN_MAP_TILT.sin() + 1e-3;
                let line_k = cm::map_line_scale(st.map_line_width);
                // The course layer, faded toward the strip's ends and sides as the canvas's mask does.
                let layer = Some(omc_render::HudFade { rect: [ox as f32, oy as f32, sw as f32, sh as f32], top: cm::FADE_TOP as f32, bottom: cm::FADE_BOTTOM as f32, side: cm::FADE_SIDE as f32 });
                // open-map.js `polyline`: a run of map points as one path, cut where it runs behind the eye, each
                // piece stroked whole.
                let stroke = |c: &mut Canvas, run: &[[f64; 2]], width: f64, color: Rgb, a: f64| {
                    let list: Vec<[f64; 2]> = run.iter().map(|p| frame(p[0], p[1], false)).collect();
                    let mut piece: Vec<[f64; 2]> = Vec::new();
                    let at = |r: f64, a: f64| screen(r, a).map(|q| [ox + q[0], oy + q[1]]);
                    let cut = |p: [f64; 2], q: [f64; 2]| {
                        let f = (min_ahead - p[1]) / (q[1] - p[1]);
                        at(p[0] + (q[0] - p[0]) * f, min_ahead)
                    };
                    for i in 0..list.len() {
                        let b = list[i];
                        let prev = i.checked_sub(1).map(|j| list[j]);
                        if b[1] >= min_ahead {
                            if piece.is_empty() {
                                if let Some(c0) = prev.filter(|p| p[1] < min_ahead).and_then(|p| cut(p, b)) {
                                    piece.push(c0);
                                }
                            }
                            if let Some(q) = at(b[0], b[1]) {
                                piece.push(q);
                            }
                        } else if !piece.is_empty() {
                            if let Some(c1) = prev.and_then(|p| cut(p, b)) {
                                piece.push(c1);
                            }
                            c.path(&piece, width, color, a, layer);
                            piece.clear();
                        }
                    }
                    c.path(&piece, width, color, a, layer);
                };
                let path = cm::smooth_course_path(&cm::course_segments(&self.race.course, world), !self.race.open, world);
                if path.len() > 1 {
                    let runs: Vec<Vec<[f64; 2]>> = cm::wrap_runs(&path, false, me.pos[0], me.pos[2], world).iter().map(|r| r.iter().map(|p| [p.x, p.z]).collect()).collect();
                    for run in &runs {
                        stroke(c, run, 5.5 * u * line_k, BLACK, 0.45);
                    }
                    for run in &runs {
                        stroke(c, run, 2.5 * u * line_k, [240, 240, 240], 0.92);
                    }
                }
                for (i, g) in gates.iter().enumerate() {
                    let Some(g) = g else { continue };
                    // A gate wider than the map's longest bar is shortened round where the course crosses it, not
                    // round its centre, which on a very wide gate lies far off the line (OMC; Windows tester 2026-12-07).
                    let (from, to) = if g.half > 0.0 { cm::gate_bar_span(g.half, g.crossing, 60.0 * u / k) } else { (-cm::MAP_HALF_WIDTH_FT, cm::MAP_HALF_WIDTH_FT) };
                    let (ax, az) = (g.psi.cos(), -g.psi.sin());
                    let [gx, gz] = cm::nearest_to_player(g.pos[0], g.pos[2], me.pos[0], me.pos[2], world);
                    let col = if Some(i) == current { cm::NEXT_CHECKPOINT_COLOR } else { cm::CHECKPOINT_COLOR };
                    stroke(c, &[[gx + ax * from, gz + az * from], [gx + ax * to, gz + az * to]], 2.5 * u * line_k, [col[0], col[1], col[2]], col[3] as f64 / 255.0);
                }
                // What an extension marks (a ball): small dots in their colour.
                for (p, colour) in points {
                    let [r, a] = frame(p[0], p[2], true);
                    let Some([x, y]) = screen(r, a) else { continue };
                    let alpha = fade(x, y);
                    if alpha > 0.0 {
                        c.disc([ox + x, oy + y], 3.5 * u, BLACK, alpha);
                        c.disc([ox + x, oy + y], 2.4 * u, *colour, alpha);
                    }
                }
                // The trucks, the focused one last so it stays on top.
                let name_alpha = 1.0 - cm::name_transparency(st.name_transparency);
                let label_scale = name_tag_scale(vh);
                let label = |c: &mut Canvas, txt: &str, x: f64, y: f64, colour: Rgb, alpha: f64| {
                    let Some(font) = art.hud.as_deref().filter(|_| !txt.is_empty() && alpha > 0.0) else { return };
                    let saved = c.alpha;
                    c.alpha *= alpha;
                    let gap = 7.0 * u;
                    let width = Canvas::width(font, txt, label_scale);
                    let top = (y - font.line_height as f64 * label_scale / 2.0).round();
                    let mut left = (x - gap - width).round();
                    if left < label_scale {
                        left = (x + gap).round();
                    }
                    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                        c.text(font, txt, ox + left + dx * label_scale, oy + top + dy * label_scale, BLACK, label_scale);
                    }
                    c.text(font, txt, ox + left, oy + top, colour, label_scale);
                    c.alpha = saved;
                };
                let marker = |c: &mut Canvas, x: f64, y: f64, colour: Rgb, alpha: f64| {
                    c.disc([ox + x, oy + y], 4.5 * u, BLACK, alpha);
                    c.disc([ox + x, oy + y], 3.0 * u, colour, alpha);
                };
                let open_label = |truck: &str, driver: &str, place: Option<u32>| cm::open_map_label(mode, &MapTruck { truck, driver, place, summit });
                for g in &s.map_ghosts {
                    let txt = open_label(&g.truck_name, &g.driver, None);
                    let [r, a] = frame(g.pos[0], g.pos[2], true);
                    if let Some([x, y]) = screen(r, a) {
                        let alpha = fade(x, y);
                        if alpha > 0.0 {
                            marker(c, x, y, [255, 255, 255], alpha);
                            let colour = if Some(s.trucks.len()) == s.player { [0xff, 0xd2, 0x1f] } else { [255, 255, 255] };
                            label(c, &txt, x, y, colour, name_alpha * alpha);
                        }
                    }
                }
                let mut order: Vec<usize> = (0..s.trucks.len()).filter(|i| *i != focus).collect();
                order.push(focus.min(s.trucks.len() - 1));
                for i in order {
                    let t = &s.trucks[i];
                    let txt = open_label(&t.truck_name, &t.driver, places[i]);
                    let colour_of = |i: usize| if Some(i) == s.player { [0xff, 0xd2, 0x1f] } else { [255, 255, 255] };
                    let colour = colour_of(i);
                    if i == focus {
                        let (sn, cs) = cm::wrap_angle(t.heading - eased).sin_cos();
                        let rot = |x: f64, y: f64| [ox + cx + x * cs - y * sn, oy + cy + x * sn + y * cs];
                        let pts = [rot(0.0, -8.0 * u), rot(6.0 * u, 6.0 * u), rot(0.0, 2.5 * u), rot(-6.0 * u, 6.0 * u)];
                        // The chevron: two triangles either side of its spine, with a black edge.
                        for (a, b) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
                            c.line(pts[a], pts[b], 3.0 * u, BLACK, 1.0, true);
                        }
                        let fill = mark_of(i).map_or([0xff, 0xd2, 0x1f], |m| m.0);
                        c.tri([pts[0], pts[1], pts[2]], fill, 1.0);
                        c.tri([pts[0], pts[2], pts[3]], fill, 1.0);
                        label(c, &txt, cx, cy, colour, name_alpha);
                        continue;
                    }
                    let [r, a] = frame(t.pos[0], t.pos[2], true);
                    let mark = mark_of(i);
                    if let Some((colour, true)) = mark {
                        // A marked truck is never lost: off the strip (or behind the view) it stays at the edge, on its
                        // bearing.
                        let [mut x, mut y] = screen(r, a).unwrap_or([cx + r * k, cy - a * k]);
                        let edge = 10.0 * u;
                        if x < edge || y < edge || x > sw - edge || y > sh - edge {
                            let (ex, ey) = (x - cx, y - cy);
                            let f = (if ex > 0.0 { sw - edge - cx } else { cx - edge } / ex.abs().max(1e-6)).min(if ey > 0.0 { sh - edge - cy } else { cy - edge } / ey.abs().max(1e-6));
                            x = cx + ex * f;
                            y = cy + ey * f;
                        }
                        let alpha = fade(x, y).max(0.75);
                        let rr = 5.0 * u;
                        let saved = c.alpha;
                        c.alpha *= alpha;
                        diamond(c, [ox + x, oy + y], rr + u, BLACK);
                        diamond(c, [ox + x, oy + y], rr, colour);
                        c.alpha = saved;
                        label(c, &txt, x, y, colour_of(i), name_alpha * alpha);
                        continue;
                    }
                    let Some([x, y]) = screen(r, a) else { continue };
                    let alpha = fade(x, y);
                    if alpha <= 0.0 {
                        continue;
                    }
                    marker(c, x, y, mark.map_or([255, 255, 255], |m| m.0), alpha);
                    label(c, &txt, x, y, colour, name_alpha * alpha);
                }
                c.alpha = 1.0;
            }
        }
    }
}

/// A diamond of half-diagonal `r` at `at` (minimap.js, open-map.js: a marked truck).
fn diamond(c: &mut Canvas, at: [f64; 2], r: f64, colour: Rgb) {
    let [x, y] = at;
    c.tri([[x, y - r], [x + r, y], [x, y + r]], colour, 1.0);
    c.tri([[x, y - r], [x, y + r], [x - r, y]], colour, 1.0);
}

/// The canvas's window size.
fn c_size(c: &Canvas) -> (f64, f64) {
    (c.size[0], c.size[1])
}

/// How far the caption's pen moves for a letter (caption.js `advanceOf`).
fn advance_of(font: &Font, ch: char, last: bool) -> f64 {
    if ch == ' ' {
        (font.line_height as f64 * 0.4).round() + 1.0
    } else {
        let mut buf = [0u8; 4];
        font.width(ch.encode_utf8(&mut buf)) as f64 + if last { 0.0 } else { 1.0 }
    }
}

/// The timing board (race.js `showRace`), in the Small LCD font at CP3's place.
fn timing_board(c: &mut Canvas, art: &HudArt, s: &HudState, scale: f64) {
    let Some(font) = art.lcd.as_deref().or(art.hud.as_deref()) else { return };
    let (w, h) = c_size(c);
    let tr = s.tr;
    let rows: Vec<Row> = match s.race {
        None => return,
        Some(_) if s.flying && !s.fly_board => return,
        Some(r) if s.flying => {
            // The free camera: the race's lap (the leader's) and its clock, at the top in the middle.
            let leader = r.trucks.iter().find(|t| t.place == 1).or(r.trucks.first());
            let rows = match (&r.summit, leader) {
                (Some((left, _)), _) => vec![Row::pair(tr("Time Remaining:"), game_time(*left))],
                (None, Some(l)) => vec![Row::pair(tr("[lap count]Lap:"), format!("{}/{}", l.lap.min(r.laps), r.laps)), Row::pair(tr("Clock:"), game_time(r.clock))],
                _ => return,
            };
            let panel = Panel { width: 0.0, scale, row_height: Some(15.0), fit: true, color: HUD_GREY };
            let [pw, _] = panel.size(font, &rows);
            panel.draw(c, font, &rows, ((w - pw) / 2.0).round(), 4.0);
            return;
        }
        Some(_) if !s.settings.timing_hud => return,
        // An extension's own board (race-loader.js `hud`'s rows): a third cell is the place's middle column.
        Some(_) if s.mode.is_some_and(|m| m.rows.is_some()) => s
            .mode
            .and_then(|m| m.rows.as_ref())
            .map(|rows| {
                let pieces = s.mode.and_then(|m| m.pieces.as_ref());
                rows.iter()
                    .enumerate()
                    .map(|(k, r)| (k, match r.as_slice() {
                        [a, b, c, ..] => Row { label: a.clone(), value: Some(b.clone()), middle: Some(c.clone()), label_color: None, value_pieces: None },
                        [a, b] => Row::pair(a.clone(), b.clone()),
                        [a] => Row::pair(a.clone(), String::new()),
                        [] => Row::pair("", ""),
                    }))
                    .map(|(k, mut row)| {
                        // A value in coloured pieces (Combat's hit points and wheels).
                        if let Some(cell) = pieces.and_then(|p| p.get(k)).and_then(|r| r.get(1)).filter(|c| c.iter().any(|p| p.1.is_some())) {
                            row.value_pieces = Some(cell.clone());
                        }
                        row
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Some(r) => {
            let Some(me) = r.trucks.get(s.watched).or(r.trucks.first()) else { return };
            let n = r.trucks.len();
            if r.drag.is_some() {
                vec![
                    Row::pair(tr("Clock:"), game_time(if me.finished && me.dq.is_none() { me.race_time } else { r.clock })),
                    Row::pair(tr("Reaction:"), me.reaction.map(|v| format!("{v:.2}")).unwrap_or_else(|| "--.--".into())),
                    Row::pair("", ""),
                    Row::pair(tr("Place:"), format!("{}/{n}", me.place)),
                ]
            } else if let Some((left, _)) = &r.summit {
                let mut rows = vec![
                    Row::pair(tr("Time Remaining:"), game_time(*left)),
                    Row::pair(tr("Score:"), format!("{}", me.score.round() as i64)),
                    Row::pair(tr("Place:"), format!("{}/{n}", me.place)),
                    Row::pair("", ""),
                ];
                // summitBoard: every driver with their score, the leader first; the player's name in dark red.
                let mut board: Vec<(usize, i64)> = r.trucks.iter().enumerate().map(|(i, t)| (i, t.score.round() as i64)).collect();
                board.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                let mine = board.iter().position(|&(i, _)| Some(i) == s.player);
                for (_, (i, score)) in board.into_iter().enumerate().filter(|(k, _)| omc_rules::race_setup::on_board(*k, mine)) {
                    let name = s.trucks.get(i).map(|t| t.truck_name.clone()).unwrap_or_else(|| format!("Driver {}", i + 1));
                    let mut row = Row::pair(name, score.to_string());
                    if Some(i) == s.player {
                        row.label_color = Some([0x80, 0, 0]);
                    }
                    rows.push(row);
                }
                rows
            } else {
                let gap_label = if matches!(r.gap, Some((omc_sim::timing::GapKind::Lead, _))) { tr("Lead:") } else { tr("Back:") };
                vec![
                    Row::pair(tr("Lap:"), game_time(me.lap_time)),
                    Row::pair(tr("Best:"), game_time(me.best)),
                    Row::pair(tr("Clock:"), game_time(r.clock)),
                    Row::pair("", ""),
                    Row::pair(gap_label, game_time(r.gap.map(|g| g.1).unwrap_or(0.0))),
                    Row { label: tr("Place:"), value: Some(format!("{} {}/{}", tr("[lap count]Lap:"), me.lap, r.laps)), middle: Some(format!("{}/{n}", me.place)), label_color: None, value_pieces: None },
                ]
            }
        }
    };
    // Wheels damage (race.js `withDamage`): the board's last line, the damage left before a wheel comes off for the
    // watched truck; 0% with a wheel off, with the pit crew's or the wait's seconds.
    let mut rows = rows;
    if let Some(view) = s.wheels.and_then(|w| w.get("trucks")).and_then(|t| t.get(s.watched)) {
        use omc_rules::extensions::{combat_race::damage_colour, loose_wheels::damage_text};
        let d = damage_text(Some(view));
        let mut figure = vec![(format!("{}%", d.percent), hex_rgb(damage_colour(f64::from(d.percent) / 100.0)))];
        if let Some(extra) = d.extra {
            figure.push((if d.pit { format!(" {} {}s", tr("pit"), extra as i64) } else { format!(" {}s", extra as i64) }, None));
        }
        let mut row = Row::pair(tr("Wheels:"), figure.iter().map(|p| p.0.as_str()).collect::<String>());
        row.value_pieces = Some(figure);
        rows.push(row);
    }
    // CP3's place: the first letter at 3/640 of the width, the rows' tops at 16/480 of the height.
    let panel = Panel { width: 202.0, scale, row_height: Some(15.0), fit: false, color: HUD_GREY };
    let (x, y) = ((3.0 * w / 640.0).round() - 2.0 * scale, (16.0 * h / 480.0).round() - 2.0 * scale);
    panel.draw(c, font, &rows, x, y);
}

/// Each engine board's width in font pixels, and the gap between them in 640 x 480 ones (race.js `ENGINE_BOARD_W`,
/// `ENGINE_BOARD_GAP`).
const ENGINE_BOARD_W: f64 = 118.0;
const ENGINE_BOARD_GAP: f64 = 12.0;

/// 4x4 Evolution's transfer case, as race.js names it (`DRIVE_MODES`): 0 2WD, 1 4WD High, 2 4WD Low.
pub(crate) const DRIVE_MODES: [&str; 3] = ["2WD", "4WD High", "4WD Low"];

/// The transfer case's name (race.js `DRIVE_MODES[transfer] ?? ""`).
pub(crate) fn drive_mode_name(transfer: i32) -> &'static str {
    usize::try_from(transfer).ok().and_then(|i| DRIVE_MODES.get(i)).copied().unwrap_or("")
}

/// An Evo vehicle's transfer case over the gear strip (race.js `driveHud`): the HUD font fitted to the text, its top at
/// 436/480 of the height, centred on a whole device pixel.
fn drive_hud(c: &mut Canvas, art: &HudArt, s: &HudState, scale: f64) {
    let (Some(transfer), Some(font)) = (s.drive, art.hud.as_deref()) else { return };
    let rows = [Row { label: drive_mode_name(transfer).to_string(), value: None, middle: None, label_color: None, value_pieces: None }];
    let panel = Panel { width: 0.0, scale, row_height: None, fit: true, color: HUD_GREY };
    let (w, h) = c_size(c);
    let [pw, _] = panel.size(font, &rows);
    panel.draw(c, font, &rows, ((w - pw) / 2.0).round(), (436.0 * h / 480.0).round());
}

/// An Evolution vehicle's engine counters over its drive mode (race.js `engineHuds`): two boards of two rows side by
/// side in the middle, their feet on the drive mode's top, so that no figure moves another.
fn engine_hud(c: &mut Canvas, art: &HudArt, s: &HudState, scale: f64) {
    let (Some(f), Some(font)) = (s.engine, art.hud.as_deref()) else { return };
    let row = |label: &str, value: &str| Row { label: (s.tr)(label), value: Some(value.into()), middle: None, label_color: None, value_pieces: None };
    let boards = [[row("Oil", &f.oil), row("Fuel", &f.fuel)], [row("Water", &f.water), row("Boost", &f.boost)]];
    let panel = Panel { width: ENGINE_BOARD_W, scale, row_height: None, fit: false, color: HUD_GREY };
    let (w, h) = c_size(c);
    let (middle, foot, gap) = ((w / 2.0).round(), (436.0 * h / 480.0).round(), (ENGINE_BOARD_GAP * h / 480.0 / 2.0).round());
    for (i, rows) in boards.iter().enumerate() {
        let [bw, bh] = panel.size(font, rows);
        panel.draw(c, font, rows, if i == 0 { middle - gap - bw } else { middle + gap }, foot - bh);
    }
}

/// The chase view's gauges (race-gauges.js `set`).
fn gauges_draw(c: &mut Canvas, art: &HudArt, s: &HudState, scale: f64) {
    let (w, h) = c_size(c);
    let l = gauge_layout(w, h, scale);
    let kph = s.settings.units == Units::Kph;
    // The figures at Options' HUD text size (OMC only), centred where the game's are; the dials keep theirs.
    let k = scale * hud_text_scale(s.settings.hud_text_size);
    let label = |c: &mut Canvas, t: &str, x: f64, y: f64, color: Rgb| {
        let Some(font) = art.hud.as_deref() else { return };
        let tw = Canvas::width(font, t, k);
        let (left, top) = ((x - tw / 2.0).round(), (y - 8.0 * k).round());
        c.text(font, t, left + k, top + k, BLACK, k);
        c.text(font, t, left, top, color, k);
    };
    let face = |c: &mut Canvas, centre: [f64; 2], angle: &dyn Fn(f64) -> f64, labels: &[u32]| {
        for n in labels {
            let a = angle(*n as f64);
            let (cs, sn) = (a.cos(), a.sin());
            c.line([centre[0] + cs * l.tick_from, centre[1] + sn * l.tick_from], [centre[0] + cs * l.tick_to, centre[1] + sn * l.tick_to], l.tick_width, [225, 225, 225], 0.9, false);
            label(c, &n.to_string(), centre[0] + cs * l.label_r, centre[1] + sn * l.label_r, HUD_GREY);
        }
    };
    let (max, step) = if kph { gauges::SPEED_SCALE_KPH } else { gauges::SPEED_SCALE_MPH };
    let speeds: Vec<u32> = (0..=max / step).map(|i| i * step).collect();
    face(c, l.speedo, &|v| gauges::speed_angle(v, kph), &speeds);
    face(c, l.tacho, &gauges::rpm_angle, &(0..10).collect::<Vec<u32>>());
    let reading = if kph { gauges::kph_from_feet_per_second(s.speed_ft) } else { gauges::mph_from_feet_per_second(s.speed_ft) };
    c.needle(art.needle.as_deref(), l.speedo[0], l.speedo[1], gauges::speed_angle(reading, kph), l.needle_r);
    c.needle(art.needle.as_deref(), l.tacho[0], l.tacho[1], gauges::rpm_angle((s.rpm / 1000.0).max(0.0)), l.needle_r);
    gear_indicator(c, art, s, k, l.gear);
}

/// OMC's gear strip alone uses a bundled smooth font at device resolution: the in-game font (Russo One) while it is
/// chosen (the HUD's font is then the vector one), else the heading font.
/// Fit equally spaced cells to the largest actual label, not the legacy fixed 10-pixel pitch. The strip is drawn at 0.8
/// of its first size, its cells 0.8 as far apart (user report, 2026-12-15).
fn gear_indicator(c: &mut Canvas, art: &HudArt, s: &HudState, scale: f64, [gx, gy, _]: [f64; 3]) {
    use omc_ui::bitmap::ttf::{Family, Style, SystemFonts};
    let items = gauges::gear_strip(s.gear, s.gears);
    let active = gauges::gear_label(s.gear);
    let (w, h) = c_size(c);
    let font = SystemFonts::shared();
    let bitmap = art.hud.as_deref();
    let family = if bitmap.is_some_and(|f| f.vector.is_some()) { Family::Game } else { Family::Heading };
    let mut k = scale.min(h / 330.0).max(0.1) * 0.8;
    let measure = |k: f64, item: &str| -> f64 {
        if let Some(font) = &font {
            let style = Style::new(family, (19.0 * k) as f32, true, false);
            f64::from(font.width(&style, item))
        } else if let Some(font) = bitmap {
            Canvas::width(font, item, k)
        } else { 12.0 * k }
    };
    let cell = |k: f64| -> f64 {
        (items.iter().map(|t| measure(k, t)).fold(0.0, f64::max).max(14.0 * k) + 10.0 * k) * 0.8
    };
    let max_width = w * 0.46;
    k *= (max_width / (cell(k) * items.len() as f64)).min(1.0);
    let pitch = cell(k);
    let style = Style::new(family, (19.0 * k) as f32, true, false);
    let line_height = font.as_ref().map_or_else(|| bitmap.map_or(20.0 * k, |f| f.line_height as f64 * k), |f| f64::from(f.line_height(&style)));
    let top = (gy - line_height / 2.0).clamp(0.0, (h - line_height - 5.0 * k).max(0.0));
    let mut quads = Vec::new();
    let opacity = (255.0 * c.alpha.clamp(0.0, 1.0)).round() as u8;
    for (i, item) in items.iter().enumerate() {
        let x = gx + (i as f64 - (items.len() - 1) as f64 / 2.0) * pitch;
        let left = (x - measure(k, item) / 2.0).round();
        let color = gauges::gear_color(i as i32 + 1);
        let selected = *item == active;
        let color = gauges::gear_brightness(color, if selected { 100 } else { 66 });
        let shadow = k.max(1.0);
        if let Some(font) = &font {
            font.draw(&style, item, (left + shadow) as f32, (top + shadow) as f32, 1.0, [0.0, 0.0], [0, 0, 0, (u16::from(opacity) * 230 / 255) as u8], None, 0.0, &mut quads);
            font.draw(&style, item, left as f32, top as f32, 1.0, [0.0, 0.0], [color[0], color[1], color[2], opacity], None, 0.0, &mut quads);
        } else if let Some(font) = bitmap {
            c.text(font, item, left + shadow, top + shadow, BLACK, k);
            c.text(font, item, left, top, color, k);
        }
        if selected {
            let half = (measure(k, item) / 2.0).max(4.0 * k);
            let y = (top + line_height + k).min(h - 2.0 * k);
            c.line([x - half, y + shadow], [x + half, y + shadow], 2.0 * k, BLACK, 0.8, true);
            c.line([x - half, y], [x + half, y], 1.6 * k, color, 1.0, true);
        }
    }
    for q in quads {
        c.hud.shapes.push(omc_render::HudShape::Image { image: q.image, src: q.src, dst: q.dst, color: q.color });
    }
}

/// The cockpit's own panel, wheel, needles and shifter (cockpit.js `setDashboard`), the 640 x 480 art stretched
/// over the view.
fn dashboard(c: &mut Canvas, cp: &CockpitArt, art: &HudArt, s: &HudState) {
    let Some(layout) = cp.layout.as_ref() else { return };
    let (w, h) = c_size(c);
    let (sx, sy) = (w / 640.0, h / 480.0);
    let place = |r: [f64; 4]| [r[0] * sx, r[1] * sy, r[2] * sx, r[3] * sy];
    let side = panel_for_look(s.look);
    if let Some(p) = cp.panels.get(side).or(cp.panels.get("front")) {
        c.image(p, [0.0, 0.0, w, h]);
    }
    if side != "front" {
        return;
    }
    let kph = s.settings.units == Units::Kph;
    let reading = gauges::mph_from_feet_per_second(s.speed_ft) * if kph { 1.609344 } else { 1.0 };
    let (sp, ta) = (&layout.speedometer, &layout.tachometer);
    // The needles on the panel's 640 x 480 pixels, scaled with it (the canvas is stretched).
    let needle = |c: &mut Canvas, centre: [f64; 2], angle: f64, radius: f64| {
        let first = c.hud.shapes.len();
        c.needle(art.needle.as_deref(), centre[0], centre[1], angle, radius);
        for shape in &mut c.hud.shapes[first..] {
            stretch(shape, sx as f32, sy as f32);
        }
    };
    needle(c, sp.center, gauges::gauge_angle(reading / if kph { 1.609344 } else { 1.0 }, sp.zero_angle - 90.0, sp.degrees_per_unit, 110.0), sp.radius);
    needle(c, ta.center, gauges::gauge_angle(s.rpm, ta.zero_angle - 90.0, ta.degrees_per_unit, 9000.0), ta.radius);
    if let Some(img) = cp.wheel.get(&wheel_frame(s.steer)) {
        let r = layout.steering_wheel;
        c.image(img, place([r[0], r[1], img.width as f64, img.height as f64]));
    }
    let gear = ["", "P", "R", "N", "1", "2", "3"][s.gear.clamp(0, 6) as usize];
    let shifter = if s.instruments_on { &cp.shifter_backlit } else { &cp.shifter };
    if let Some(img) = shifter.get(gear) {
        let r = layout.shifter_rect;
        c.image(img, place([r[0], r[1], img.width as f64, img.height as f64]));
    }
    if let Some(img) = cp.shift_light.as_ref().filter(|_| s.rpm >= SHIFT_LIGHT_RPM) {
        let r = layout.shift_light_rect;
        c.image(img, place([r[0], r[1], img.width as f64, img.height as f64]));
    }
    if let (Some(img), Some(m), true) = (cp.mirror.as_ref(), layout.mirrors.first(), s.settings.mirror_on) {
        c.image(img, place([m.bitmap_rect[0], m.bitmap_rect[1], img.width as f64, img.height as f64]));
    }
}

/// A shape drawn on the 640 x 480 dashboard, stretched over the view.
fn stretch(shape: &mut omc_render::HudShape, sx: f32, sy: f32) {
    if let omc_render::HudShape::Tri { pts, .. } = shape {
        for p in pts.iter_mut() {
            *p = [p[0] * sx, p[1] * sy];
        }
    }
}

/// The finder (cockpit.js `setFinder`, race.js): the ring, the arrow and dot green when lined up, the number.
fn finder(c: &mut Canvas, cp: &CockpitArt, art: &HudArt, s: &HudState, gates: &[Option<MapGate>], scale: f64) {
    let Some(r) = s.race else { return };
    // Not for the free camera, which chases no checkpoint (user 2026-12-18).
    if !s.settings.finder || r.summit.is_some() || s.flying {
        return;
    }
    let Some(me) = s.trucks.first() else { return };
    let next = r.trucks.first().map(|t| t.checkpoint).unwrap_or(0);
    // An extension may point the finder at something else (a rival racer), without a number, or hide it
    // (`extensionFinderTarget`).
    let positions: Vec<Option<[f64; 3]>> = s.trucks.iter().map(|t| Some(t.pos)).collect();
    let target = match omc_rules::extensions::race_loader::extension_finder_target(r.extension.as_ref(), 0, &positions) {
        omc_rules::extensions::race_loader::Finder::Hidden => return,
        omc_rules::extensions::race_loader::Finder::At(p) => Some(p),
        omc_rules::extensions::race_loader::Finder::Checkpoints => None,
    };
    // The gates' list is the race's: the next one's centre.
    let gate_pos = match (target, gates.get(next)) {
        (Some(p), _) => p,
        (None, Some(Some(gate))) => gate.pos,
        _ => return,
    };
    let angle = finder_angle(me.pos, me.heading, gate_pos);
    let (w, h) = c_size(c);
    let left = (w - 36.0 * scale).round() - 30.0 * scale;
    let top = (37.0 * h / 480.0).round() - 30.0 * scale;
    let (cx, cy) = (left + 30.0 * scale, top + 30.0 * scale);
    let rgba = cp.finder.get("ring").map(|i| (i.rgba.as_slice(), i.width as usize, i.height as usize));
    let (ring, inner, outer) = omc_rules::hud::cockpit::ring_shape(rgba);
    c.ring([cx, cy], (inner + outer) / 2.0 * scale, (outer - inner) * scale, ring, 1.0);
    let green = finder_lined_up(angle);
    let (arrow, dot) = if green { ("arrowGreen", "dotGreen") } else { ("arrowRed", "dotRed") };
    if let Some(img) = cp.finder.get(arrow) {
        c.image(img, [cx - 6.0 * scale, cy - 21.0 * scale, 12.0 * scale, 6.0 * scale]);
    }
    if let Some(img) = cp.finder.get(dot) {
        let (a, rr) = (angle.to_radians(), 23.0 * scale);
        c.image(img, [(cx + a.cos() * rr - 3.0 * scale).round(), (cy - a.sin() * rr - 3.0 * scale).round(), 6.0 * scale, 6.0 * scale]);
    }
    if let (Some(font), None) = (art.hud.as_deref(), target) {
        let t = (next + 1).to_string();
        let lx = (cx - Canvas::width(font, &t, scale) / 2.0).round();
        c.text(font, &t, lx + scale, cy - 8.0 * scale + scale, BLACK, scale);
        c.text(font, &t, lx, cy - 8.0 * scale, [0xe0, 0xe0, 0xe0], scale);
    }
}

/// Horizontal and vertical offsets in units of half the screen height at unit depth, and depth in feet.
fn camera_space(cam: &CameraInput) -> impl Fn([f64; 3]) -> [f64; 3] + '_ {
    // The camera's frame in the game's axes (the scene's z mirrored back): projection is the same either way.
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let scene = |v: [f64; 3]| [v[0], v[1], -v[2]];
    let f = norm(scene(cam.forward));
    let r = norm(cross(f, scene(cam.up)));
    let u = cross(r, f);
    let t = (cam.fov_deg.to_radians() / 2.0).tan();

    move |p| {
        let d = scene([p[0] - cam.position[0], p[1] - cam.position[1], p[2] - cam.position[2]]);
        [dot(d, r) / t, dot(d, u) / t, dot(d, f)]
    }
}

/// OMC-only diagnostic. Draw through scenery so a drop below a bridge stays visible.
pub fn heli_path(hud: &mut Hud, size: [f64; 2], cam: &CameraInput, path: &[[f64; 3]]) {
    const NEAR: f64 = 0.5;
    let view = camera_space(cam);
    // Clip before dividing by depth, including when the camera sits inside the truck.
    let clip = |p: &mut [f64; 3], q: [f64; 3]| {
        if p[2] < NEAR {
            let u = (NEAR - p[2]) / (q[2] - p[2]);
            p[0] += u * (q[0] - p[0]);
            p[1] += u * (q[1] - p[1]);
            p[2] = NEAR;
        }
    };
    let [w, h] = size;
    let screen = |[x, y, z]: [f64; 3]| [(w + h * x / z) * 0.5, (1.0 - y / z) * h * 0.5];
    let mut c = Canvas::new(hud, size);
    let k = (h / 720.0).max(1.0);
    let cyan = [0, 245, 255];
    // Stroke each visible run as a whole so individual segment outlines never cross the cyan curve.
    let mut points = Vec::with_capacity(path.len());
    let mut stroke = |points: &mut Vec<[f64; 2]>| {
        if let [a, b] = points[..] {
            c.line(a, b, 5.0 * k, BLACK, 0.85, true);
            c.line(a, b, 2.5 * k, cyan, 1.0, true);
        } else {
            c.path(points, 5.0 * k, BLACK, 0.85, None);
            c.path(points, 2.5 * k, cyan, 1.0, None);
        }
        points.clear();
    };
    for segment in path.windows(2) {
        let (mut a, mut b) = (view(segment[0]), view(segment[1]));
        if a[2] < NEAR && b[2] < NEAR {
            continue;
        }
        let exits = b[2] < NEAR;
        clip(&mut a, b);
        clip(&mut b, a);
        let (a, b) = (screen(a), screen(b));
        if a != b {
            if points.is_empty() {
                points.push(a);
            }
            points.push(b);
        }
        if exits {
            stroke(&mut points);
        }
    }
    stroke(&mut points);
    if let Some(drop) = path.last().copied().map(view).filter(|p| p[2] >= NEAR) {
        let b = screen(drop);
        c.ring(b, 8.0 * k, 5.0 * k, BLACK, 0.9);
        c.ring(b, 8.0 * k, 2.5 * k, cyan, 1.0);
    }
}

/// The names over the trucks (name-tags.js `update`): projected over each roof, white with a black edge, a second
/// line (the truck under the driver) in red.
fn name_tags(c: &mut Canvas, art: &HudArt, s: &HudState) {
    let mode = s.names_mode.min(3) as u8;
    // An extension's labels add their lines under the race's own (`extensionTruckLabels`), even with the names off.
    let ext_state = s.mode.and_then(|m| m.state.as_ref());
    if mode == omc_rules::names::NAMES_OFF && ext_state.is_none() {
        return;
    }
    let Some(font) = art.hud.as_deref() else { return };
    let (w, h) = c_size(c);
    let view = camera_space(&s.camera);
    let scale = name_tag_scale(h);
    let alpha = 1.0 - cm::name_transparency(s.settings.name_transparency);
    let saved = c.alpha;
    c.alpha *= alpha;
    for (i, truck) in s.trucks.iter().chain(s.ghosts.iter()).enumerate() {
        // The truck the cockpit sits in has no label.
        if i == s.watched && s.view == 0 && !s.flying {
            continue;
        }
        if truck.hidden {
            continue;
        }
        // A ghost is named like a competitor from the Names key, not by an extension's damage labels.
        let ext_here = if i < s.trucks.len() { ext_state } else { None };
        let base = |t: &HudTruck| match omc_rules::names::name_label(mode, Some((&t.truck_name, &t.driver)), &|_| t.truck_name.clone()) {
            Some(omc_rules::names::NameLabel::One(a)) => Some(vec![a]),
            Some(omc_rules::names::NameLabel::Two(a, b)) => Some(vec![a, b]),
            None => None,
        };
        let own = base(truck);
        // Combat's and Deathmatch's labels carry the hit points in colour (race-loader.js `COMBAT.labels`).
        let coloured = ext_here.filter(|st| omc_rules::extensions::uses_combat_damage(st.get("mode").and_then(serde_json::Value::as_str).unwrap_or(""))).map(|st| {
            omc_rules::extensions::combat_race::label_pieces(st, s.trucks.len(), &|k| s.trucks.get(k).and_then(base)).into_iter().nth(i).flatten()
        });
        let lines: Vec<String> = match ext_here {
            Some(st) => {
                let drivers: Vec<String> = s.trucks.iter().map(|t| t.driver.clone()).collect();
                let labels = omc_rules::extensions::race_loader::extension_truck_labels(Some(st), &drivers, &|k| s.trucks.get(k).and_then(base));
                match labels.into_iter().nth(i).flatten() {
                    Some(l) => l,
                    None => continue,
                }
            }
            None => match own {
                Some(l) => l,
                None => continue,
            },
        };
        // An extension's colour owns every line (`extensionTruckMarks`, name-tag-style.js `nameTagLineColour`);
        // otherwise the driver in white and the truck under it in red (`NAME_COLOURS`).
        // With Wheels damage every name shown carries its truck's damage left, coloured as on the board (race.js
        // `truckLabels`); not in a mode that fights with Combat's damage.
        let mut lines = lines;
        let mut coloured = coloured;
        if let (None, Some(view)) = (&coloured, s.wheels.and_then(|w| w.get("trucks")).and_then(|t| t.get(i))) {
            use omc_rules::extensions::combat_race::{damage_colour, Piece};
            let p = omc_rules::extensions::loose_wheels::damage_percent(Some(view));
            let mut pieces: Vec<Vec<Piece>> = lines.iter().map(|l| vec![Piece { text: l.clone(), color: None }]).collect();
            if let Some(first) = pieces.first_mut() {
                first.push(Piece { text: " ".into(), color: None });
                first.push(Piece { text: format!("{p}%"), color: Some(damage_colour(f64::from(p) / 100.0)) });
                lines[0] = format!("{} {p}%", lines[0]);
            }
            coloured = Some(Some(pieces));
        }
        let mark = s.mode.and_then(|m| m.marks.get(i).copied().flatten());
        let [x, y, depth] = view([truck.pos[0], truck.pos[1] + TAG_ABOVE_FT, truck.pos[2]]);
        if depth < 0.5 {
            continue;
        }
        let (nx, ny) = (x / depth * h / w, y / depth);
        if nx.abs() > 1.1 || ny.abs() > 1.1 {
            continue;
        }
        let line_h = (font.line_height as f64 + 2.0) * scale;
        let tw = lines.iter().map(|l| Canvas::width(font, l, scale)).fold(1.0, f64::max).ceil() + 2.0 * scale;
        let th = lines.len() as f64 * line_h + 2.0 * scale;
        let x = ((nx * 0.5 + 0.5) * w - tw / 2.0).round();
        let y = ((-ny * 0.5 + 0.5) * h - th).round();
        for (k, line) in lines.iter().enumerate() {
            let lx = x + ((tw - Canvas::width(font, line, scale)) / 2.0).round();
            let ly = y + scale + k as f64 * line_h;
            for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                c.text(font, line, lx + dx * scale, ly + dy * scale, BLACK, scale);
            }
            let color = match mark {
                Some(m) => m,
                None if k == 0 => [255, 255, 255],
                None => [0xe8, 0x23, 0x1c],
            };
            // A line of coloured pieces: each in its own colour, the rest in the line's.
            match coloured.as_ref().and_then(|l| l.as_ref()).and_then(|l| l.get(k)) {
                Some(pieces) => {
                    let mut px = lx;
                    for p in pieces {
                        let col = p.color.and_then(hex_rgb).unwrap_or(color);
                        c.text(font, &p.text, px, ly, col, scale);
                        px += Canvas::width(font, &p.text, scale);
                    }
                }
                None => {
                    c.text(font, line, lx, ly, color, scale);
                }
            }
        }
    }
    c.alpha = saved;
}

/// `#rrggbb` as a colour.
fn hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#').filter(|h| h.len() == 6)?;
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// The drag race's Christmas tree (ui/drag-tree.js, `.drag-tree` in styles/screens.css): seven lamps a lane, the
/// labels between, the player's lane marked, and under it the timing slip; at the top right, in points.
fn drag_tree(c: &mut Canvas, d: &omc_sim::session::DragView, s: &HudState) {
    const COLOURS: [Rgb; 7] = [[0xf4, 0xf0, 0xc8], [0xf4, 0xf0, 0xc8], [0xff, 0xb0, 0x20], [0xff, 0xb0, 0x20], [0xff, 0xb0, 0x20], [0x3c, 0xff, 0x50], [0xff, 0x30, 0x30]];
    const LABELS: [&str; 7] = ["Prestage", "Stage", "\\", "Get Set", "/", "Go", "Disqualify"];
    let Some(r) = s.race else { return };
    let mut by_lane = [0u32; 2];
    // Each lane's reaction, elapsed time and the word for a truck out of the pass.
    type Slip<'a> = Option<(Option<f64>, Option<f64>, Option<&'a str>)>;
    let mut slip: [Slip; 2] = [None, None];
    for (i, bits) in d.lamps.iter().enumerate() {
        let lane = d.lane.get(i).copied().unwrap_or(0).min(1);
        by_lane[lane] = *bits;
        if let Some(t) = r.trucks.get(i) {
            let et = (t.finished && t.dq.is_none() && !t.rerun).then_some(t.race_time);
            let out = if t.rerun { Some("RERUN") } else if t.dq.is_some() { Some("DQ") } else { None };
            slip[lane] = Some((t.reaction, et, out));
        }
    }
    let player_lane = s.player.and_then(|p| d.lane.get(p).copied());
    let k = s.ppp;
    let (w, _) = c_size(c);
    // The box: 120 points of grid in 6 x 8 padding and a 1 point border, 10 from the right and 8 from the top.
    let (bw, bh) = (138.0, 190.0);
    let (x0, y0) = (w / k - 10.0 - bw, 8.0);
    c.rect([x0 * k, y0 * k, bw * k, bh * k], [0x55, 0x55, 0x55], 1.0);
    c.rect([(x0 + 1.0) * k, (y0 + 1.0) * k, (bw - 2.0) * k, (bh - 2.0) * k], BLACK, 0.55);
    let (gx, gy) = (x0 + 9.0, y0 + 7.0);
    let mut texts: Vec<HudText> = Vec::new();
    let mut label = |t: &str, x: f64, y: f64, size: f32, color: [u8; 4]| texts.push(text(t, [x as f32, y as f32], size, color, Anchor::CentredAt));
    for side in 0..2 {
        if player_lane == Some(side) {
            label("YOU", gx + if side == 0 { 9.0 } else { 111.0 }, gy + 7.0, 10.0, WHITE);
        }
    }
    for (row, name) in LABELS.iter().enumerate() {
        let cy = gy + 14.0 + row as f64 * 18.0 + 9.0;
        for (side, cx) in [(0usize, 9.0), (1usize, 111.0)] {
            let lit = by_lane[side] & (1 << row) != 0;
            c.disc([(gx + cx) * k, cy * k], 7.5 * k, BLACK, 1.0);
            if lit {
                c.disc([(gx + cx) * k, cy * k], 10.0 * k, COLOURS[row], 0.25);
            }
            c.disc([(gx + cx) * k, cy * k], 6.5 * k, if lit { COLOURS[row] } else { [0x26, 0x26, 0x26] }, 1.0);
        }
        label(&(s.tr)(name), gx + 60.0, cy, 11.0, [0xcf, 0xcf, 0xcf, 255]);
    }
    let fmt = |v: Option<f64>, lane: usize| if slip[lane].is_none() { String::new() } else { v.map(|v| format!("{v:.3}")).unwrap_or_else(|| "-".into()) };
    for (n, (name, pick)) in [("R/T", 0usize), ("ET", 1usize)].into_iter().enumerate() {
        let cy = gy + 14.0 + 7.0 * 18.0 + 4.0 + n as f64 * 16.0 + 8.0;
        label(name, gx + 60.0, cy, 11.0, WHITE);
        for (lane, cx) in [(0usize, 23.5), (1usize, 96.5)] {
            let v = slip[lane].map(|(rt, et, out)| if pick == 0 { fmt(rt, lane) } else { out.map(str::to_string).unwrap_or_else(|| fmt(et, lane)) }).unwrap_or_default();
            label(&v, gx + cx, cy, 11.0, WHITE);
        }
    }
    c.hud.texts.extend(texts);
}

/// The loading board over the view while the race's end is worked out (ui/loading-board.js, race.js `finish`): the
/// loading screen fitted in the view, MTM2's bar with the message, "Race : " and "Skill : " over it, in FNT1 at the
/// timing board's whole-number scale.
fn loading_board(c: &mut Canvas, art: &HudArt, count: u32, message: &str, race_skill: (&str, &str), s: f64) {
    use omc_rules::loading_bar as lb;
    let (w, h) = c_size(c);
    c.rect([0.0, 0.0, w, h], BLACK, 1.0);
    let (aw, ah) = art.loading.as_ref().map(|i| (i.width as f64, i.height as f64)).unwrap_or((640.0, 480.0));
    let k = (w / aw).min(h / ah);
    let (rw, rh) = ((aw * k).round(), (ah * k).round());
    let (ox, oy) = (((w - rw) / 2.0).round(), ((h - rh) / 2.0).round());
    if let Some(img) = &art.loading {
        c.image(img, [ox, oy, rw, rh]);
    }
    let x = |v: f64| ox + (v * rw / 640.0).round();
    let y = |v: f64| oy + (v * rh / 480.0).round();
    let [x0, y0, x1, y1] = lb::BOX.map(|v| v as f64);
    c.rect([x(x0), y(y0), x(x1 + 1.0) - x(x0), y(y1 + 1.0) - y(y0)], BLACK, 1.0);
    let (bx, by) = (x(lb::X as f64), y(lb::Y as f64));
    let (bw, bh) = (x((lb::X + lb::WIDTH) as f64) - bx, y((lb::Y + lb::HEIGHT) as f64) - by);
    let fill = lb::bar_fill(count as i64, lb::FINISH_STEPS) as f64;
    c.rect([bx, by, x(lb::X as f64 + fill) - bx, bh], [0x5c, 0x5c, 0x5c], 1.0);
    let Some(font) = art.hud.as_deref() else { return };
    let line_h = font.line_height as f64 * s;
    let write = |c: &mut Canvas, t: &str, tx: f64, ty: f64| {
        c.text(font, t, tx + s, ty + s, BLACK, s);
        c.text(font, t, tx, ty, HUD_GREY, s);
    };
    write(c, message, bx + ((bw - Canvas::width(font, message, s)) / 2.0).round(), by + ((bh - line_h) / 2.0).round());
    if !race_skill.0.is_empty() {
        write(c, race_skill.0, bx, by - line_h);
    }
    if !race_skill.1.is_empty() {
        write(c, race_skill.1, bx + bw - Canvas::width(font, race_skill.1, s).round(), by - line_h);
    }
}

/// The results at the end of a race without the menus (the app's own panel).
fn results(hud: &mut Hud, r: &RaceView, names: &[String]) {
    let mut rows: Vec<(usize, &omc_sim::session::RaceViewTruck)> = r.trucks.iter().enumerate().collect();
    rows.sort_by_key(|(_, t)| t.place);
    let h = 60.0 + rows.len() as f32 * 26.0;
    hud.panels.push(HudPanel { rect: [60.0, 90.0, 560.0, h], color: [0, 0, 0, 170] });
    hud.texts.push(text("Results", [80.0, 100.0], 26.0, YELLOW, Anchor::TopLeft));
    for (k, (i, t)) in rows.iter().enumerate() {
        let name = names.get(*i).cloned().unwrap_or_else(|| format!("Truck {}", i + 1));
        let time = if t.finished { format_race_time(t.race_time) } else { "DNF".to_string() };
        let best = if t.best > 0.0 { format_race_time(t.best) } else { "-".to_string() };
        let colour = if *i == 0 { YELLOW } else { WHITE };
        hud.texts.push(text(format!("{:>2}. {:<14} {:>10}   best {:>9}", t.place, name, time, best), [80.0, 140.0 + k as f32 * 26.0], 18.0, colour, Anchor::TopLeft));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dashboard_cycle_respects_the_rendered_cockpit_not_the_art_pack() {
        use super::overlay_gauges_visible;
        // FreePack: a real 3D cab, without 2D artwork. Stock MTM2 has both.
        for has_2d in [false, true] {
            for dashboard in [false, true] {
                assert!(!overlay_gauges_visible(false, true, true, 0, has_2d, dashboard));
                assert!(overlay_gauges_visible(false, false, true, 1, has_2d, dashboard));
                assert!(!overlay_gauges_visible(false, false, true, 2, has_2d, dashboard));
            }
        }
        // A 2D-only cockpit or a truck without any dashboard keeps its fallback.
        assert!(!overlay_gauges_visible(false, false, true, 0, true, true));
        assert!(overlay_gauges_visible(false, false, true, 0, false, false));
        // A chase camera still obeys the dashboard setting; free cameras have no gauges.
        for mode in 0..3 {
            assert!(overlay_gauges_visible(false, false, false, mode, false, true));
            assert!(!overlay_gauges_visible(false, false, false, mode, false, false));
            assert!(!overlay_gauges_visible(true, false, false, mode, false, true));
        }
        // A VR cab can be rendered independently of the desktop camera's view index.
        assert!(!overlay_gauges_visible(false, true, false, 0, false, true));
    }

    #[test]
    fn helipath_projects_the_drop_and_clips_behind_the_camera() {
        use super::*;
        use omc_render::HudShape;
        let cam = CameraInput { position: [0.0; 3], forward: [0.0, 0.0, 1.0], up: [0.0, 1.0, 0.0], fov_deg: 90.0 };
        let draw = |from, to| {
            let mut hud = Hud::default();
            heli_path(&mut hud, [800.0, 600.0], &cam, &[from, to]);
            hud.shapes
        };
        let truck = [0.0, 0.0, 10.0];
        let behind = [2.0, 0.0, -5.0];
        let shapes = draw(truck, [5.0, -2.0, 10.0]);
        assert!(matches!(shapes[0], HudShape::Line { a: [400.0, 300.0], b: [550.0, 360.0], .. }));
        assert!(matches!(shapes[3], HudShape::Ring { centre: [550.0, 360.0], .. }));
        assert_eq!(draw(truck, behind).len(), 2);
        assert_eq!(draw(behind, truck).len(), 4);
        assert!(draw(behind, behind).is_empty());

        let mut hud = Hud::default();
        let path = [truck, [0.0, 2.0, 10.0], [5.0, 2.0, 10.0], [5.0, -2.0, 10.0]];
        heli_path(&mut hud, [800.0, 600.0], &cam, &path);
        assert_eq!(hud.shapes.len(), 4);
        assert!(matches!(&hud.shapes[1], HudShape::Path { points, .. } if points.len() == 4));
        assert!(matches!(hud.shapes[3], HudShape::Ring { centre: [550.0, 360.0], .. }));
    }

    #[test]
    fn race_time() {
        assert_eq!(super::format_race_time(83.456), "1:23.45");
        assert_eq!(super::format_race_time(5.0), "0:05.00");
    }

    #[test]
    fn transfer_case_names() {
        let names: Vec<&str> = (0..4).map(super::drive_mode_name).collect();
        assert_eq!(names, ["2WD", "4WD High", "4WD Low", ""]);
        assert_eq!(super::drive_mode_name(-1), "");
    }
}
