//! Apple's hot key routines: the symbolic hot keys, which are the system's keyboard shortcuts, and the hot keys an app asks
//! for itself.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    ExitSpecialKeyMode, GetSymbolicHotKeyRepresentation, GetSymbolicHotKeyRepresentationReply,
    GetSymbolicHotKeyValue, GetSymbolicHotKeyValueReply, GetSymbolicHotKeyValuesAndStates,
    GetSymbolicHotKeyValuesAndStatesReply, HotKeyState, HotKeyTrigger, IsSymbolicHotKeyEnabled,
    LAST_SYMBOLIC_HOT_KEY, RegisterForKey, RemoveHotKey, SetGlobalHotKeyOperatingMode, SetHotKey,
    SetSymbolicHotKeyEnabled, SetSymbolicHotKeyWithOption, SpecialKey,
};
use sugarplum_skylight_protocol::replies::WordsReply;

use crate::Backings;
use crate::limits::{MAX_HOT_KEYS_PER_CONNECTION, MAX_OWN_HOT_KEYS_PER_CONNECTION};
use crate::skylight::connection::helpers::stored_on_connection;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;

/// Turn a symbolic hot key on or off for the session. Apple's server also tells its clients of a change (notification `0x2f9`
/// for off, `0x2fa` for on), which this one does not.
impl Handler for SetSymbolicHotKeyEnabled {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self { hot_key, enabled } = self;
        if hot_key > LAST_SYMBOLIC_HOT_KEY {
            return Err(Reason::NoSymbolicHotKey(hot_key).with(ReturnCode::CG_RANGE_CHECK));
        }
        let changed = cx.server.hot_keys.set_enabled(hot_key, enabled);
        tracing::debug!(
            hot_key = hot_key.0,
            enabled,
            changed,
            "SetSymbolicHotKeyEnabled"
        );
        Ok(())
    }
}

impl Handler for IsSymbolicHotKeyEnabled {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let enabled = cx.server.hot_keys.is_enabled(self.hot_key);
        Ok(WordsReply::new([u32::from(enabled)]))
    }
}

/// How a symbolic hot key is pressed.
impl Handler for GetSymbolicHotKeyRepresentation {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let hot_key = self.hot_key;
        let representation = cx.server.symbolic_hot_key(hot_key)?;
        Ok(GetSymbolicHotKeyRepresentationReply {
            hot_key,
            representation,
        })
    }
}

/// The key a symbolic hot key is pressed with. One that is not pressed with a key has none.
impl Handler for GetSymbolicHotKeyValue {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let pressed = cx.server.symbolic_hot_key(self.hot_key)?;
        let HotKeyTrigger::Key(key) = pressed.trigger else {
            return Err(Reason::HotKeyWithoutKey(self.hot_key).with(ReturnCode::CG_RANGE_CHECK));
        };
        Ok(GetSymbolicHotKeyValueReply { key })
    }
}

/// The keys of several symbolic hot keys, whatever they are pressed with, and whether each is on.
impl Handler for GetSymbolicHotKeyValuesAndStates {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let mut unknown = self.hot_keys.iter().copied();
        if let Some(hot_key) = unknown.find(|&hot_key| hot_key > LAST_SYMBOLIC_HOT_KEY) {
            return Err(Reason::NoSymbolicHotKey(hot_key).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        let hot_keys = self
            .hot_keys
            .iter()
            .map(|&hot_key| {
                let enabled = cx.server.hot_keys.is_enabled(hot_key);
                cx.server
                    .symbolic_hot_key(hot_key)
                    .map(|representation| HotKeyState {
                        key: representation.trigger.as_key(),
                        enabled,
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(GetSymbolicHotKeyValuesAndStatesReply { hot_keys })
    }
}

/// One entry for each hot key id, so a repeat replaces it.
impl Handler for SetSymbolicHotKeyWithOption {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        if !app.hot_keys.contains_key(&self.hot_key)
            && app.hot_keys.len() >= MAX_HOT_KEYS_PER_CONNECTION
        {
            return Err(
                Reason::Limit("symbolic hot keys per connection").with(ReturnCode::CG_FAILURE)
            );
        }
        app.hot_keys.insert(self.hot_key, self);
        Ok(())
    }
}

/// Keep a hot key of the client's own, by the number it gave it. Nothing presses one yet.
impl Handler for SetHotKey {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        tracing::debug!(
            id = self.id.0,
            key = ?self.key,
            options = self.options.bits(),
            "SetHotKey: kept, no event is sent for it"
        );
        if !self.has_valid_modifiers() {
            return Err(Reason::HotKeyModifiers(self.id).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        if !app.own_hot_keys.contains_key(&self.id)
            && app.own_hot_keys.len() >= MAX_OWN_HOT_KEYS_PER_CONNECTION
        {
            return Err(Reason::Limit("hot keys per connection").with(ReturnCode::CG_FAILURE));
        }
        app.own_hot_keys.insert(self.id, self);
        Ok(())
    }
}

/// Forget a hot key of [`SetHotKey`].
impl Handler for RemoveHotKey {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let removed = cx.app()?.own_hot_keys.remove(&self.id);
        let removed = removed.ok_or(Reason::NoHotKey(self.id).with(ReturnCode::CG_RANGE_CHECK));
        removed.map(|_| ())
    }
}

/// Kept for the session. The checks come in the order of Apple's server.
impl Handler for RegisterForKey {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let Self { psn, key, register } = self;
        if key > SpecialKey::LAST {
            return Err(Reason::NoSpecialKey(key).with(ReturnCode::PARAM_ERR));
        }
        if cx.server.connections.application(psn).is_none() {
            return Err(Reason::NoProcess(psn).with(ReturnCode::PROC_NOT_FOUND));
        }
        if !register {
            if !cx.server.hot_keys.remove_special(key, psn) {
                return Err(
                    Reason::SpecialKeyNotHeld { key, psn }.with(ReturnCode::CG_INVALID_OPERATION)
                );
            }
            return Ok(());
        }
        if cx.server.application_of(cx.client) != Some(psn) {
            return Err(Reason::OtherProcess(psn).with(ReturnCode::CG_INVALID_OPERATION));
        }
        let registered = cx.server.hot_keys.register_special(key, psn, cx.client);
        registered.map_err(|holder| {
            Reason::SpecialKeyTaken { key, holder }.with(ReturnCode::CG_NONE_AVAILABLE)
        })
    }
}

/// No special key is ever pressed, so none has a mode to leave.
impl Handler for ExitSpecialKeyMode {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!(key = self.key.0, "ExitSpecialKeyMode: not acted on");
        Ok(())
    }
}

stored_on_connection! {
    SetGlobalHotKeyOperatingMode => |app, sent| app.hot_key_mode = sent.mode;
}
