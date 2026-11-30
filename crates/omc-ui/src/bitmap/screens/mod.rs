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
        Route::Start => Box::new(start::Start),
        Route::Drivers => Box::new(drivers::Drivers::new(ctx)),
        Route::Races => Box::new(races::Races::new(ctx)),
        Route::Garage => Box::new(garage::Garage::new(ctx)),
        Route::Results => Box::new(results::Results::new(ctx)),
        Route::Hall => Box::new(hall::Hall::new(ctx)),
        Route::About => Box::new(about::About::new(ctx)),
        Route::Manual { topic } => Box::new(manual::Manual::new(topic.as_deref())),
        Route::Tournament => Box::new(tournament::TournamentScreen::new(ctx)),
        Route::DragEvent => Box::new(drag_event::DragEventScreen::new(ctx)),
        Route::NetConnect => Box::new(net_connect::NetConnect::new(ctx)),
        Route::Rooms { invite } => Box::new(rooms::Rooms::new(ctx, invite.clone())),
        Route::Multiplayer => Box::new(multiplayer::Multiplayer::new(ctx)),
    }
}
