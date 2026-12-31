//! About, ported from OpenMTM2 `src/ui/screens/about.js` on the original About screen's layout (MONSTER_EXE_ANALYSIS.md
//! 1): the project's and the product's names with the version and build at the top, the text box with the product's line
//! and the original game's credit lines (`UI\LEGAL.TXT`), and the credits box rolling OpenMTM2's credits, then the
//! game's own `CREDLIST.BMP`. When the roll is over the screen leaves by itself, as Continue does. The roll's text is
//! in Arial at about.js `fontOf`'s sizes, the boxes' at screens.css `.stage-panel-aboutInfo` (12 px) and
//! `.stage-panel-aboutText` (11 px).

use super::Screen;
use crate::bitmap::context::MenuContext;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, Align, FontKind, Ui};
use omc_rules::about::{
    credit_with_name, credits_done, credits_offset, is_content_credit, openmtm2_credits, original_legal_lines, CreditKind, CREDITS_BOX, GAME_CREDITS_HEADING,
};

const STRIP_WIDTH: f32 = 237.0;

/// about.js `fontOf`: bold 24 px titles, bold 15 px headings, 14 px sentences and 15 px names, in Arial.
fn font_of(k: CreditKind) -> FontKind {
    match k {
        CreditKind::Title => FontKind::ArialPx(24, true),
        CreditKind::Heading => FontKind::ArialPx(15, true),
        CreditKind::Text => FontKind::ArialPx(14, false),
        _ => FontKind::ArialPx(15, false),
    }
}

fn line_height(k: CreditKind) -> f32 {
    match k {
        CreditKind::Title => 30.0,
        CreditKind::Heading => 22.0,
        CreditKind::Name => 19.0,
        CreditKind::Text => 18.0,
        CreditKind::Gap => 14.0,
    }
}

/// What the About screen writes: the two lines at the top (the project, then the product with its version and build), and
/// the text box's paragraphs.
struct AboutText {
    title: [String; 2],
    text: Vec<String>,
}

/// about.js `aboutText(t, ...)`: in the table in force, with the product's own name.
fn translated_about(ctx: &MenuContext, legal_raw: Option<&str>) -> AboutText {
    let (product, version) = ctx.product;
    let legal = original_legal_lines(legal_raw);
    // The version is in the lines above; the text does not say it again (OMC, user 2026-12-14).
    let mut text = vec![ctx.t("<<1>> is an open-source reimplementation of Monster Truck Madness 2 that plays from your own copy of the game. Apache License 2.0.", &[product])];
    if !legal.is_empty() {
        text.push(String::new());
        text.push(ctx.tr("Original game"));
        text.extend(legal);
    }
    AboutText { title: [ctx.tr("OpenMTM2 project"), ctx.t("<<1>> <<2>> build <<3>>", &[product, &format!("v{version}"), ctx.build])], text }
}

pub struct About {
    opened: f64,
    backdrop: &'static str,
    legal: Option<String>,
}

impl About {
    pub fn new(ctx: &mut MenuContext) -> About {
        // The retail UI.POD has ABOUT.BMP; Community Patch 3's has ABOUT480.BMP in its place.
        let backdrop = if ctx.art.ui_image("ABOUT").is_some() || ctx.art.ui_image("ABOUT480").is_none() { "ABOUT" } else { "ABOUT480" };
        About { opened: ctx.now_ms, backdrop, legal: ctx.art.ui_text("LEGAL") }
    }
}

impl Screen for About {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "About", backdrop: Some(self.backdrop), bar: Bar::About, ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let about = translated_about(ctx, self.legal.as_deref());
        let (info, text) = if out.art { ([400.0, 10.0, 200.0, 72.0], [10.0, 205.0, 355.0, 260.0]) } else { ([24.0, 64.0, 340.0, 40.0], [24.0, 110.0, 340.0, 280.0]) };
        if !out.art {
            ui.panel(text);
        }
        // `.about-title-line`: bold 13 px, 1.35 apart, with no panel under them.
        for (i, line) in about.title.iter().enumerate() {
            let y = info[1] + 2.0 + i as f32 * 17.55;
            ui.text_in(FontKind::Bold, [info[0] + 8.0, y, info[2] - 16.0, ui.line_height(FontKind::Bold)], line, colors::WHITE, Align::Left);
        }
        // `.stage-panel` padding (6 px, 8 px), `.about-line` 1.35 apart, `.about-gap` 0.7 em.
        let mut y = text[1] + 7.0;
        for line in &about.text {
            if line.is_empty() {
                y += 8.0;
                continue;
            }
            let room = text[1] + text[3] - y;
            if room <= 0.0 {
                break;
            }
            y += ui.paragraph(FontKind::Small, [text[0] + 9.0, y, text[2] - 18.0, room], line, colors::WHITE);
        }
        // The roll: OpenMTM2's credits, a heading, then the game's strip.
        let (bx, by, bh) = (CREDITS_BOX.0 as f32, CREDITS_BOX.1 as f32, CREDITS_BOX.2 as f32);
        let boxr = [bx, by, STRIP_WIDTH, bh];
        ui.fill(boxr, [0, 0, 0, 255]);
        let strip = ctx.art.ui_image("CREDLIST");
        // The tags are translated, the names are not (about.js `openmtm2Credits(t)`).
        let mut lines: Vec<(String, CreditKind)> = openmtm2_credits()
            .into_iter()
            .map(|(t, k)| {
                let text = if let Some((tag, name)) = credit_with_name(&t) {
                    ctx.t(tag, &[name])
                } else if matches!(k, CreditKind::Text | CreditKind::Heading) && !is_content_credit(&t) {
                    ctx.tr(&t)
                } else {
                    t
                };
                (text, k)
            })
            .collect();
        if strip.is_some() {
            lines.extend([(String::new(), CreditKind::Gap), (String::new(), CreditKind::Gap), (ctx.tr(GAME_CREDITS_HEADING), CreditKind::Heading), (String::new(), CreditKind::Gap)]);
        }
        let mut wrapped = Vec::new();
        for (t, k) in lines {
            if k == CreditKind::Text {
                wrapped.extend(ui.wrap(font_of(k), &t, STRIP_WIDTH - 8.0).into_iter().map(|l| (l, k)));
                continue;
            }
            wrapped.push((t, k));
        }
        let text_height: f32 = bh + wrapped.iter().map(|(_, k)| line_height(*k)).sum::<f32>();
        let roll_height = text_height + strip.as_ref().map(|s| s.height as f32).unwrap_or(0.0);
        let offset = credits_offset(ctx.now_ms - self.opened);
        if credits_done(offset, roll_height as f64) {
            return Nav::Back;
        }
        let mut y = by + bh - offset.floor() as f32;
        for (t, k) in &wrapped {
            let h = line_height(*k);
            if !t.is_empty() && y + h > by && y < by + bh {
                let font = font_of(*k);
                let color = if matches!(k, CreditKind::Title | CreditKind::Heading) { colors::WHITE } else { [0xf8, 0xc0, 0x18, 255] };
                let w = ui.text_width(font, t);
                let x = if *k == CreditKind::Name { bx + 4.0 } else { bx + (STRIP_WIDTH - w) / 2.0 };
                ui.text_clipped(font, x.round(), (y + 2.0).round(), t, color, Some(boxr));
            }
            y += h;
        }
        if let Some(s) = strip {
            // The visible part of the strip.
            let top = (by - y).max(0.0);
            let bottom = (by + bh - y).min(s.height as f32);
            if bottom > top {
                ui.image(&s, [0.0, top, s.width as f32, bottom - top], [bx, y + top, s.width as f32, bottom - top], false);
            }
        }
        Nav::Stay
    }
}
