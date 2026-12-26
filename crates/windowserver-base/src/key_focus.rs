//! The connections that took the keys from the front app without becoming it (`StealKeyFocusReturningID`), such as a menu bar
//! extra's with its menu open.
//!
//! The rules are read from Big Sur 20G1443's server, and the notices that a recording has (`goal27-mig-status-items`) agree with
//! them.

use sugarplum_models::{ConnectionId, KeyFocusId, KeyFocusOptions, Pid, WindowTags};

use crate::input::Target;
use crate::mach::Outgoing;
use crate::{Backings, Event, WindowServer};

/// The id before a session's first one.
const BEFORE_FIRST: KeyFocusId = KeyFocusId(100);

/// Who has the keys, or the typing focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyFocusHolder {
    /// A connection that took them.
    Connection(ConnectionId),
    /// The front app, if there is one: nobody took them.
    FrontApp(Option<Pid>),
}

/// What happened to the one a [`KeyFocusNotice`] is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyFocusEvent {
    /// Another connection took the keys. They come back when it releases them.
    Taken,
    /// The keys are back.
    Returned,
    /// The keys are gone, and what the receiver took is released.
    Displaced,
    /// The receiver has the typing focus now.
    TypingGained,
    /// The receiver has the typing focus no more.
    TypingLost,
}

/// Something to tell one of those a change of the key focus concerns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyFocusNotice {
    /// Whom to tell.
    pub to: KeyFocusHolder,
    /// What happened.
    pub event: KeyFocusEvent,
    /// Who has what this is about now: the keys, or the typing focus.
    pub holder: KeyFocusHolder,
    /// Whether the typing focus goes with the keys: away from a receiver that loses them, or with one that has them back.
    pub typing: bool,
    /// Whether the receiver gained or lost the typing focus by this. One that is not told of `event` is told that alone.
    pub typing_changed: bool,
}

/// One connection that took the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    connection: ConnectionId,
    /// What it has not released, oldest first. Never empty.
    instances: Vec<(KeyFocusId, KeyFocusOptions)>,
}

impl Entry {
    /// Whether any of its instances has the option.
    fn has(&self, option: KeyFocusOptions) -> bool {
        self.instances
            .iter()
            .any(|(_, options)| options.contains(option))
    }

    /// Whether any of its instances takes the typing focus too.
    fn takes_typing(&self) -> bool {
        self.instances
            .iter()
            .any(|(_, options)| !options.contains(KeyFocusOptions::NOT_TYPING))
    }
}

/// Who took the keys: the head has them, and those below get them back in turn.
#[derive(Debug)]
pub(crate) struct KeyFocusStack {
    /// Head first, one for each connection.
    entries: Vec<Entry>,
    last: KeyFocusId,
}

impl Default for KeyFocusStack {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            last: BEFORE_FIRST,
        }
    }
}

impl KeyFocusStack {
    /// The connection that has the keys, if one took them.
    pub fn head(&self) -> Option<ConnectionId> {
        self.entries.first().map(|entry| entry.connection)
    }

    fn holder(&self, front: Option<Pid>) -> KeyFocusHolder {
        self.head()
            .map_or(KeyFocusHolder::FrontApp(front), KeyFocusHolder::Connection)
    }

    fn typing_holder(&self, front: Option<Pid>) -> KeyFocusHolder {
        self.entries
            .iter()
            .find(|entry| entry.takes_typing())
            .map_or(KeyFocusHolder::FrontApp(front), |entry| {
                KeyFocusHolder::Connection(entry.connection)
            })
    }

    fn position(&self, connection: ConnectionId) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.connection == connection)
    }

    /// Give `taker` the keys. A head that is another connection's stays below, or is dropped if it does not resume.
    fn take(
        &mut self,
        taker: ConnectionId,
        options: KeyFocusOptions,
        front: Option<Pid>,
    ) -> (KeyFocusId, Vec<KeyFocusNotice>) {
        let loser = self.holder(front);
        let typing_before = self.typing_holder(front);
        let dropped = self
            .entries
            .first()
            .is_some_and(|head| head.connection != taker && !head.has(KeyFocusOptions::RESUMES));
        if dropped {
            self.entries.remove(0);
        }
        self.last = if self.last.0 == i32::MAX.cast_unsigned() {
            KeyFocusId(BEFORE_FIRST.0 + 1)
        } else {
            KeyFocusId(self.last.0 + 1)
        };
        let mut entry = match self.position(taker) {
            Some(index) => self.entries.remove(index),
            None => Entry {
                connection: taker,
                instances: Vec::new(),
            },
        };
        entry.instances.push((self.last, options));
        self.entries.insert(0, entry);

        let holder = KeyFocusHolder::Connection(taker);
        let typing_after = self.typing_holder(front);
        let mut notices = Vec::new();
        if loser != holder {
            let typing = typing_before == loser && typing_after != loser;
            notices.push(KeyFocusNotice {
                to: loser,
                event: if dropped {
                    KeyFocusEvent::Displaced
                } else {
                    KeyFocusEvent::Taken
                },
                holder,
                typing,
                typing_changed: typing,
            });
        }
        if typing_before != typing_after {
            // Being told that the keys are taken says it to a loser that stays, but not to one that was dropped.
            if dropped || typing_before != loser {
                notices.push(typing_notice(
                    typing_before,
                    KeyFocusEvent::TypingLost,
                    typing_after,
                ));
            }
            // Apple's server tells only a taker, and nobody when a dropped head leaves the typing focus to one below it.
            notices.push(typing_notice(
                typing_after,
                KeyFocusEvent::TypingGained,
                typing_after,
            ));
        }
        (self.last, notices)
    }

    /// Release one instance of `connection`'s own. `None` if it has no such one.
    fn release(
        &mut self,
        connection: ConnectionId,
        id: KeyFocusId,
        front: Option<Pid>,
    ) -> Option<Vec<KeyFocusNotice>> {
        let index = self.position(connection)?;
        let instances = &self.entries[index].instances;
        let at = instances.iter().position(|&(other, _)| other == id)?;
        if instances.len() == 1 {
            return Some(self.remove(index, false, front));
        }
        let before = self.typing_holder(front);
        self.entries[index].instances.remove(at);
        let after = self.typing_holder(front);
        Some(if before == after {
            Vec::new()
        } else {
            vec![
                typing_notice(before, KeyFocusEvent::TypingLost, after),
                typing_notice(after, KeyFocusEvent::TypingGained, after),
            ]
        })
    }

    /// Release everything of the connection at `index`. `forced` if it did not do so itself.
    fn remove(&mut self, index: usize, forced: bool, front: Option<Pid>) -> Vec<KeyFocusNotice> {
        let was_head = index == 0;
        let typing_before = self.typing_holder(front);
        let gone = KeyFocusHolder::Connection(self.entries.remove(index).connection);
        let holder = self.holder(front);
        let typing_after = self.typing_holder(front);
        let moved = typing_before != typing_after;
        let mut notices = Vec::new();
        if was_head && forced {
            notices.push(KeyFocusNotice {
                to: gone,
                event: KeyFocusEvent::Displaced,
                holder,
                typing: moved,
                typing_changed: moved,
            });
        } else if moved {
            notices.push(typing_notice(gone, KeyFocusEvent::TypingLost, typing_after));
        }
        let holder_types = holder == typing_after;
        if was_head {
            notices.push(KeyFocusNotice {
                to: holder,
                event: KeyFocusEvent::Returned,
                holder,
                typing: holder_types,
                typing_changed: moved && holder_types,
            });
        }
        if moved && !(was_head && holder_types) {
            notices.push(typing_notice(
                typing_after,
                KeyFocusEvent::TypingGained,
                typing_after,
            ));
        }
        notices
    }

    /// Give the keys back to the front app, unless the head keeps them: the entries go from below the head down to the first
    /// that keeps them, and the head last.
    fn release_all(&mut self, front: Option<Pid>) -> Vec<KeyFocusNotice> {
        let keeps = |entry: &Entry| entry.has(KeyFocusOptions::PERSISTS);
        if self.entries.first().is_none_or(keeps) {
            return Vec::new();
        }
        let mut notices = Vec::new();
        while self.entries.get(1).is_some_and(|entry| !keeps(entry)) {
            notices.extend(self.remove(1, true, front));
        }
        notices.extend(self.remove(0, true, front));
        notices
    }
}

const fn typing_notice(
    to: KeyFocusHolder,
    event: KeyFocusEvent,
    holder: KeyFocusHolder,
) -> KeyFocusNotice {
    KeyFocusNotice {
        to,
        event,
        holder,
        typing: matches!(event, KeyFocusEvent::TypingGained),
        typing_changed: true,
    }
}

impl<B: Backings> WindowServer<B> {
    /// Send the keys to `client` until it releases them, whatever app is in front. `None` if its process is the front one and
    /// nobody took the keys from it.
    pub(crate) fn take_key_focus(
        &mut self,
        client: ConnectionId,
        options: KeyFocusOptions,
        fx: &mut Outgoing,
    ) -> Option<KeyFocusId> {
        let pid = self.connections.pid_of(client)?;
        let front = self.connections.active;
        if self.key_focus.head().is_none() && front == Some(pid) {
            return None;
        }
        let (id, notices) = self.key_focus.take(client, options, front);
        tracing::info!(
            pid = pid.0,
            cid = client.0,
            id = id.0,
            options = format_args!("{:#x}", options.bits()),
            "key focus taken"
        );
        report(notices, fx);
        Some(id)
    }

    /// Release what one [`Self::take_key_focus`] of `client`'s took. Returns whether there was such a one.
    ///
    /// Apple's server takes any connection's id from anyone. Here only its own connection releases it, so that no client can take
    /// the keys away from another.
    pub(crate) fn release_key_focus(
        &mut self,
        client: ConnectionId,
        id: KeyFocusId,
        fx: &mut Outgoing,
    ) -> bool {
        let released = self.key_focus.release(client, id, self.connections.active);
        tracing::info!(
            cid = client.0,
            id = id.0,
            released = released.is_some(),
            "key focus released"
        );
        let known = released.is_some();
        report(released.unwrap_or_default(), fx);
        known
    }

    /// The connection that took the keys and has them now.
    pub fn key_focus_taker(&self) -> Option<ConnectionId> {
        self.key_focus.head()
    }

    /// How often a connection took the keys without releasing them.
    pub fn key_focus_count(&self, client: ConnectionId) -> usize {
        self.key_focus
            .position(client)
            .map_or(0, |index| self.key_focus.entries[index].instances.len())
    }

    /// The front app changed.
    pub(crate) fn key_focus_front_changed(&mut self, fx: &mut Outgoing) {
        report(self.key_focus.release_all(self.connections.active), fx);
    }

    /// The left button went down on `target`: whoever took the keys loses them if that is another process's.
    ///
    /// Not for windows that a click does not activate either, nor for ones that take no events (tag bit 9), which are never the
    /// target here. That the menu bar counts as its owner's window is inferred.
    pub(crate) fn key_focus_pressed(&mut self, target: Option<Target>, fx: &mut Outgoing) {
        let pressed = match target {
            Some(Target::Window(key)) => {
                let Some(win) = self.windows.get(key) else {
                    return;
                };
                if win.tags.intersects(WindowTags::AVOIDS_ACTIVATION)
                    || win.tags.intersects(WindowTags::PREVENTS_ACTIVATION)
                {
                    return;
                }
                Some(key.0)
            }
            Some(Target::Bar(owner)) => owner.and_then(|owner| self.connections.pid_of(owner)),
            Some(Target::KeyTaker(_)) | None => return,
        };
        let head = self.key_focus.head();
        if head.is_some_and(|head| self.connections.pid_of(head) != pressed) {
            self.key_focus_front_changed(fx);
        }
    }

    /// A connection closed: what it took is released.
    pub(crate) fn key_focus_disconnected(&mut self, client: ConnectionId, fx: &mut Outgoing) {
        if let Some(index) = self.key_focus.position(client) {
            let front = self.connections.active;
            report(self.key_focus.remove(index, false, front), fx);
        }
    }
}

fn report(notices: Vec<KeyFocusNotice>, fx: &mut Outgoing) {
    fx.events.extend(notices.into_iter().map(Event::KeyFocus));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_after_the_last_is_the_first_again() {
        let mut stack = KeyFocusStack::default();
        let taker = ConnectionId(1);
        let take = |stack: &mut KeyFocusStack| stack.take(taker, KeyFocusOptions::empty(), None).0;
        assert_eq!(
            [take(&mut stack), take(&mut stack)].map(|id| id.0),
            [101, 102]
        );
        stack.last = KeyFocusId(0x7fff_fffe);
        assert_eq!(
            [take(&mut stack), take(&mut stack)].map(|id| id.0),
            [0x7fff_ffff, 101]
        );
    }
}
