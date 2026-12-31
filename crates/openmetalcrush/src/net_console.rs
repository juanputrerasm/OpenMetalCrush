//! The in-game console in a network race, ported from OpenMTM2 `src/ui/net-console.js`. Only commands that act at once
//! are kept: one that starts the race again (overlap, backdrop, physics, truck, addbot...) would put this machine alone
//! in a new race while the others race on with its truck left behind, and one that changes the race itself (laps,
//! finish, weather, map) would make this machine's race differ from the others'.
//!
//! It adds the players' commands: `players` lists them, `mute` and `unmute` leave a player's chat out or put it back
//! (game/chat.js), `kick` removes a player (the host or room owner only), `say` chats.

use crate::net::Net;
use crate::panels::ConsoleCx;
use omc_net::game::GamePlayer;
use omc_rules::chat::{chat_settings, is_muted, set_muted};
use omc_ui::panels::console::{Command, Console};
use std::cell::RefCell;
use std::rc::Rc;

/// The race's own commands a network race keeps: none of them restarts the race or changes it for the others
/// (`NET_CONSOLE_COMMANDS`).
pub const NET_CONSOLE_COMMANDS: [&str; 12] = ["info", "bots", "music", "sound", "fps", "distance", "exit", "quit", "fly", "watch", "help", "clear"];

/// The players' commands this module registers.
pub const PLAYER_COMMANDS: [&str; 5] = ["players", "mute", "unmute", "kick", "say"];

/// `keepNetCommands`: `names` without those a network race cannot use.
pub fn kept(names: &[String]) -> Vec<String> {
    names.iter().filter(|n| NET_CONSOLE_COMMANDS.contains(&n.as_str())).cloned().collect()
}

/// The player `word` names among `players` (the others): its number in that list, or its name (exact, any case, else
/// the only one it starts) (`findPlayer`). An error is a tag with its argument.
pub fn find_player<'a>(players: &'a [GamePlayer], word: &str) -> Result<&'a GamePlayer, (&'static str, Option<String>)> {
    let w = word.trim();
    if w.is_empty() {
        return Err(("Name a player, or give their number in players.", None));
    }
    if w.chars().all(|c| c.is_ascii_digit()) {
        return w.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| players.get(i)).ok_or(("No player number <<1>>.", Some(w.to_string())));
    }
    let lower = w.to_lowercase();
    if let Some(p) = players.iter().find(|p| p.name.to_lowercase() == lower) {
        return Ok(p);
    }
    let starts: Vec<&GamePlayer> = players.iter().filter(|p| p.name.to_lowercase().starts_with(&lower)).collect();
    match starts.len() {
        1 => Ok(starts[0]),
        0 => Err(("No player is called <<1>>.", Some(w.to_string()))),
        _ => Err(("More than one player's name starts with <<1>>.", Some(w.to_string()))),
    }
}

fn say_tag(tag: &str, arg: Option<String>) -> String {
    match arg {
        Some(a) => tag.replace("<<1>>", &a),
        None => tag.to_string(),
    }
}

/// Everyone in the game, this player first, then the others in the session's order.
fn everyone(net: &Net) -> Vec<GamePlayer> {
    let list = net.game.as_ref().map(|g| g.session.state().players).unwrap_or_default();
    list.iter().filter(|p| p.local).chain(list.iter().filter(|p| !p.local)).cloned().collect()
}

fn others(net: &Net) -> Vec<GamePlayer> {
    everyone(net).into_iter().filter(|p| !p.local && !p.computer).collect()
}

fn pick(net: &Net, rest: &str) -> Result<GamePlayer, String> {
    let list = others(net);
    find_player(&list, rest).cloned().map_err(|(tag, arg)| say_tag(tag, arg))
}

/// A player's latency for `players` (race.js's `latency` option).
fn latency(p: &GamePlayer) -> String {
    match omc_net::legacy_session::latency_ms(p.local, p.latency) {
        Some(ms) => format!("{ms} ms"),
        None if p.local => "Local".into(),
        None => "-".into(),
    }
}

/// `netConsoleCommands`, registered on the race's console.
pub fn register(console: &mut Console<ConsoleCx>, net: &Rc<RefCell<Net>>) {
    let n = net.clone();
    console.register(
        "players",
        Command::new(None, "lists the players: number (for mute and kick), name, truck and latency", move |cx: &mut ConsoleCx, _, _| {
            let net = n.borrow();
            let list = everyone(&net);
            if list.is_empty() {
                return Ok(Some("Not in a network game.".into()));
            }
            let muted = chat_settings(&cx.settings.net).muted;
            let mut k = 0;
            let rows: Vec<String> = list
                .iter()
                .map(|p| {
                    let number = if p.local || p.computer {
                        " ".to_string()
                    } else {
                        k += 1;
                        k.to_string()
                    };
                    let marks: Vec<&str> = [p.is_host.then_some("host"), p.local.then_some("you"), p.computer.then_some("computer"), is_muted(&muted, &p.name).then_some("muted")].into_iter().flatten().collect();
                    let tail = if marks.is_empty() { String::new() } else { format!("({})", marks.join(", ")) };
                    format!("{number:>2}  {:<16} {:<14} {:<10} {tail}", p.name, p.truck, latency(p)).trim_end().to_string()
                })
                .collect();
            Ok(Some(rows.join("\n")))
        }),
    );
    let n = net.clone();
    console.register(
        "mute",
        Command::new(Some("mute <n|name>"), "leaves a player's chat out, in the race and in the lobby", move |cx: &mut ConsoleCx, _, rest| {
            let p = pick(&n.borrow(), rest)?;
            cx.settings.net.muted = set_muted(&chat_settings(&cx.settings.net).muted, &p.name, true);
            cx.saved = true;
            Ok(Some(format!("{} is muted.", p.name)))
        })
        .with_complete({
            let n = net.clone();
            move |_, _| others(&n.borrow()).into_iter().map(|p| p.name).collect()
        }),
    );
    let n = net.clone();
    console.register(
        "unmute",
        Command::new(Some("unmute <n|name>"), "shows a muted player's chat again", move |cx: &mut ConsoleCx, _, rest| {
            // A muted player may have left: a name on the list is enough.
            let muted = chat_settings(&cx.settings.net).muted;
            let name = match muted.iter().find(|m| m.to_lowercase() == rest.trim().to_lowercase()) {
                Some(m) => m.clone(),
                None => pick(&n.borrow(), rest)?.name,
            };
            cx.settings.net.muted = set_muted(&muted, &name, false);
            cx.saved = true;
            Ok(Some(format!("{name} is no longer muted.")))
        })
        .with_complete(|cx: &ConsoleCx, _| chat_settings(&cx.settings.net).muted),
    );
    let n = net.clone();
    console.register(
        "kick",
        Command::new(Some("kick <n|name>"), "removes a player from the game (the host only)", move |_cx: &mut ConsoleCx, _, rest| {
            let mut net = n.borrow_mut();
            let Some(host) = net.game.as_ref().map(|g| g.session.is_host()) else { return Ok(Some("Not in a network game.".into())) };
            if !host {
                return Ok(Some("Only the host can remove players.".into()));
            }
            let p = pick(&net, rest)?;
            if let Some(g) = net.game.as_mut() {
                let _ = g.session.kick(p.dpid);
            }
            Ok(Some(format!("Removing {}.", p.name)))
        })
        .with_complete({
            let n = net.clone();
            move |_, _| others(&n.borrow()).into_iter().map(|p| p.name).collect()
        }),
    );
    let n = net.clone();
    console.register(
        "say",
        Command::new(Some("say <text>"), "says a line to everyone", move |_cx: &mut ConsoleCx, _, rest| {
            if rest.trim().is_empty() {
                return Ok(Some("Usage: say <text>".into()));
            }
            if let Some(g) = n.borrow_mut().game.as_mut() {
                g.session.chat(rest.trim(), None);
            }
            Ok(None)
        }),
    );
}

/// The players' commands off again when the race ends.
pub fn unregister(console: &mut Console<ConsoleCx>) {
    for c in PLAYER_COMMANDS {
        console.unregister(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str) -> GamePlayer {
        GamePlayer { name: name.into(), ..Default::default() }
    }

    // tests/net-console.test.mjs
    #[test]
    fn a_network_race_keeps_only_the_commands_that_act_at_once() {
        let all: Vec<String> = ["info", "music", "overlap", "backdrop", "physics", "restart", "addbot", "truck", "laps", "finish", "map", "weather", "fps", "quit"].iter().map(|s| s.to_string()).collect();
        let mut k = kept(&all);
        k.sort();
        assert_eq!(k, vec!["fps", "info", "music", "quit"]);
        for name in ["overlap", "restart", "truck", "addbot", "physics", "backdrop", "laps", "finish", "map", "weather"] {
            assert!(!NET_CONSOLE_COMMANDS.contains(&name), "{name}");
        }
    }

    /// A game of three, Ann (this player, the room's owner or not), Ben, and the stand-in server.
    fn game(host: bool) -> (Rc<RefCell<Net>>, omc_net::room_transport::FakeServer) {
        use omc_net::room_session::{AnyTrack, RoomMe, RoomSession};
        use omc_net::room_transport::{Room, RoomClient};
        use serde_json::json;
        let (client, server) = RoomClient::fake(json!({ "you": { "id": 1 }, "server": { "name": "Test" } }), &[], std::sync::Arc::new(|| 0.0));
        let sub = client.subscribe();
        let room: Room = serde_json::from_value(json!({
            "code": "ABC123", "name": "Room", "owner": if host { 1 } else { 2 }, "state": "lobby",
            "members": [{ "id": 1, "name": "Ann", "truck": "BIGFOOT.TRK", "latency": 40 }, { "id": 2, "name": "Ben", "truck": "GRAVE.TRK", "latency": 120 }],
        }))
        .unwrap();
        let session = RoomSession::new(client, sub, room, RoomMe { name: "Ann".into(), truck: Some("BIGFOOT.TRK".into()), skill: Some(1) }, Box::new(AnyTrack));
        let mut net = Net::default();
        net.game = Some(crate::net::GameCtx {
            rooms: true,
            session: omc_net::game::NetGame::Rooms(Box::new(session)),
            log: Vec::new(),
            lines_added: 0,
            name: "Room".into(),
            last_private: None,
            cp4: false,
            relay_room: None,
            race_news: Vec::new(),
            penalties: Vec::new(),
            weekend: Default::default(),
        });
        (Rc::new(RefCell::new(net)), server)
    }

    fn kicks(server: &mut omc_net::room_transport::FakeServer) -> Vec<serde_json::Value> {
        server.texts().into_iter().filter(|m| m["type"] == "kick").collect()
    }

    // tests/net-console.test.mjs "mute, unmute and kick from the console; only the host kicks"
    #[test]
    fn mute_unmute_and_kick_from_the_console_only_the_host_kicks() {
        let strings = omc_rules::strings::Strings::default();
        let t = omc_ui::panels::widgets::Tr(&strings);
        let (net, mut server) = game(true);
        let mut console: Console<ConsoleCx> = Console::new(Vec::new(), None);
        register(&mut console, &net);
        let mut cx = ConsoleCx::default();
        console.run(&mut cx, "mute ben", &t);
        assert_eq!(cx.settings.net.muted, vec!["Ben".to_string()]);
        assert!(cx.saved);
        console.run(&mut cx, "unmute BEN", &t);
        assert!(cx.settings.net.muted.is_empty());
        console.run(&mut cx, "kick 1", &t);
        let k = kicks(&mut server);
        assert_eq!(k.len(), 1, "Ben is player 1: {k:?}");
        assert_eq!(k[0]["member"], 2);
        // A guest cannot remove anyone.
        let (guest, mut gserver) = game(false);
        let mut console: Console<ConsoleCx> = Console::new(Vec::new(), None);
        register(&mut console, &guest);
        console.run(&mut cx, "kick Ben", &t);
        assert!(kicks(&mut gserver).is_empty());
    }

    #[test]
    fn players_are_found_by_their_number_in_players_or_by_name() {
        let players = vec![p("Rex"), p("Rexy"), p("Mud Dog")];
        assert_eq!(find_player(&players, "2").unwrap().name, "Rexy");
        assert_eq!(find_player(&players, "rex").unwrap().name, "Rex");
        assert_eq!(find_player(&players, "mud").unwrap().name, "Mud Dog");
        assert!(find_player(&players, "re").is_err(), "two names start with re");
        assert!(find_player(&players, "9").is_err());
        assert!(find_player(&players, "").is_err());
    }
}
