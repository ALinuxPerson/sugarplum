//! The requests about hot keys.

mod helpers;
mod impls;

use sugarplum_models::{ProcessSerialNumber, SymbolicHotKey};
use sugarplum_skylight_protocol_base::body::List;
use sugarplum_skylight_protocol_base::replies::WordsReply;
use sugarplum_skylight_protocol_base::request;

use super::{
    GetSymbolicHotKeyRepresentationReply, GetSymbolicHotKeyValueReply,
    GetSymbolicHotKeyValuesAndStatesReply, HotKeyId, HotKeyMode, HotKeyOptions, KeyEquivalent,
    SpecialKey,
};

pub use helpers::*;

request! {
    /// `SetSymbolicHotKeyWithOption` (29409): enable or disable a symbolic hot key.
    ///
    /// - **Reply:** a status.
    /// - **Samples:** 56. The kind is 2 to 5, the hot key `0xa3`, `0xa4`, `0xaf`, `0xb0` or `0xbd`, and the option 0 or
    ///   1.
    ///
    /// The hot keys are Big Sur's `CGSSymbolicHotKey` numbers. The meanings of the words are from the names and are not
    /// confirmed.
    #[derive(Copy, Eq)]
    SetSymbolicHotKeyWithOption = 29409 -> () {
        /// Not understood: 2 to 5.
        kind: u32,
        /// Not understood: 0.
        zero: u32,
        /// The hot key.
        hot_key: SymbolicHotKey,
        /// Not understood: 0 or 1.
        option: u32,
    }
}

request! {
    /// `IsSymbolicHotKeyEnabled` (29813): whether a symbolic hot key is enabled.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word: 1, or 0 for a
    ///   disabled key and for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    /// - **Samples:** 29, of ids `0xa4` and `0x3c`.
    #[derive(Copy)]
    IsSymbolicHotKeyEnabled = 29813 -> WordsReply<Self, 1> {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `SetSymbolicHotKeyEnabled` (29814): turn a symbolic hot key on or off for the whole session.
    ///
    /// - **Request:** session port.
    /// - **Reply:** a status: 1007 for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    /// - **Samples:** 8, all turning `0x9c` off.
    #[derive(Copy)]
    SetSymbolicHotKeyEnabled = 29814 -> () {
        /// The hot key.
        hot_key: SymbolicHotKey,
        /// Whether it is on.
        enabled: bool,
    }
}

request! {
    /// `GetSymbolicHotKeyRepresentation` (29822): what a symbolic hot key is pressed with.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`GetSymbolicHotKeyRepresentationReply`](super::GetSymbolicHotKeyRepresentationReply), or status
    ///   1007 alone for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    /// - **Samples:** 24, all of id `0xa4`.
    #[derive(Copy)]
    GetSymbolicHotKeyRepresentation = 29822 -> GetSymbolicHotKeyRepresentationReply {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `GetSymbolicHotKeyValue` (29811): the key a symbolic hot key is pressed with.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`GetSymbolicHotKeyValueReply`](super::GetSymbolicHotKeyValueReply), or status 1007 for an id above
    ///   [`LAST_SYMBOLIC_HOT_KEY`] and for a hot key that is not a key
    ///   ([`HotKeyTrigger::Key`](super::HotKeyTrigger::Key)).
    /// - **Samples:** 30.
    #[derive(Copy, Eq)]
    GetSymbolicHotKeyValue = 29811 -> GetSymbolicHotKeyValueReply {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `GetSymbolicHotKeyValuesAndStates` (29815): the keys of several symbolic hot keys and whether each is enabled.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`GetSymbolicHotKeyValuesAndStatesReply`](super::GetSymbolicHotKeyValuesAndStatesReply), or status
    ///   1001 if any id is above [`LAST_SYMBOLIC_HOT_KEY`].
    /// - **Samples:** 12, each of 15 ids.
    #[derive(Eq)]
    GetSymbolicHotKeyValuesAndStates = 29815 -> GetSymbolicHotKeyValuesAndStatesReply {
        /// The hot keys.
        hot_keys: Vec<SymbolicHotKey> as List<MAX_ASKED_HOT_KEYS>,
    }
}

request! {
    /// `SetHotKey` (29400): ask for an event whenever a key is pressed, whichever app has the keyboard.
    ///
    /// - **Reply:** a status: 1001 for modifiers that are none a hot key can have ([`Self::has_valid_modifiers`]).
    /// - **Samples:** 6 in `goal27-mig-menu3`, the recording of Calculator's menu: Control-F4 and Control-F6 while a
    ///   menu is open.
    #[derive(Copy, Eq)]
    SetHotKey = 29400 -> () {
        /// The client's number for it. One that it has already set is replaced.
        id: HotKeyId,
        /// The key.
        key: KeyEquivalent,
        /// None in every sample.
        options: HotKeyOptions,
    }
}

request! {
    /// `RemoveHotKey` (29403): take back a hot key of [`SetHotKey`].
    ///
    /// - **Reply:** a status: 1007 for a number the connection has not set.
    /// - **Samples:** 6 in `goal27-mig-menu3`, when the menu closes.
    #[derive(Copy, Eq)]
    RemoveHotKey = 29403 -> () {
        /// The client's number for it.
        id: HotKeyId,
    }
}

request! {
    /// `RegisterForKey` (29344): become the process that a special key is for, or stop being it.
    ///
    /// - **Reply:** a status: -600 for a process with no application, -50 for a key past [`SpecialKey::LAST`], 1010 for
    ///   a process that is not the sender's or does not have the key it gives back, and 1011 for a key that another
    ///   process has.
    /// - **Samples:** 4 in `goal27-mig-dock`.
    #[derive(Copy, Eq)]
    RegisterForKey = 29344 -> () {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The key: Dock registers for 1 and 2.
        key: SpecialKey,
        /// Whether to register, true in every sample, or to give the key back.
        register: bool,
    }
}

request! {
    /// `SetGlobalHotKeyOperatingMode` (29410): which hot keys work while this connection says so.
    ///
    /// - **Reply:** a status, 0.
    /// - **Samples:** 2 in `goal27-mig-dock`. Dock sends 2 when the app switcher opens and 0 when it closes.
    #[derive(Copy, Eq)]
    SetGlobalHotKeyOperatingMode = 29410 -> () {
        /// The mode.
        mode: HotKeyMode,
    }
}

request! {
    /// `ExitSpecialKeyMode` (29348): end the mode a special key is in.
    ///
    /// - **Reply:** none. The status is 0 whatever the server makes of it.
    /// - **Samples:** 1 in `goal27-mig-dock`. Dock sends it when the app switcher closes.
    #[derive(Copy, Eq)]
    ExitSpecialKeyMode = 29348 -> () {
        /// The key, or [`SpecialKey::ANY`], as in the sample.
        key: SpecialKey,
    }
}
