//! Rooms an upgrade replaced: hidden from the lists while the account is in the
//! new room. Nothing is left on the server; the room info still leads there.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk::{Client, Room, RoomState};
use tokio::sync::watch;

/// The room that took this one's place, if this one can go from the lists.
/// Both rooms have to name each other: either claim alone could hide any room.
pub(crate) fn replacement(room: &Room) -> Option<OwnedRoomId> {
    let next_id = room.successor_room()?.room_id;
    let next = room.client().get_room(&next_id)?;
    let predecessor = next.predecessor_room().map(|older| older.room_id);
    let onward = next.successor_room().map(|newer| newer.room_id);
    stands_in(
        room.room_id(),
        room.state(),
        &next_id,
        next.state(),
        predecessor.as_deref(),
        onward.as_deref(),
    )
    .then_some(next_id)
}

fn stands_in(
    old: &RoomId,
    old_state: RoomState,
    new: &RoomId,
    new_state: RoomState,
    new_predecessor: Option<&RoomId>,
    new_successor: Option<&RoomId>,
) -> bool {
    old != new
        && old_state == RoomState::Joined
        && new_state == RoomState::Joined
        && new_predecessor == Some(old)
        // Two rooms replacing each other would both vanish.
        && new_successor != Some(old)
}

/// The replaced rooms the last census found. The old room gets no diff when the
/// new one is joined, so the lists refilter on this.
static REPLACED: LazyLock<watch::Sender<BTreeSet<OwnedRoomId>>> =
    LazyLock::new(|| watch::channel(BTreeSet::new()).0);

pub(crate) fn publish(rooms: BTreeSet<OwnedRoomId>) {
    REPLACED.send_if_modified(|known| {
        let moved = *known != rooms;
        if moved {
            *known = rooms;
        }
        moved
    });
}

pub(crate) fn subscribe() -> watch::Receiver<BTreeSet<OwnedRoomId>> {
    REPLACED.subscribe()
}

/// What a list filtering right now would hide.
pub(crate) fn among(client: &Client) -> BTreeSet<OwnedRoomId> {
    client
        .rooms()
        .iter()
        .filter(|room| replacement(room).is_some())
        .map(|room| room.room_id().to_owned())
        .collect()
}

/// Whether an update to this room hides or shows it or its predecessor.
pub(crate) fn moved(client: &Client, room_id: &RoomId) -> bool {
    let Some(room) = client.get_room(room_id) else { return false };
    let older = room.predecessor_room().and_then(|older| client.get_room(&older.room_id));
    let known = REPLACED.borrow();
    std::iter::once(room)
        .chain(older)
        .any(|room| replacement(&room).is_some() != known.contains(room.room_id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::room_id;

    #[test]
    fn hidden_only_when_both_rooms_agree_and_both_are_joined() {
        let (old, new, other) = (room_id!("!old:x"), room_id!("!new:x"), room_id!("!other:x"));
        let joined = RoomState::Joined;
        assert!(stands_in(old, joined, new, joined, Some(old), None));
        // Replaced again: the newer room hides the middle one, not this rule.
        assert!(stands_in(old, joined, new, joined, Some(old), Some(other)));
        assert!(!stands_in(old, joined, new, joined, None, None));
        assert!(!stands_in(old, joined, new, joined, Some(other), None));
        for state in [RoomState::Left, RoomState::Invited, RoomState::Knocked, RoomState::Banned] {
            assert!(!stands_in(old, joined, new, state, Some(old), None));
            assert!(!stands_in(old, state, new, joined, Some(old), None));
        }
    }

    #[test]
    fn a_room_never_hides_itself_nor_a_pair_each_other() {
        let (old, new) = (room_id!("!old:x"), room_id!("!new:x"));
        let joined = RoomState::Joined;
        assert!(!stands_in(old, joined, old, joined, Some(old), None));
        assert!(!stands_in(old, joined, new, joined, Some(old), Some(old)));
    }
}
