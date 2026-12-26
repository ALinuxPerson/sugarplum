//! Apple's hot key routines: the symbolic hot keys, which are the system's keyboard shortcuts, and the hot keys an app asks
//! for itself.

use sugarplum_models::{ConnectionId, ReturnCode, SymbolicHotKey};
use sugarplum_skylight_protocol::connection::{
    GetSymbolicHotKeyRepresentation, GetSymbolicHotKeyRepresentationReply, GetSymbolicHotKeyValue,
    GetSymbolicHotKeyValueReply, GetSymbolicHotKeyValuesAndStates,
    GetSymbolicHotKeyValuesAndStatesReply, HotKeyRepresentation, HotKeyState, HotKeyTrigger,
    LAST_SYMBOLIC_HOT_KEY, RegisterForKey, RemoveHotKey, SetHotKey, SetSymbolicHotKeyEnabled,
    SetSymbolicHotKeyWithOption, SpecialKey,
};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::replies::done;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};

use super::helpers::refuse;
use crate::limits::{MAX_HOT_KEYS_PER_CONNECTION, MAX_OWN_HOT_KEYS_PER_CONNECTION};
use crate::skylight::helpers::{Answer, reply};
use crate::{AppConnection, Backings, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// `SetSymbolicHotKeyEnabled`: turn a symbolic hot key on or off for the session. Apple's server also tells its clients
    /// of a change (notification `0x2f9` for off, `0x2fa` for on), which this one does not.
    pub(crate) fn set_symbolic_hot_key_enabled(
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

    /// `GetSymbolicHotKeyRepresentation`: how a symbolic hot key is pressed.
    pub(crate) fn hot_key_representation(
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
    pub(crate) fn hot_key_value(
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

    /// `GetSymbolicHotKeyValuesAndStates`: the keys of several symbolic hot keys, whatever they are pressed with, and
    /// whether each is on.
    pub(crate) fn hot_key_values(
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
    pub(crate) fn register_for_key(
        &mut self,
        client: ConnectionId,
        request: RegisterForKey,
    ) -> Vec<u8> {
        let refuse = |code| status_reply(RegisterForKey::ID, code);
        let RegisterForKey { psn, key, register } = request;
        if key > SpecialKey::LAST {
            return refuse(ReturnCode::PARAM_ERR);
        }
        if self.connections.application(psn).is_none() {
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
        if self.connections.app(client).and_then(AppConnection::psn) != Some(psn) {
            return refuse(ReturnCode::CG_INVALID_OPERATION);
        }
        if holder.is_some_and(|holder| holder != psn) {
            return refuse(ReturnCode::CG_NONE_AVAILABLE);
        }
        self.session.special_keys.insert(key, (psn, client));
        done::<RegisterForKey>()
    }
}

/// `SetSymbolicHotKeyWithOption`: one entry for each hot key id, so a repeat replaces it.
pub(crate) fn set_hot_key(app: &mut AppConnection, request: SetSymbolicHotKeyWithOption) -> Answer {
    if !app.hot_keys.contains_key(&request.hot_key)
        && app.hot_keys.len() >= MAX_HOT_KEYS_PER_CONNECTION
    {
        return refuse::<SetSymbolicHotKeyWithOption>();
    }
    app.hot_keys.insert(request.hot_key, request);
    reply(done::<SetSymbolicHotKeyWithOption>())
}

/// `SetHotKey`: keep a hot key of the client's own, by the number it gave it. Nothing presses one yet.
pub(crate) fn set_own_hot_key(app: &mut AppConnection, request: SetHotKey) -> Answer {
    tracing::debug!(
        id = request.id.0,
        key = ?request.key,
        options = request.options.bits(),
        "SetHotKey: kept, no event is sent for it"
    );
    if !request.has_valid_modifiers() {
        return reply(status_reply(SetHotKey::ID, ReturnCode::CG_ILLEGAL_ARGUMENT));
    }
    if !app.own_hot_keys.contains_key(&request.id)
        && app.own_hot_keys.len() >= MAX_OWN_HOT_KEYS_PER_CONNECTION
    {
        return reply(status_reply(SetHotKey::ID, ReturnCode::CG_FAILURE));
    }
    app.own_hot_keys.insert(request.id, request);
    reply(done::<SetHotKey>())
}

/// `RemoveHotKey`: forget a hot key of [`set_own_hot_key`].
pub(crate) fn remove_own_hot_key(app: &mut AppConnection, request: RemoveHotKey) -> Answer {
    if app.own_hot_keys.remove(&request.id).is_none() {
        return reply(status_reply(RemoveHotKey::ID, ReturnCode::CG_RANGE_CHECK));
    }
    reply(done::<RemoveHotKey>())
}
