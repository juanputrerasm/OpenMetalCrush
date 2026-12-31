//! The menu screens, each ported from its OpenMTM2 `src/ui/screens/*.js`.

use super::context::MenuContext;
use super::menus::{Nav, Route};
use super::ui::Ui;

pub mod about;
pub mod drag_event;
pub mod drag_field;
pub mod drivers;
pub mod garage;
pub mod hall;
pub mod loading;
pub mod manual;
pub mod multiplayer;
pub mod net_kit;
pub mod net_connect;
pub mod net_weekend;
pub mod opponents;
pub mod races;
pub mod results;
pub mod rooms;
pub mod start;
pub mod tournament;

/// A screen: drawn and run once a frame.
pub trait Screen {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav;

    /// B or Escape: true when the screen took it (a dialog closed), else the menus go back.
    fn back(&mut self, _ctx: &mut MenuContext) -> bool {
        false
    }
}

/// The screen for a route, made afresh (`router._show`).
pub fn make(route: &Route, ctx: &mut MenuContext) -> Box<dyn Screen> {
    match route {
        Route::Start => Box::new(start::Start::default()),
        Route::Drivers => Box::new(drivers::Drivers::new(ctx)),
        Route::Races => Box::new(races::Races::new(ctx)),
        Route::Garage => Box::new(garage::Garage::new(ctx)),
        Route::Results => Box::new(results::Results::new(ctx)),
        Route::Hall { track, selected } => Box::new(hall::Hall::new(ctx, track.as_deref(), *selected)),
        Route::About => Box::new(about::About::new(ctx)),
        Route::Manual { topic } => Box::new(manual::Manual::new(topic.as_deref())),
        Route::Tournament => Box::new(tournament::TournamentScreen::new(ctx)),
        Route::DragEvent => Box::new(drag_event::DragEventScreen::new(ctx)),
        Route::NetConnect => Box::new(net_connect::NetConnect::new(ctx)),
        Route::Rooms { invite } => Box::new(rooms::Rooms::new(ctx, invite.clone())),
        Route::Multiplayer => Box::new(multiplayer::Multiplayer::new(ctx)),
        Route::NetWeekend => Box::new(net_weekend::NetWeekendScreen::new(ctx)),
    }
}

#[cfg(test)]
mod tests {
    use super::net_kit::test_support::Harness;
    use super::*;
    use crate::bitmap::net::NetView;

    /// The words a screen writes in a frame, under the table in force.
    fn words(h: &mut Harness, route: &Route) -> Vec<String> {
        let net = NetView::default();
        let (mut screen, _) = h.with(&net, |ctx| make(route, ctx));
        h.frame(screen.as_mut(), &net, None, "", Vec::new());
        std::mem::take(&mut h.texts)
    }

    #[test]
    fn the_menu_screens_write_spanish_under_es() {
        let mut h = Harness::new();
        h.strings = omc_rules::strings::load_strings("es", Vec::new());
        // A sample of screens and what each must say: the frame's bar and corner, and the screen's own words.
        let cases: [(Route, &[&str]); 5] = [
            (Route::Start, &["Registro de conductor", "Manual Monster", "Opciones"]),
            (Route::Races, &["Carreras", "Garaje", "Multijugador"]),
            (Route::Hall { track: None, selected: None }, &["SALÓN DE LA FAMA", "Continuar"]),
            (Route::About, &["Continuar"]),
            (Route::Manual { topic: None }, &["Volver"]),
        ];
        for (route, want) in cases {
            let said = words(&mut h, &route);
            for w in want {
                assert!(said.iter().any(|t| t.contains(w)), "{route:?}: {w} not in {said:?}");
            }
            for english in ["Driver Check-in", "Options", "Continue", "Monster Manual"] {
                assert!(!said.iter().any(|t| t == english), "{route:?} still says {english}");
            }
        }
    }

    #[test]
    fn a_language_change_shows_on_the_next_frame() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut screen, _) = h.with(&net, |ctx| make(&Route::Start, ctx));
        h.frame(screen.as_mut(), &net, None, "", Vec::new());
        assert!(h.texts.iter().any(|t| t == "Driver Check-in"));
        // The same screen, the table changed between frames (Options' Language put to use): no restart, no new screen.
        h.strings = omc_rules::strings::load_strings("es", Vec::new());
        h.frame(screen.as_mut(), &net, None, "", Vec::new());
        assert!(h.texts.iter().any(|t| t == "Registro de conductor"), "{:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Driver Check-in"));
    }
}
