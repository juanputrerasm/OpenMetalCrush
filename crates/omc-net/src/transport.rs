//! What every multiplayer transport offers, ported from OpenMTM2 `src/net/transport.js` (docs/MULTIPLAYER.md).
//!
//! A transport joins this machine to the others of one game. Where the JS transport calls listeners
//! (`on("message" | "peer" | "host" | "lost")`), a native transport queues [`TransportEvent`]s that its owner drains
//! with [`Transport::poll`] once a frame, on the thread that owns the session. Sockets live on the transport's own
//! threads; nothing here blocks.

/// A machine's id in one game: a DirectPlay DPID, a CP3 UDP peer id, or a room member id.
pub type PeerId = u32;

/// What a transport reports, in the order it happened (the JS transport's events).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportEvent {
    /// `"message" (from, bytes)`: one game packet from another machine.
    Message { from: PeerId, bytes: Vec<u8> },
    /// `"peer" ({ id, name, joined })`: a machine joined (`joined`) or left the game.
    Peer { id: PeerId, name: String, joined: bool },
    /// `"host" (id)`: the game's host is now `id` (at join, and after host migration).
    Host(PeerId),
    /// `"lost" (reason)`: the connection to the game is gone; the transport sends nothing more.
    Lost(String),
}

/// `transport.self`, `peers()`, `send(to, bytes, opts)`, `close()`, with `on(...)` as [`Transport::poll`].
pub trait Transport: Send {
    /// `transport.self`: this machine's id.
    fn self_id(&self) -> PeerId;
    /// `transport.peers()`: the other machines' ids.
    fn peers(&self) -> Vec<PeerId>;
    /// `transport.host?.()`: the game's host as this transport knows it now, `None` when it does not say (the session
    /// then waits for a [`TransportEvent::Host`]). The classic session reads it once, when it starts.
    fn host(&self) -> Option<PeerId> {
        None
    }
    /// `transport.send(to, bytes, { reliable })`: `to` one machine, or `None` for everyone else. `reliable` as the
    /// game's guaranteed messages (TCP or the reliable channel), otherwise best effort. `bytes` is one game packet.
    fn send(&mut self, to: Option<PeerId>, bytes: &[u8], reliable: bool);
    /// Every event since the last call, oldest first.
    fn poll(&mut self) -> Vec<TransportEvent>;
    /// `transport.close()`: leave the game. Further sends are dropped.
    fn close(&mut self);
}

/// A transport over in-process channels, for session tests: [`pair`] gives two machines of one game.
pub mod loopback {
    use super::{PeerId, Transport, TransportEvent};
    use crossbeam_channel::{Receiver, Sender};

    /// One end of a [`pair`].
    pub struct Loopback {
        me: PeerId,
        other: PeerId,
        host: PeerId,
        tx: Sender<TransportEvent>,
        rx: Receiver<TransportEvent>,
        open: bool,
    }

    /// Two transports joined to each other: `a` (id `a_id`, the host) and `b`. Each sees the other's `Peer` and
    /// `Host(a_id)` at once.
    pub fn pair(a_id: PeerId, a_name: &str, b_id: PeerId, b_name: &str) -> (Loopback, Loopback) {
        let (ta, ra) = crossbeam_channel::unbounded();
        let (tb, rb) = crossbeam_channel::unbounded();
        let _ = ta.send(TransportEvent::Host(a_id));
        let _ = ta.send(TransportEvent::Peer { id: a_id, name: a_name.into(), joined: true });
        let _ = tb.send(TransportEvent::Host(a_id));
        let _ = tb.send(TransportEvent::Peer { id: b_id, name: b_name.into(), joined: true });
        (
            Loopback { me: a_id, other: b_id, host: a_id, tx: ta, rx: rb, open: true },
            Loopback { me: b_id, other: a_id, host: a_id, tx: tb, rx: ra, open: true },
        )
    }

    impl Transport for Loopback {
        fn self_id(&self) -> PeerId {
            self.me
        }
        fn peers(&self) -> Vec<PeerId> {
            if self.open { vec![self.other] } else { Vec::new() }
        }
        fn host(&self) -> Option<PeerId> {
            Some(self.host)
        }
        fn send(&mut self, to: Option<PeerId>, bytes: &[u8], _reliable: bool) {
            if self.open && to.is_none_or(|t| t == self.other) {
                let _ = self.tx.send(TransportEvent::Message { from: self.me, bytes: bytes.to_vec() });
            }
        }
        fn poll(&mut self) -> Vec<TransportEvent> {
            self.rx.try_iter().collect()
        }
        fn close(&mut self) {
            if self.open {
                self.open = false;
                let _ = self.tx.send(TransportEvent::Peer { id: self.me, name: String::new(), joined: false });
            }
        }
    }
}
