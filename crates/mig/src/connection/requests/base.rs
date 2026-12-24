//! The limits of the hot key requests.

use sugarplum_models::SymbolicHotKey;

/// The highest symbolic hot key id the stubs of the symbolic hot key routines know.
pub const LAST_SYMBOLIC_HOT_KEY: SymbolicHotKey = SymbolicHotKey(0xbd);

/// The most hot keys one [`GetSymbolicHotKeyValuesAndStates`](crate::connection::GetSymbolicHotKeyValuesAndStates) asks about: the stub takes a count up to `0x100`.
pub const MAX_ASKED_HOT_KEYS: usize = 0x100;
