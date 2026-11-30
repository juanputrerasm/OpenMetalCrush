//! The race's loading screen, ported from OpenMTM2 `src/ui/loading-board.js`: the art (`ART\DATA480.RAW`, KOTH for a
//! Summit Rumble) fitted in the view, MTM2's loading bar on it with its message, "Race : " and "Skill : " over it in
//! FNT1, and the port's own lines at the top left saying what the race is (`game/loading-bar.js` `raceInfoLines`).
//! Here the board is drawn on the stage, so its text takes the stage's scale rather than the HUD's whole-number one.

use crate::bitmap::draw::Image;
use crate::bitmap::ui::{FontKind, Ui};
use omc_rules::loading_bar::{bar_fill, BOX, HEIGHT, WIDTH, X, Y};

/// The bar's colours. The game's are entries 4 and 7 of the palette it has then, which was not traced.
const BAR_FILL: [u8; 4] = [0x5c, 0x5c, 0x5c, 255];
const TEXT: [u8; 4] = [0xcf, 0xcf, 0xcf, 255];

/// What the board shows.
#[derive(Debug, Clone, Default)]
pub struct Board {
    pub info: Vec<String>,
    pub race: String,
    pub skill: String,
    /// The bar: `(count, steps)`, or `None` before it is begun.
    pub bar: Option<(i64, u32)>,
    pub message: String,
}

fn write(ui: &mut Ui, x: f32, y: f32, text: &str) {
    ui.text_clipped(FontKind::Hud, x + 1.0, y + 1.0, text, [0, 0, 0, 255], None);
    ui.text_clipped(FontKind::Hud, x, y, text, TEXT, None);
}

/// Draws the board over the whole stage.
pub fn draw(ui: &mut Ui, art: Option<&Image>, b: &Board) {
    ui.fill([-2000.0, -2000.0, 5000.0, 5000.0], [0, 0, 0, 255]);
    if let Some(a) = art {
        // A 640 x 400 or 320 x 200 picture is stretched to the stage's 640 x 480 terms, as the bar is placed on them.
        ui.picture(a, [0.0, 0.0, 640.0, 480.0]);
    }
    let lh = ui.line_height(FontKind::Hud);
    for (i, line) in b.info.iter().enumerate() {
        write(ui, 3.0, 16.0 + i as f32 * (lh + 1.0), line);
    }
    let Some((count, steps)) = b.bar else { return };
    let [x0, y0, x1, y1] = BOX.map(|v| v as f32);
    ui.fill([x0, y0, x1 + 1.0 - x0, y1 + 1.0 - y0], [0, 0, 0, 255]);
    let (bx, by, bw, bh) = (X as f32, Y as f32, WIDTH as f32, HEIGHT as f32);
    ui.fill([bx, by, bar_fill(count, steps) as f32, bh], BAR_FILL);
    if !b.message.is_empty() {
        let w = ui.text_width(FontKind::Hud, &b.message);
        write(ui, (bx + (bw - w) / 2.0).round(), (by + (bh - lh) / 2.0).round(), &b.message);
    }
    if !b.race.is_empty() {
        write(ui, bx, by - lh, &b.race);
    }
    if !b.skill.is_empty() {
        let w = ui.text_width(FontKind::Hud, &b.skill);
        write(ui, bx + bw - w.round(), by - lh, &b.skill);
    }
}
