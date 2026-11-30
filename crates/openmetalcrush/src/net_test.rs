//! The hidden harness's network game (a dev switch, no player-facing feature): with `OMC_NET_TEST=host` or `join` the
//! app plays one online room by itself through its own screens and requests, as a player would press them, so two
//! hidden instances (or one and OpenMTM2's room session under Node) can race each other against a local openmtm2d.
//!
//! ```text
//!   OMC_NET_TEST=host|join     the part: make a room, set the track and start when everyone is Ready; or Quick Join
//!                              the first room and get Ready
//!   OMC_NET_SERVER=<address>   the room server (ws://127.0.0.1:47660/play, or what a player types)
//!   OMC_NET_TRACK=<SIT>        the host's track (default TPARK.SIT)
//!   OMC_NET_MODE=<id>          the host's extension mode (race-rumble...; default none: the track's race)
//!   OMC_NET_PLAYERS=<n>        the players the host waits for (default 2)
//!   OMC_NET_SECONDS=<s>        how long the race is driven before leaving it (default 10)
//!   OMC_NET_REPORT=<file>      where the JSON report goes (default stderr)
//! ```
//!
//! Run it with `--hidden --autopilot` so no window shows and the trucks drive. The app quits once it has left the room,
//! with exit code 0 when it raced and heard the other machines' trucks.

use crate::net::Net;
use omc_ui::bitmap::menus::Route;
use omc_ui::bitmap::net::{NetRequest, NetView};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Browse,
    Enter,
    Lobby,
    Racing,
    Back,
    Done,
}

/// The harness's game.
pub struct NetTest {
    host: bool,
    server: String,
    pub track: String,
    /// The host's extension mode, empty for the track's race.
    pub mode: String,
    players: usize,
    seconds: f64,
    report: Option<String>,
    step: Step,
    began: Instant,
    asked: Option<Instant>,
    went: bool,
    log: Vec<String>,
}

/// It gives up after this long.
const LIMIT: Duration = Duration::from_secs(120);

impl NetTest {
    /// The harness when `OMC_NET_TEST` asks for it.
    pub fn from_env() -> Option<NetTest> {
        let part = std::env::var("OMC_NET_TEST").ok()?;
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Some(NetTest {
            host: part == "host",
            server: var("OMC_NET_SERVER").unwrap_or_else(|| "localhost".into()),
            track: var("OMC_NET_TRACK").unwrap_or_else(|| "TPARK.SIT".into()),
            mode: var("OMC_NET_MODE").unwrap_or_default(),
            players: var("OMC_NET_PLAYERS").and_then(|v| v.parse().ok()).unwrap_or(2),
            seconds: var("OMC_NET_SECONDS").and_then(|v| v.parse().ok()).unwrap_or(10.0),
            report: var("OMC_NET_REPORT"),
            step: Step::Browse,
            began: Instant::now(),
            asked: None,
            went: false,
            log: Vec::new(),
        })
    }

    pub fn is_host(&self) -> bool {
        self.host
    }

    /// How long the race is driven before leaving it.
    pub fn race_time(&self) -> Duration {
        Duration::from_secs_f64(self.seconds.max(1.0))
    }

    fn note(&mut self, what: impl Into<String>) {
        let line = format!("{:.1}s {}", self.began.elapsed().as_secs_f64(), what.into());
        eprintln!("net-test: {line}");
        self.log.push(line);
    }

    /// A request at most every half second, so the server's answers come in between.
    fn due(&mut self) -> bool {
        if self.asked.is_some_and(|a| a.elapsed() < Duration::from_millis(500)) {
            return false;
        }
        self.asked = Some(Instant::now());
        true
    }

    /// The race started (the board is up): the lobby's part is over.
    pub fn raced(&mut self) {
        if self.step == Step::Lobby {
            self.step = Step::Racing;
            self.note("the race starts");
        }
    }

    /// One menus frame (`loading` while the race's board is up): what the harness presses now.
    pub fn menus_frame(&mut self, view: &NetView, route: Option<&Route>, loading: bool) -> Vec<NetRequest> {
        let mut out = Vec::new();
        if self.began.elapsed() > LIMIT && self.step != Step::Done {
            self.note("timed out");
            self.step = Step::Done;
            return out;
        }
        match self.step {
            Step::Browse => {
                self.note(format!("browsing {}", self.server));
                out.push(NetRequest::BrowseRooms { address: self.server.clone() });
                self.step = Step::Enter;
            }
            Step::Enter => {
                if view.game.is_some() {
                    self.note(format!("in the room {}", view.game.as_ref().and_then(|g| g.room.as_ref()).map(|r| r.code.clone()).unwrap_or_default()));
                    self.step = Step::Lobby;
                } else if view.rooms.connected && route.is_some_and(|r| matches!(r, Route::Rooms { .. })) && self.due() {
                    if self.host {
                        if !self.went {
                            self.went = true;
                            self.note("making a room");
                            out.push(NetRequest::CreateRoom { name: "OMC net test".into(), password: String::new(), max_players: 8, public: true, classic: false, relay: false });
                        }
                    } else if view.rooms.list.iter().any(|r| r.state == "lobby" && r.players < r.max_players) {
                        self.note("quick join");
                        out.push(NetRequest::QuickJoin { name: "OMC net test".into(), max_players: 8 });
                    } else {
                        out.push(NetRequest::RefreshRooms);
                    }
                }
                if let Some((m, true)) = &view.message {
                    self.note(format!("error: {m}"));
                }
            }
            Step::Lobby => {
                let Some(g) = &view.game else {
                    self.note("the game ended in the lobby");
                    self.step = Step::Done;
                    return out;
                };
                if !self.due() {
                    return out;
                }
                if self.host {
                    if g.track.is_none() {
                        out.push(NetRequest::ApplyRaceConfig);
                    } else if g.players.len() >= self.players && g.go_problem.is_none() {
                        self.note("GO");
                        out.push(NetRequest::Go);
                    }
                } else if g.track.is_some() && !g.ready {
                    self.note("Ready");
                    out.push(NetRequest::Go);
                }
            }
            Step::Racing => {
                // Back from the race in the room: leave it.
                if !loading && route.is_some_and(|r| *r == Route::Multiplayer || *r == Route::Results) || view.game.is_none() {
                    self.note("back from the race: leaving");
                    out.push(NetRequest::Disconnect);
                    self.step = Step::Back;
                    self.asked = Some(Instant::now());
                }
            }
            Step::Back => {
                if self.asked.is_some_and(|a| a.elapsed() > Duration::from_millis(800)) {
                    self.step = Step::Done;
                }
            }
            Step::Done => {}
        }
        out
    }

    pub fn done(&self) -> bool {
        self.step == Step::Done
    }

    /// The report (JSON, one object), and the exit code: 0 when it raced and heard another machine's trucks.
    pub fn report(&self, net: &Net) -> i32 {
        let s = &net.stats;
        let ok = s.races > 0 && s.states_heard.values().any(|&n| n > 0) && s.states_sent > 0;
        let v = serde_json::json!({
            "part": if self.host { "host" } else { "join" },
            "ok": ok,
            "races": s.races,
            "statesSent": s.states_sent,
            "statesHeard": s.states_heard.iter().map(|(k, v)| (k.to_string(), serde_json::json!(v))).collect::<serde_json::Map<_, _>>(),
            "eventsHeard": s.events_heard,
            "modeStates": s.mode_states,
            "lastMode": s.last_mode,
            "ownStates": s.own_states,
            "lastOwn": s.last_own,
            "lastHeard": s.last_heard.iter().map(|(k, p)| (k.to_string(), serde_json::json!(p))).collect::<serde_json::Map<_, _>>(),
            "log": self.log,
        });
        let text = serde_json::to_string_pretty(&v).unwrap_or_default();
        match &self.report {
            Some(path) => {
                if let Err(e) = std::fs::write(path, &text) {
                    eprintln!("{path}: {e}");
                }
            }
            None => eprintln!("{text}"),
        }
        if ok {
            0
        } else {
            1
        }
    }
}
