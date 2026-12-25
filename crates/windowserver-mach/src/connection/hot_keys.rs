//! Apple's hot key routines: the symbolic hot keys, which are the system's keyboard shortcuts, and the hot keys an app asks
//! for itself.

use sugarplum_mig::connection::{
    GetSymbolicHotKeyRepresentation, GetSymbolicHotKeyRepresentationReply, GetSymbolicHotKeyValue,
    GetSymbolicHotKeyValueReply, GetSymbolicHotKeyValuesAndStates,
    GetSymbolicHotKeyValuesAndStatesReply, HotKeyRepresentation, HotKeyState, HotKeyTrigger,
    KeyEquivalent, LAST_SYMBOLIC_HOT_KEY, RegisterForKey, RemoveHotKey, SetHotKey,
    SetSymbolicHotKeyEnabled, SetSymbolicHotKeyWithOption, SpecialKey,
};
use sugarplum_mig::message::status_reply;
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::window::done;
use sugarplum_models::{ConnectionId, EventFlags, ReturnCode, SymbolicHotKey, VirtualKeycode};
use sugarplum_windowserver_base::Backings;

use super::{MachConnection, refuse};
use crate::MachWindowServer;
use crate::limits::{MAX_HOT_KEYS_PER_CONNECTION, MAX_OWN_HOT_KEYS_PER_CONNECTION};
use crate::request::{Answer, reply};

impl<B: Backings> MachWindowServer<B> {
    /// `GetSymbolicHotKeyRepresentation`: how a symbolic hot key is pressed.
    pub(super) fn hot_key_representation(
        &mut self,
        client: ConnectionId,
        hot_key: SymbolicHotKey,
    ) -> Vec<u8> {
        self.symbolic_hot_key::<GetSymbolicHotKeyRepresentation>(client, hot_key)
            .map_or_else(
                |refusal| refusal,
                |representation| {
                    ReplyMessage::encode(&GetSymbolicHotKeyRepresentationReply {
                        hot_key,
                        representation,
                    })
                },
            )
    }

    /// `GetSymbolicHotKeyValue`: the key a symbolic hot key is pressed with. One that is not pressed with a key has none.
    pub(super) fn hot_key_value(
        &mut self,
        client: ConnectionId,
        hot_key: SymbolicHotKey,
    ) -> Vec<u8> {
        match self.symbolic_hot_key::<GetSymbolicHotKeyValue>(client, hot_key) {
            Ok(HotKeyRepresentation {
                trigger: HotKeyTrigger::Key(key),
                ..
            }) => ReplyMessage::encode(&GetSymbolicHotKeyValueReply { key }),
            Ok(_) => status_reply(GetSymbolicHotKeyValue::ID, ReturnCode::CG_RANGE_CHECK),
            Err(refusal) => refusal,
        }
    }

    /// `SetSymbolicHotKeyEnabled`: turn a symbolic hot key on or off for the session. Apple's server also tells its clients
    /// of a change (notification `0x2f9` for off, `0x2fa` for on), which this one does not.
    pub(super) fn set_symbolic_hot_key_enabled(
        &mut self,
        request: SetSymbolicHotKeyEnabled,
    ) -> Vec<u8> {
        let SetSymbolicHotKeyEnabled { hot_key, enabled } = request;
        if hot_key > LAST_SYMBOLIC_HOT_KEY {
            return status_reply(SetSymbolicHotKeyEnabled::ID, ReturnCode::CG_RANGE_CHECK);
        }
        let changed = if enabled {
            self.disabled_hot_keys.remove(&hot_key)
        } else {
            self.disabled_hot_keys.insert(hot_key)
        };
        tracing::debug!(
            hot_key = hot_key.0,
            enabled,
            changed,
            "SetSymbolicHotKeyEnabled"
        );
        done::<SetSymbolicHotKeyEnabled>()
    }

    /// Whether a symbolic hot key is on: every one the server knows of, until a client turns it off.
    pub(super) fn symbolic_hot_key_enabled(&self, hot_key: SymbolicHotKey) -> bool {
        hot_key <= LAST_SYMBOLIC_HOT_KEY && !self.disabled_hot_keys.contains(&hot_key)
    }

    /// `GetSymbolicHotKeyValuesAndStates`: the keys of several symbolic hot keys, whatever they are pressed with, and
    /// whether each is on.
    pub(super) fn hot_key_values(
        &mut self,
        client: ConnectionId,
        request: &GetSymbolicHotKeyValuesAndStates,
    ) -> Vec<u8> {
        if request
            .hot_keys
            .iter()
            .any(|&hot_key| hot_key > LAST_SYMBOLIC_HOT_KEY)
        {
            return status_reply(
                GetSymbolicHotKeyValuesAndStates::ID,
                ReturnCode::CG_ILLEGAL_ARGUMENT,
            );
        }
        let hot_keys = request
            .hot_keys
            .iter()
            .map(|&hot_key| {
                let enabled = self.symbolic_hot_key_enabled(hot_key);
                self.symbolic_hot_key::<GetSymbolicHotKeyValuesAndStates>(client, hot_key)
                    .map(|representation| HotKeyState {
                        key: representation.trigger.as_key(),
                        enabled,
                    })
            })
            .collect::<Result<Vec<_>, _>>();
        match hot_keys {
            Ok(hot_keys) => {
                ReplyMessage::encode(&GetSymbolicHotKeyValuesAndStatesReply { hot_keys })
            }
            Err(refusal) => refusal,
        }
    }

    /// `RegisterForKey`: kept for the session. The checks come in the order of Apple's server.
    pub(super) fn register_for_key(
        &mut self,
        client: ConnectionId,
        request: RegisterForKey,
    ) -> Vec<u8> {
        let refuse = |code| status_reply(RegisterForKey::ID, code);
        let RegisterForKey { psn, key, register } = request;
        if key > SpecialKey::LAST {
            return refuse(ReturnCode::PARAM_ERR);
        }
        if self.clients.application(psn).is_none() {
            return refuse(ReturnCode::PROC_NOT_FOUND);
        }
        let holder = self.session.special_keys.get(&key).map(|&(psn, _)| psn);
        if !register {
            if holder != Some(psn) {
                return refuse(ReturnCode::CG_INVALID_OPERATION);
            }
            self.session.special_keys.remove(&key);
            return done::<RegisterForKey>();
        }
        if self.clients.mach(client).and_then(MachConnection::psn) != Some(psn) {
            return refuse(ReturnCode::CG_INVALID_OPERATION);
        }
        if holder.is_some_and(|holder| holder != psn) {
            return refuse(ReturnCode::CG_NONE_AVAILABLE);
        }
        self.session.special_keys.insert(key, (psn, client));
        done::<RegisterForKey>()
    }

    /// How a symbolic hot key is pressed, or the reply that refuses the request `R` for it: 1007 for an id past the last
    /// one, and 1000 for one this server has no default for, which Apple's has.
    fn symbolic_hot_key<R: RequestMessage>(
        &mut self,
        client: ConnectionId,
        hot_key: SymbolicHotKey,
    ) -> Result<HotKeyRepresentation, Vec<u8>> {
        /// What a symbolic hot key is pressed with before anyone changes it: an entry of the defaults table in Apple's
        /// server. Only those a recorded client asks about are here. Nothing in this server changes one.
        const fn default_hot_key(hot_key: SymbolicHotKey) -> Option<HotKeyRepresentation> {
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

        if hot_key > LAST_SYMBOLIC_HOT_KEY {
            return Err(status_reply(R::ID, ReturnCode::CG_RANGE_CHECK));
        }
        default_hot_key(hot_key).ok_or_else(|| {
            peer_warn!(
                self,
                client,
                "symbolic hot key without a default",
                cid = client.0,
                hot_key = hot_key.0,
                routine = R::routine().map(|routine| routine.name),
                "symbolic hot key request refused: this server has no default for the hot key"
            );
            status_reply(R::ID, ReturnCode::CG_FAILURE)
        })
    }
}

/// `SetSymbolicHotKeyWithOption`: one entry for each hot key id, so a repeat replaces it.
pub(super) fn set_hot_key(
    mach: &mut MachConnection,
    request: &SetSymbolicHotKeyWithOption,
) -> Answer {
    if !mach.hot_keys.contains_key(&request.hot_key)
        && mach.hot_keys.len() >= MAX_HOT_KEYS_PER_CONNECTION
    {
        return refuse::<SetSymbolicHotKeyWithOption>();
    }
    mach.hot_keys.insert(
        request.hot_key,
        [
            request.kind,
            request.zero,
            request.hot_key.0,
            request.option,
        ],
    );
    reply(done::<SetSymbolicHotKeyWithOption>())
}

/// `SetHotKey`: keep a hot key of the client's own, by the number it gave it. Nothing presses one yet.
pub(super) fn set_own_hot_key(mach: &mut MachConnection, request: SetHotKey) -> Answer {
    tracing::debug!(
        id = request.id.0,
        key = ?request.key,
        options = request.options.bits(),
        "SetHotKey: kept, no event is sent for it"
    );
    if !request.has_valid_modifiers() {
        return reply(status_reply(SetHotKey::ID, ReturnCode::CG_ILLEGAL_ARGUMENT));
    }
    if !mach.own_hot_keys.contains_key(&request.id)
        && mach.own_hot_keys.len() >= MAX_OWN_HOT_KEYS_PER_CONNECTION
    {
        return reply(status_reply(SetHotKey::ID, ReturnCode::CG_FAILURE));
    }
    mach.own_hot_keys.insert(request.id, request);
    reply(done::<SetHotKey>())
}

/// `RemoveHotKey`: forget a hot key of [`set_own_hot_key`].
pub(super) fn remove_own_hot_key(mach: &mut MachConnection, request: RemoveHotKey) -> Answer {
    if mach.own_hot_keys.remove(&request.id).is_none() {
        return reply(status_reply(RemoveHotKey::ID, ReturnCode::CG_RANGE_CHECK));
    }
    reply(done::<RemoveHotKey>())
}
