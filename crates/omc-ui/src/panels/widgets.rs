//! The rows the panels are built of, as OpenMTM2's `ui/options-panel.js` builds its own (`row`, `toggle`, `choose`,
//! `slider`): every option one row, its name on the left, its control on the right, its hint on hover.

use egui::{Align, Layout, Response, Ui};
use omc_rules::strings::Strings;

/// The label column's width, points.
const LABEL_W: f32 = 230.0;
/// A row's height, points.
const ROW_H: f32 = 22.0;

/// The panels' words through the message table (`t`).
pub struct Tr<'a>(pub &'a Strings);

impl Tr<'_> {
    pub fn s(&self, tag: &str) -> String {
        self.0.tr(tag)
    }

    pub fn a(&self, tag: &str, args: &[&str]) -> String {
        self.0.t(tag, args)
    }
}

/// The width an Options page needs for two columns: OpenMTM2's `.opt-page` grid, `repeat(auto-fill, minmax(330px,
/// 1fr))` with an 18 px gap.
const TWO_COLUMNS_W: f32 = 2.0 * 330.0 + 18.0;
/// The gap between the columns and between the rows (`gap: 6px 18px`).
const COLUMN_GAP: f32 = 18.0;
/// An Options row's height (`.opt-row`'s 36 px, less egui's row spacing).
const CELL_H: f32 = 30.0;
/// Compact controls rows keep the normal font and fit more bindings on screen.
const KEYS_CELL_H: f32 = 24.0;

/// Lays the rows `row` adds to `ui` from here on out as OpenMTM2's Options pages do (styles/screens.css `.opt-page`):
/// each option a framed cell, two to a line when the page is wide enough, one when it is not. Anything else added
/// between the rows (a heading, a note, a button) takes the whole width, as `grid-column: 1 / -1` does there.
pub fn option_columns<R>(ui: &mut Ui, compact: bool, page: impl FnOnce(&mut Ui) -> R) -> R {
    let two = ui.available_width() >= TWO_COLUMNS_W;
    let height = if compact { KEYS_CELL_H } else { CELL_H };
    let spacing_y = ui.spacing().item_spacing.y;
    if compact {
        ui.spacing_mut().item_spacing.y = spacing_y.min(2.0);
    }
    // The page's own `Ui` (not its children, which share its scope): `unique_id`, held for this pass only.
    let (columns, right) = (ui.unique_id().with("omc-columns"), ui.unique_id().with("omc-column-right"));
    ui.data_mut(|d| d.insert_temp(columns, (if two { 2u8 } else { 1u8 }, height)));
    let r = page(ui);
    ui.data_mut(|d| {
        d.remove::<(u8, f32)>(columns);
        d.remove::<(f32, egui::Rect)>(right);
    });
    if compact {
        ui.spacing_mut().item_spacing.y = spacing_y;
    }
    r
}

/// One option: the name, then whatever `add` puts on the right. The hint shows on hovering the row (the `title` of
/// options-panel.js `row`).
pub fn row<R>(ui: &mut Ui, label: &str, hint: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> R {
    row_aligned(ui, label, hint, false, add)
}

fn row_aligned<R>(ui: &mut Ui, label: &str, hint: Option<&str>, aligned: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let key = ui.unique_id().with("omc-columns");
    let columns = ui.data(|d| d.get_temp::<(u8, f32)>(key));
    match columns {
        Some((n, height)) => option_cell(ui, n, height, label, hint, aligned, add),
        None => plain_row(ui, label, hint, add),
    }
}

/// A row outside the Options pages (Setup): the name in a fixed column, the control after it.
fn plain_row<R>(ui: &mut Ui, label: &str, hint: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let name = ui.allocate_ui_with_layout(egui::vec2(LABEL_W, ROW_H), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(LABEL_W);
            ui.add(egui::Label::new(label).truncate())
        });
        if let Some(h) = hint {
            name.inner.on_hover_text(h);
        }
        let r = ui.scope(add);
        if let Some(h) = hint {
            r.response.on_hover_text(h);
        }
        r.inner
    })
    .inner
}

/// An Options row (`.opt-row`): a framed cell, the name on the left (`.opt-label`, cut short with an ellipsis), the
/// control on the right (`.opt-control`, at least 96 px). With two columns a row goes beside the one before it when
/// nothing came between them.
fn option_cell<R>(ui: &mut Ui, columns: u8, height: f32, label: &str, hint: Option<&str>, aligned: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let right_key = ui.unique_id().with("omc-column-right");
    let top = ui.cursor().top();
    let right = ui.data_mut(|d| {
        let r = d.get_temp::<(f32, egui::Rect)>(right_key);
        d.remove::<(f32, egui::Rect)>(right_key);
        r
    }).filter(|(at, _)| (*at - top).abs() < 0.5).map(|(_, r)| r);
    let cell = match right {
        Some(r) => r,
        None => {
            let w = ui.available_width();
            let (line, _) = ui.allocate_exact_size(egui::vec2(w, height), egui::Sense::hover());
            if columns >= 2 {
                let half = (w - COLUMN_GAP) / 2.0;
                let left = egui::Rect::from_min_size(line.min, egui::vec2(half, height));
                let right = egui::Rect::from_min_size(egui::pos2(line.max.x - half, line.min.y), egui::vec2(half, height));
                let after = ui.cursor().top();
                ui.data_mut(|d| d.insert_temp(right_key, (after, right)));
                left
            } else {
                line
            }
        }
    };
    let visuals = ui.visuals();
    let (fill, stroke) = (visuals.faint_bg_color, visuals.widgets.noninteractive.bg_stroke);
    ui.painter().rect(cell, 6.0, fill, stroke, egui::StrokeKind::Inside);
    let back = ui.interact(cell, ui.unique_id().with(("omc-row", label, cell.min.x as i32)), egui::Sense::hover());
    if let Some(h) = hint {
        back.on_hover_text(h);
    }
    let inner = cell.shrink2(egui::vec2(10.0, 0.0));
    let clip = cell.intersect(ui.clip_rect());
    // The name takes what it needs, leaving the control at least its minimum (`minmax(96px, 1fr)` and the gap).
    // Lighting sliders share a responsive label column, regardless of label length.
    let label_end = if aligned { inner.min.x + (inner.width() - 150.0).clamp(0.0, 176.0) } else { (inner.max.x - 106.0).max(inner.min.x) };
    let label_max = egui::Rect::from_min_max(inner.min, egui::pos2(label_end, inner.max.y));
    let mut name = ui.new_child(egui::UiBuilder::new().max_rect(label_max).layout(Layout::left_to_right(Align::Center)));
    name.set_clip_rect(clip);
    let label_r = name.add(egui::Label::new(label).truncate());
    let label_right = if aligned { label_end } else { label_r.rect.right() };
    if let Some(h) = hint {
        label_r.on_hover_text(h);
    }
    let control = egui::Rect::from_min_max(egui::pos2((label_right + 10.0).min(inner.max.x), inner.min.y), inner.max);
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(control).layout(Layout::right_to_left(Align::Center)));
    c.set_clip_rect(clip);
    add(&mut c)
}

/// A switch. True when it changed.
pub fn toggle(ui: &mut Ui, label: &str, value: &mut bool, hint: Option<&str>) -> bool {
    row(ui, label, hint, |ui| ui.checkbox(value, "").changed())
}

/// A switch that may be greyed out (shown off while it is: the stored choice is kept).
pub fn toggle_enabled(ui: &mut Ui, label: &str, value: &mut bool, enabled: bool, hint: Option<&str>) -> bool {
    row(ui, label, hint, |ui| {
        if enabled {
            ui.checkbox(value, "").changed()
        } else {
            let mut off = false;
            ui.add_enabled(false, egui::Checkbox::new(&mut off, ""));
            false
        }
    })
}

/// A switch with a number beside it (`min..=max`), the number greyed out while the switch is off. True when either
/// changed.
pub fn toggle_number(ui: &mut Ui, label: &str, on: &mut bool, value: &mut u32, min: u32, max: u32, hint: Option<&str>) -> bool {
    row(ui, label, hint, |ui| {
        // A row's control is laid right to left: the number on the right, the switch before it.
        let mut add_number = |ui: &mut Ui, on: bool| ui.add_enabled(on, egui::DragValue::new(value).range(min..=max).speed(0.1)).changed();
        if ui.layout().prefer_right_to_left() {
            let number = add_number(ui, *on);
            ui.checkbox(on, "").changed() | number
        } else {
            let switch = ui.checkbox(on, "").changed();
            add_number(ui, *on) | switch
        }
    })
}

/// A list of choices. True when it changed.
pub fn choose<T: PartialEq + Copy>(ui: &mut Ui, id: &str, label: &str, value: &mut T, choices: &[(T, String)], hint: Option<&str>) -> bool {
    row(ui, label, hint, |ui| combo(ui, id, value, choices))
}

/// The list alone.
pub fn combo<T: PartialEq + Copy>(ui: &mut Ui, id: &str, value: &mut T, choices: &[(T, String)]) -> bool {
    let shown = choices.iter().find(|(v, _)| v == value).map(|(_, n)| n.clone()).unwrap_or_default();
    let mut changed = false;
    // 220 points, more for a longer choice, never past the row's control (`.opt-control select { width: 100% }`): a choice
    // with no room is cut short, not drawn over the row's name.
    let text = ui.painter().layout_no_wrap(shown.clone(), egui::TextStyle::Button.resolve(ui.style()), egui::Color32::WHITE).size().x;
    let spacing = ui.spacing();
    let wanted = (text + spacing.icon_width + spacing.icon_spacing + 2.0 * spacing.button_padding.x + 2.0).max(220.0);
    let width = ui.available_width().min(wanted).max(96.0);
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(width).truncate().show_ui(ui, |ui| {
        for (v, name) in choices {
            if ui.selectable_label(*v == *value, name.as_str()).clicked() && *v != *value {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

#[allow(clippy::too_many_arguments)] // the JS's `slider({ min, max, step, value, format, title })`
/// A slider over `min..=max` in `step`s, its figure written by `format`. True when it changed.
pub fn slider(ui: &mut Ui, label: &str, value: &mut f64, min: f64, max: f64, step: f64, format: &dyn Fn(f64) -> String, hint: Option<&str>) -> bool {
    slider_aligned(ui, label, value, min, max, step, format, hint, false)
}

#[allow(clippy::too_many_arguments)]
fn slider_aligned(ui: &mut Ui, label: &str, value: &mut f64, min: f64, max: f64, step: f64, format: &dyn Fn(f64) -> String, hint: Option<&str>, aligned: bool) -> bool {
    row_aligned(ui, label, hint, aligned, |ui| {
        // `.opt-slider`: the bar, then its figure (`.opt-value`, 58 px); a row's control is laid right to left.
        if ui.layout().prefer_right_to_left() {
            ui.add_sized([58.0, ui.available_height()], egui::Label::new(format(*value)).truncate());
            ui.spacing_mut().slider_width = (ui.available_width() - 8.0).max(60.0);
            ui.add(egui::Slider::new(value, min..=max).step_by(step).show_value(false)).changed()
        } else {
            let r = ui.add(egui::Slider::new(value, min..=max).step_by(step).show_value(false));
            ui.label(format(*value));
            r.changed()
        }
    })
}

/// A slider over whole numbers.
#[allow(clippy::too_many_arguments)]
pub fn slider_u32(ui: &mut Ui, label: &str, value: &mut u32, min: u32, max: u32, step: u32, format: &dyn Fn(u32) -> String, hint: Option<&str>) -> bool {
    let mut v = *value as f64;
    let changed = slider(ui, label, &mut v, min as f64, max as f64, step as f64, &|x| format(x.round() as u32), hint);
    if changed {
        *value = v.round() as u32;
    }
    changed
}

/// A whole-number slider sharing the page's fixed label column.
#[allow(clippy::too_many_arguments)]
pub fn aligned_slider_u32(ui: &mut Ui, label: &str, value: &mut u32, min: u32, max: u32, step: u32, format: &dyn Fn(u32) -> String, hint: Option<&str>) -> bool {
    let mut v = *value as f64;
    let changed = slider_aligned(ui, label, &mut v, min as f64, max as f64, step as f64, &|x| format(x.round() as u32), hint, true);
    if changed { *value = v.round() as u32; }
    changed
}

/// A heading inside a page.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.strong(text);
}

/// A note in the muted colour.
pub fn muted(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).weak()).wrap());
}

/// A button with a hint.
pub fn button(ui: &mut Ui, label: &str, hint: Option<&str>) -> Response {
    let r = ui.button(label);
    match hint {
        Some(h) => r.on_hover_text(h),
        None => r,
    }
}

/// `${Math.round(v * 100)}%`.
pub fn percent(v: f64) -> String {
    format!("{}%", (v * 100.0).round())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_slider_columns_keep_the_same_width_for_different_labels() {
        for width in [330.0, 500.0, 800.0, 1050.0] {
            let ctx = egui::Context::default();
            let mut bars = Vec::new();
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width + 20.0, 600.0))), ..Default::default() };
            let mut out = ctx.run_pass(input, |ctx| {
                egui::Area::new(egui::Id::unique("lighting-sliders")).show(ctx, |ui| {
                    ui.set_min_width(width);
                    ui.set_max_width(width);
                    option_columns(ui, false, |ui| {
                        for (label, value) in [("Night glow", "0%"), ("Roof light ray softness", "100%"), ("Roof light length", "3000%")] {
                            row_aligned(ui, label, None, true, |ui| {
                                ui.add_sized([58.0, ui.available_height()], egui::Label::new(value).truncate());
                                ui.spacing_mut().slider_width = (ui.available_width() - 8.0).max(60.0);
                                let mut v = 0.0;
                                bars.push(ui.add(egui::Slider::new(&mut v, 0.0..=100.0).show_value(false)).rect.width());
                            });
                        }
                    });
                });
            });
            out.textures_delta.clear();
            assert_eq!(bars.len(), 3);
            assert!(bars.iter().all(|w| (w - bars[0]).abs() < 0.5), "page {width}: {bars:?}");
        }
    }
}
