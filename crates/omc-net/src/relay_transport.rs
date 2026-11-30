//! A relay room as a [`Transport`], ported from OpenMTM2 `src/net/relay-transport.js` (docs/MULTIPLAYER.md "Relay
//! rooms"; OpenMTM2 Server docs/PROTOCOL.md): the game's own packets, carried between the room's members inside the
//! room server's connection, so that the classic session plays the game's lobby and race protocol with Community
//! Patch 3 and 4 there, as it does over CP3's direct connect (MONSTER_EXE_ANALYSIS.md 14.5).
//!
//! How the relay stands in for CP3's direct connect (as CP3's developer proposed; the parts assumed are listed in
//! OpenMTM2's docs/MULTIPLAYER.md for them to confirm):
//!
//! - a player's id is its room member id (the server's, 1..65535), which its packets carry in their header;
//! - one relay payload is one game packet, its 12-byte header included, as on the direct connect;
//! - flags bit 0 asks for reliable delivery, as `SendGame`'s `reliable` (the WebSocket is reliable anyway);
//! - the room's `member`, `left` and `owner` messages are the direct connect's joined, left and host-changed events,
//!   and the host is the room's owner: the server chooses, every client follows.
//!
//! ```text
//!     let transport = RelayTransport::new(server.clone(), subscription, &room);   // createRelayTransport(server, room)
//! ```

use crate::room_transport::{Room, RoomClient, ServerEvent, ServerMessage, Subscription};
use crate::transport::{PeerId, Transport, TransportEvent};

/// Relay frame flags, the client's own; the server passes them on (`RELAY_RELIABLE`).
pub const RELAY_RELIABLE: u8 = mtmnet::room::RELAY_RELIABLE;

/// `createRelayTransport(server, room)`'s transport.
pub struct RelayTransport {
    server: RoomClient,
    events: Subscription,
    me: PeerId,
    name: String,
    /// The room's members by id, in the order they came (the JS `Map`).
    members: Vec<(PeerId, String)>,
    owner: Option<PeerId>,
    closed: bool,
}

impl RelayTransport {
    /// `createRelayTransport(server, room)`: `server` connected with the "cp3-relay/1" capability, `room` the relay
    /// room as `create` or `join` answered it, and `events` a subscription made before that request (so nothing the
    /// server said after the answer is missed).
    pub fn new(server: RoomClient, events: Subscription, room: &Room) -> RelayTransport {
        let me = server.you().unwrap_or(0);
        RelayTransport {
            server,
            events,
            me,
            name: room.name.clone(),
            members: room.members.iter().map(|m| (m.id, m.name.clone())).collect(),
            owner: (room.owner != 0).then_some(room.owner),
            closed: false,
        }
    }

    /// The room's name (`transport.name`).
    pub fn name(&self) -> &str {
        &self.name
    }
    /// `transport.kind`.
    pub fn kind(&self) -> &'static str {
        "relay"
    }
    /// The room's owner, the game's host (`transport.host()`).
    pub fn host(&self) -> Option<PeerId> {
        self.owner
    }
    /// `transport.isHost()`.
    pub fn is_host(&self) -> bool {
        self.owner == Some(self.me)
    }
    fn has(&self, id: PeerId) -> bool {
        self.members.iter().any(|(m, _)| *m == id)
    }

    fn take(&mut self, e: ServerEvent, out: &mut Vec<TransportEvent>) {
        match e {
            ServerEvent::Relay { from, payload, .. } => {
                let from = PeerId::from(from);
                if from != self.me && self.has(from) {
                    out.push(TransportEvent::Message { from, bytes: payload });
                }
            }
            ServerEvent::Message(ServerMessage::Member(m)) => {
                let known = self.has(m.id);
                match self.members.iter_mut().find(|(id, _)| *id == m.id) {
                    Some(slot) => slot.1 = m.name.clone(),
                    None => self.members.push((m.id, m.name.clone())),
                }
                if !known && m.id != self.me {
                    out.push(TransportEvent::Peer { id: m.id, name: m.name, joined: true });
                }
            }
            ServerEvent::Message(ServerMessage::Left { member, .. }) => {
                let Some(i) = self.members.iter().position(|(id, _)| *id == member) else { return };
                let (_, name) = self.members.remove(i);
                if member == self.me {
                    out.push(TransportEvent::Lost("removed".into()));
                    return;
                }
                out.push(TransportEvent::Peer { id: member, name, joined: false });
            }
            ServerEvent::Message(ServerMessage::Owner { member }) => {
                self.owner = (member != 0).then_some(member);
                if let Some(o) = self.owner {
                    out.push(TransportEvent::Host(o));
                }
            }
            ServerEvent::Message(ServerMessage::Kicked { .. }) => out.push(TransportEvent::Lost("removed".into())),
            ServerEvent::Closed { reason, .. } => out.push(TransportEvent::Lost(reason)),
            _ => {}
        }
    }
}

impl Transport for RelayTransport {
    fn self_id(&self) -> PeerId {
        self.me
    }
    /// The other members' ids.
    fn peers(&self) -> Vec<PeerId> {
        self.members.iter().map(|(id, _)| *id).filter(|&id| id != self.me).collect()
    }
    /// `send(to, bytes, { reliable })`: one relay frame, to one member or (`None`) every other member.
    fn send(&mut self, to: Option<PeerId>, bytes: &[u8], reliable: bool) {
        if self.closed {
            return;
        }
        // A packet over the relay's limit is not sent (the JS throws the RangeError to the session).
        let _ = self.server.send_relay(to.unwrap_or(0) as u16, bytes, if reliable { RELAY_RELIABLE } else { 0 });
    }
    fn poll(&mut self) -> Vec<TransportEvent> {
        let mut out = Vec::new();
        for e in self.events.drain() {
            if self.closed {
                break;
            }
            self.take(e, &mut out);
        }
        out
    }
    /// `close()`: stop listening. Leaving the room is the caller's (app/net.js sends `leave` beside it).
    fn close(&mut self) {
        self.closed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room_transport::{Member, RoomClient, Sent};
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn members_are_peers_the_owner_is_the_host_packets_in_and_out() {
        let (server, mut fake) = RoomClient::fake(json!({ "you": { "id": 5 } }), &["cp3-relay/1"], Arc::new(|| 0.0));
        let room = Room {
            name: "CP4 night".into(),
            owner: 2,
            members: vec![Member { id: 2, name: "Fila".into(), ..Member::default() }, Member { id: 5, name: "Juan".into(), ..Member::default() }],
            ..Room::default()
        };
        let mut t = RelayTransport::new(server.clone(), server.subscribe(), &room);
        assert_eq!(t.self_id(), 5);
        assert_eq!(t.peers(), vec![2]);
        assert_eq!(t.host(), Some(2));
        let relay = |member: u16, b: u8| mtmnet::room::encode_relay(0, member, &[b]).unwrap();
        fake.binary(&relay(2, 1));
        fake.binary(&relay(9, 2)); // not a member: dropped
        fake.emit("member", json!({ "member": { "id": 9, "name": "Ann" } }));
        fake.binary(&relay(9, 3));
        fake.emit("left", json!({ "member": 2 }));
        fake.emit("owner", json!({ "member": 5 }));
        assert_eq!(
            t.poll(),
            vec![
                TransportEvent::Message { from: 2, bytes: vec![1] },
                TransportEvent::Peer { id: 9, name: "Ann".into(), joined: true },
                TransportEvent::Message { from: 9, bytes: vec![3] },
                TransportEvent::Peer { id: 2, name: "Fila".into(), joined: false },
                TransportEvent::Host(5),
            ]
        );
        assert!(t.is_host());
        t.send(None, &[4], true);
        t.send(Some(9), &[5], false);
        let frames: Vec<(u16, u8)> = fake
            .sent()
            .iter()
            .filter_map(|s| match s {
                Sent::Binary(b) => mtmnet::room::decode_relay(b).map(|r| (r.member, r.flags)),
                _ => None,
            })
            .collect();
        assert_eq!(frames, vec![(0, RELAY_RELIABLE), (9, 0)]);
        // Removed, then closed: the transport is lost, and says nothing after close().
        fake.emit("kicked", json!({ "reason": "removed" }));
        assert_eq!(t.poll(), vec![TransportEvent::Lost("removed".into())]);
        t.close();
        fake.emit("owner", json!({ "member": 9 }));
        assert_eq!(t.poll(), vec![]);
    }
}
