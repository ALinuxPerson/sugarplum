//! The hot keys of the whole session: which symbolic hot keys, the system's keyboard shortcuts, are off, and which process
//! each special key is for. The hot keys of one app are on its connection.

use std::collections::{BTreeMap, BTreeSet};

use sugarplum_models::{
    ConnectionId, EventFlags, ProcessSerialNumber, SymbolicHotKey, VirtualKeycode,
};
use sugarplum_skylight_protocol::connection::{
    HotKeyRepresentation, HotKeyTrigger, KeyEquivalent, LAST_SYMBOLIC_HOT_KEY, SpecialKey,
};

/// What clients said about the session's hot keys. Nothing here presses one yet.
#[derive(Debug, Default)]
pub(crate) struct HotKeys {
    /// The symbolic hot keys that a client turned off. They stay off when it leaves.
    disabled: BTreeSet<SymbolicHotKey>,
    /// `RegisterForKey`: the process that a special key is for, and the connection that said so last. The key is free again
    /// once that connection closes.
    special: BTreeMap<SpecialKey, (ProcessSerialNumber, ConnectionId)>,
}

impl HotKeys {
    /// Turn a symbolic hot key on or off. Returns whether that changed anything.
    pub fn set_enabled(&mut self, hot_key: SymbolicHotKey, enabled: bool) -> bool {
        if enabled {
            self.disabled.remove(&hot_key)
        } else {
            self.disabled.insert(hot_key)
        }
    }

    /// Whether a symbolic hot key is on: every one the server knows of, until a client turns it off.
    pub fn is_enabled(&self, hot_key: SymbolicHotKey) -> bool {
        hot_key <= LAST_SYMBOLIC_HOT_KEY && !self.disabled.contains(&hot_key)
    }

    /// Give a special key to a process until `client`, the connection it asks with, closes. If the process has the key
    /// already, `client` takes the place of the connection that asked before.
    ///
    /// # Errors
    ///
    /// Returns the process that has the key, and changes nothing, if that is another one.
    pub fn register_special(
        &mut self,
        key: SpecialKey,
        psn: ProcessSerialNumber,
        client: ConnectionId,
    ) -> Result<(), ProcessSerialNumber> {
        if let Some(&(holder, _)) = self.special.get(&key)
            && holder != psn
        {
            return Err(holder);
        }
        self.special.insert(key, (psn, client));
        Ok(())
    }

    /// Free a special key that this process has. Returns whether it had it; if not, nothing changes.
    pub fn remove_special(&mut self, key: SpecialKey, psn: ProcessSerialNumber) -> bool {
        let held = self.special.get(&key);
        let held = held.is_some_and(|&(holder, _)| holder == psn);
        if held {
            self.special.remove(&key);
        }
        held
    }

    /// Free the special keys that a connection which closed had registered last.
    pub fn forget_connection(&mut self, client: ConnectionId) {
        self.special
            .retain(|_, (_, connection)| *connection != client);
    }
}

/// What a symbolic hot key is pressed with before anyone changes it: an entry of the defaults table in Apple's
/// server. Only those a recorded client asks about are here. Nothing in this server changes one.
pub(crate) const fn default_hot_key(hot_key: SymbolicHotKey) -> Option<HotKeyRepresentation> {
    const fn key(character: u16, key_code: u16, modifiers: u32) -> HotKeyTrigger {
        HotKeyTrigger::Key(KeyEquivalent {
            character,
            key_code: VirtualKeycode(key_code),
            modifiers: EventFlags::from_bits_retain(modifiers),
        })
    }
    const ANY: u16 = KeyEquivalent::ANY_CHARACTER;
    let trigger = match hot_key.0 {
        0x07 => key(ANY, 0x78, 0x84_0000),
        0x09 => key(ANY, 0x76, 0x84_0000),
        0x0a => key(ANY, 0x60, 0x84_0000),
        0x0b => key(ANY, 0x61, 0x84_0000),
        0x0d => key(ANY, 0x62, 0x84_0000),
        0x1b => key(0x60, 0x32, 0x10_0000),
        0x32 => key(0x20, 0x31, 0x14_0000),
        0x33 => key(0x27, 0x32, 0x18_0000),
        0x34 => key(0x64, 0x02, 0x18_0000),
        0x3c => key(0x20, 0x31, 0x4_0000),
        0x3d => key(0x20, 0x31, 0xc_0000),
        0x5f => key(ANY, 0x68, 0),
        0x60 => key(ANY, 0x66, 0),
        0x61 => key(0xf746, 0x72, 0x80_0000),
        0x62 => key(0x2f, 0x2c, 0x12_0000),
        0xa4 => HotKeyTrigger::Modifiers {
            up: EventFlags::from_bits_retain(0x1e_0000),
            down: EventFlags::SECONDARY_FN,
        },
        _ => return None,
    };
    Some(HotKeyRepresentation { trigger, flags: 8 })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: SpecialKey = SpecialKey(1);
    const A: ConnectionId = ConnectionId(1);
    const B: ConnectionId = ConnectionId(2);
    const PSN: ProcessSerialNumber = ProcessSerialNumber { high: 0, low: 1 };
    const OTHER: ProcessSerialNumber = ProcessSerialNumber { high: 0, low: 2 };

    /// The process that a special key is for.
    fn holder(hot_keys: &HotKeys, key: SpecialKey) -> Option<ProcessSerialNumber> {
        hot_keys.special.get(&key).map(|&(psn, _)| psn)
    }

    #[test]
    fn turning_a_hot_key_on_or_off_says_whether_it_was_otherwise() {
        let mut hot_keys = HotKeys::default();
        let mut set = |enabled| hot_keys.set_enabled(SymbolicHotKey(7), enabled);
        assert_eq!(
            [true, false, false, true].map(&mut set),
            [false, true, false, true]
        );
    }

    #[test]
    fn a_connection_that_closes_frees_its_special_keys_and_no_others() {
        let mut hot_keys = HotKeys::default();
        for (key, psn, client) in [(1, PSN, A), (2, PSN, A), (3, OTHER, B)] {
            let registered = hot_keys.register_special(SpecialKey(key), psn, client);
            assert_eq!(registered, Ok(()));
        }
        hot_keys.forget_connection(A);
        let held = [1, 2, 3].map(|key| holder(&hot_keys, SpecialKey(key)));
        assert_eq!(held, [None, None, Some(OTHER)]);
    }

    #[test]
    fn a_special_key_goes_with_the_connection_that_registered_it_last() {
        let mut hot_keys = HotKeys::default();
        for client in [A, B] {
            assert_eq!(hot_keys.register_special(KEY, PSN, client), Ok(()));
        }
        hot_keys.forget_connection(A);
        assert_eq!(holder(&hot_keys, KEY), Some(PSN));
        hot_keys.forget_connection(B);
        assert_eq!(holder(&hot_keys, KEY), None);
    }

    #[test]
    fn a_process_that_is_refused_a_special_key_changes_nothing() {
        let mut hot_keys = HotKeys::default();
        assert_eq!(hot_keys.register_special(KEY, PSN, A), Ok(()));
        assert_eq!(hot_keys.register_special(KEY, OTHER, B), Err(PSN));
        assert_eq!(holder(&hot_keys, KEY), Some(PSN));
        // The key still goes with the connection of the process that has it, and not with the refused one.
        hot_keys.forget_connection(B);
        assert_eq!(holder(&hot_keys, KEY), Some(PSN));
        hot_keys.forget_connection(A);
        assert_eq!(holder(&hot_keys, KEY), None);
    }

    #[test]
    fn only_the_process_that_has_a_special_key_gives_it_up() {
        let mut hot_keys = HotKeys::default();
        assert!(!hot_keys.remove_special(KEY, PSN), "nobody has it");
        assert_eq!(hot_keys.register_special(KEY, PSN, A), Ok(()));
        assert!(!hot_keys.remove_special(KEY, OTHER));
        assert_eq!(holder(&hot_keys, KEY), Some(PSN));
        assert!(hot_keys.remove_special(KEY, PSN));
        assert_eq!(holder(&hot_keys, KEY), None);
    }

    #[test]
    fn a_hot_key_has_the_recorded_default_or_none() {
        let default = default_hot_key(SymbolicHotKey(0x32)).expect("in the table");
        let key = KeyEquivalent {
            character: 0x20,
            key_code: VirtualKeycode(0x31),
            modifiers: EventFlags::from_bits_retain(0x14_0000),
        };
        assert_eq!(default.trigger, HotKeyTrigger::Key(key));
        assert_eq!(default.flags, 8);
        assert_eq!(default_hot_key(LAST_SYMBOLIC_HOT_KEY), None);
    }
}
