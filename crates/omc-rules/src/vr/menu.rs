//! A menu shown on a 3D board in the headset, ported from OpenMTM2 `src/game/vr/menu.js`
//! (docs/VR.md, "Menus"). Pure: the renderer draws the board and feeds pointer/stick events here.

/// One row of a VR menu board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VrMenuItem {
    /// Stable identifier read by the app when the item is chosen or stepped.
    pub id: String,
    pub label: String,
    pub value: String,
    /// Whether left/right stepping (`< value >`) is active on this item.
    pub stepped: bool,
    pub disabled: bool,
}

impl VrMenuItem {
    pub fn action(id: impl Into<String>, label: impl Into<String>) -> Self {
        VrMenuItem { id: id.into(), label: label.into(), value: String::new(), stepped: false, disabled: false }
    }

    pub fn stepped(id: impl Into<String>, label: impl Into<String>, value: impl Into<String>) -> Self {
        VrMenuItem { id: id.into(), label: label.into(), value: value.into(), stepped: true, disabled: false }
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn usable(&self) -> bool {
        !self.disabled
    }
}

/// One row of a table shown above the menu items (such as Winner's Circle results).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VrTableRow {
    pub cells: Vec<String>,
    pub highlight: bool,
}

/// Result of pressing a button on a `VrMenu`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VrMenuEvent {
    Action(String),
    Change(String, i32),
    Back,
}

/// Pure menu board state (`createMenu`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VrMenu {
    pub title: String,
    pub lines: Vec<String>,
    pub table: Vec<VrTableRow>,
    pub items: Vec<VrMenuItem>,
    pub index: Option<usize>,
    pub can_back: bool,
}

impl VrMenu {
    pub fn new(title: impl Into<String>, items: Vec<VrMenuItem>, can_back: bool) -> Self {
        let index = items.iter().position(VrMenuItem::usable);
        VrMenu { title: title.into(), lines: Vec::new(), table: Vec::new(), items, index, can_back }
    }

    pub fn with_lines(mut self, lines: Vec<String>) -> Self {
        self.lines = lines;
        self
    }

    pub fn with_table(mut self, table: Vec<VrTableRow>) -> Self {
        self.table = table;
        self
    }

    /// Highlight the next usable item up (-1) or down (+1), wrapping (`move`).
    pub fn move_by(&mut self, dir: i32) {
        let Some(cur) = self.index else { return };
        let n = self.items.len();
        if n == 0 {
            return;
        }
        for step in 1..=n {
            let i = (cur as isize + dir as isize * step as isize).rem_euclid(n as isize) as usize;
            if self.items[i].usable() {
                self.index = Some(i);
                return;
            }
        }
    }

    /// Highlight item `i` (a controller beam hovering over it). Returns whether it is usable.
    pub fn hover(&mut self, i: usize) -> bool {
        if self.items.get(i).is_some_and(VrMenuItem::usable) {
            self.index = Some(i);
            true
        } else {
            false
        }
    }

    /// Step the highlighted item's value (`change`).
    pub fn change(&self, dir: i32) -> Option<VrMenuEvent> {
        let item = self.items.get(self.index?)?;
        if !item.usable() || !item.stepped {
            return None;
        }
        Some(VrMenuEvent::Change(item.id.clone(), if dir < 0 { -1 } else { 1 }))
    }

    /// Choose the highlighted item (`select`), with optional `side` (-1 left half of value, +1 right).
    pub fn select(&self, side: i32) -> Option<VrMenuEvent> {
        let item = self.items.get(self.index?)?;
        if !item.usable() {
            return None;
        }
        if item.stepped {
            Some(VrMenuEvent::Change(item.id.clone(), if side < 0 { -1 } else { 1 }))
        } else {
            Some(VrMenuEvent::Action(item.id.clone()))
        }
    }

    /// Back out of the menu (`back`).
    pub fn back(&self) -> Option<VrMenuEvent> {
        self.can_back.then_some(VrMenuEvent::Back)
    }
}

/// The next index in `0..len` after `current` in `dir`, wrapping (`cycle`).
pub fn cycle_index(len: usize, current: usize, dir: i32) -> usize {
    if len == 0 {
        return 0;
    }
    (current as isize + dir as isize).rem_euclid(len as isize) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_disabled_items_and_wraps() {
        let mut m = VrMenu::new(
            "Pause",
            vec![
                VrMenuItem::action("resume", "Resume"),
                VrMenuItem::action("dead", "Dead").with_disabled(true),
                VrMenuItem::stepped("view", "View", "Cab"),
            ],
            true,
        );
        assert_eq!(m.index, Some(0));
        m.move_by(1);
        assert_eq!(m.index, Some(2));
        assert_eq!(m.change(-1), Some(VrMenuEvent::Change("view".into(), -1)));
        assert_eq!(m.select(-1), Some(VrMenuEvent::Change("view".into(), -1)));
        m.move_by(1);
        assert_eq!(m.index, Some(0));
        assert_eq!(m.select(1), Some(VrMenuEvent::Action("resume".into())));
        assert_eq!(m.back(), Some(VrMenuEvent::Back));
    }
}
