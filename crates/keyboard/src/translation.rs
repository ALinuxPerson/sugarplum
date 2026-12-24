//! What a key types: the character fields of the key events Apple's SkyLight clients get.
//!
//! WindowServer translates each key once, before it delivers the event, with one keyboard layout for the whole session:
//! the last one any client sent in `SetKeyTranslationTable`. The rules are those of `CGSInternalKeyEventTranslate` in
//! Big Sur 20G1443's SkyLight, described in `docs/internals/windowserver-mig.md`.

use sugarplum_models::{EventFlags, KEYBOARD_TYPE, KeyAction, VirtualKeycode};

use crate::keymap::Key;
use crate::uchr::{CarbonModifiers, DeadKeyState, Keystroke, Layout, LayoutError, TranslateError};

/// Field 76 for characters from a layout or of a special key.
const CHARACTER_SET: u16 = 0xfc;
/// The most UTF-16 units an event carries.
const MAX_TEXT: usize = 20;
/// The modifiers that count for field 78.
const PLAIN_MODIFIERS: CarbonModifiers = CarbonModifiers::SHIFT.union(CarbonModifiers::CAPS_LOCK);

bitflags::bitflags! {
    /// Which character fields a Quartz event has (field 80).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct KeyContents: u32 {
        /// Fields 76 to 78, from a layout or of a special key.
        const CHARACTERS = 2;
        /// The text and the dead-key state, fields 81 and 82.
        const TEXT = 8;
        /// There was no layout: the characters are a US keyboard's.
        const US_KEYBOARD = 0x20;
    }
}

/// The part of a key event that depends on the keyboard layout. The field numbers are those of a Quartz event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyCharacters {
    /// The event's flags (field 59), which some keys change.
    pub flags: EventFlags,
    /// Field 76.
    pub character_set: u16,
    /// The character with every modifier (field 77).
    pub character: u16,
    /// The character with only Shift and Caps Lock (field 78).
    pub plain_character: u16,
    /// Which of the others are set (field 80).
    pub contents: KeyContents,
    /// The dead-key state after the key (field 81).
    pub dead_state: DeadKeyState,
    /// What the key types (field 82), at most 20 UTF-16 units.
    pub text: Vec<u16>,
}

impl KeyCharacters {
    /// No characters: a modifier key's.
    pub fn none(flags: EventFlags) -> Self {
        Self {
            flags,
            ..Self::default()
        }
    }
}

/// The session's keyboard layout and pending dead key.
#[derive(Debug, Default)]
pub struct KeyTranslation {
    /// The layout of the latest `SetKeyTranslationTable`.
    session: Option<Layout>,
    /// The first usable layout any client sent, for when the session has none.
    default: Option<Layout>,
    /// The state the last key left. Apple's server also resets it when a key comes from another type of keyboard; ours
    /// has one keyboard type.
    dead_state: DeadKeyState,
}

impl KeyTranslation {
    /// Replace the session's layout. No bytes clear it.
    ///
    /// # Errors
    ///
    /// If the layout cannot be used. The session then has none, as Apple's server drops a layout that fails.
    pub fn set_table(&mut self, table: &[u8]) -> Result<(), LayoutError> {
        self.session = None;
        if table.is_empty() {
            return Ok(());
        }
        let layout = Layout::parse(table)?;
        if self.default.is_none() {
            self.default = Some(layout.clone());
        }
        self.session = Some(layout);
        Ok(())
    }

    /// Translate a key that is not a modifier, as it goes down or up. `flags` are the modifiers' event flags.
    ///
    /// Without a usable layout the characters are a US keyboard's. A layout that the key shows to be damaged is dropped.
    pub fn translate(&mut self, key: &Key, down: bool, flags: EventFlags) -> KeyCharacters {
        /// Translate with a layout.
        fn with_layout(
            layout: &Layout,
            code: VirtualKeycode,
            action: KeyAction,
            flags: EventFlags,
            dead_state: &mut DeadKeyState,
        ) -> Result<KeyCharacters, LayoutError> {
            let working = working_flags(flags);
            let all = CarbonModifiers::from(working);
            let stroke = |modifiers, dead_keys| Keystroke {
                code,
                action,
                modifiers,
                keyboard_type: KEYBOARD_TYPE,
                dead_keys,
            };
            // One character, without dead keys and apart from the pending one: 0 for none. The error says that the key
            // types more than one, whose first is there all the same.
            let one = |modifiers| {
                let mut character = [0];
                let typed = layout.translate(
                    stroke(modifiers, false),
                    &mut DeadKeyState::default(),
                    &mut character,
                );
                match typed {
                    Ok(_) => Ok((character[0], true)),
                    Err(TranslateError::BufferTooSmall) => Ok((character[0], false)),
                    Err(TranslateError::Layout(error)) => Err(error),
                }
            };
            let mut characters = match special_key(code, flags) {
                Some(special) => special,
                None => match one(all)? {
                    (character, true) => KeyCharacters {
                        flags,
                        character_set: CHARACTER_SET,
                        character: with_control(character, working),
                        plain_character: one(all & PLAIN_MODIFIERS)?.0,
                        contents: KeyContents::CHARACTERS,
                        ..KeyCharacters::default()
                    },
                    // Big Sur leaves the three fields alone when a key types more than one unit.
                    (_, false) => KeyCharacters::none(flags),
                },
            };

            let mut text = [0; MAX_TEXT];
            let length = match layout.translate(stroke(all, true), dead_state, &mut text) {
                Ok(length) => length,
                Err(TranslateError::BufferTooSmall) => MAX_TEXT,
                Err(TranslateError::Layout(error)) => return Err(error),
            };
            characters.text = text[..length].to_vec();
            characters.dead_state = *dead_state;
            characters.contents |= KeyContents::TEXT;
            Ok(characters)
        }

        /// The characters for a session without a layout: a US keyboard's, and no text.
        fn us_keyboard(key: &Key, flags: EventFlags) -> KeyCharacters {
            let working = working_flags(flags);
            let character = key.us_character(
                working.contains(EventFlags::SHIFT),
                working.contains(EventFlags::ALPHA_SHIFT),
            );
            let mut characters = special_key(key.code, flags).unwrap_or_else(|| KeyCharacters {
                flags,
                character: with_control(character, working),
                plain_character: character,
                ..KeyCharacters::default()
            });
            characters.contents |= KeyContents::US_KEYBOARD;
            characters
        }

        let action = if down { KeyAction::Down } else { KeyAction::Up };
        let flags = flags | key.extra;
        // A layout that turns out to be damaged is dropped, and the key is tried again without it.
        for slot in [&mut self.session, &mut self.default] {
            let Some(layout) = slot else { continue };
            match with_layout(layout, key.code, action, flags, &mut self.dead_state) {
                Ok(characters) => return characters,
                Err(error) => {
                    tracing::warn!(%error, code = key.code.0, "a damaged key translation table is dropped");
                    *slot = None;
                }
            }
        }
        us_keyboard(key, flags)
    }
}

/// The flags that count for the translation: Command turns Caps Lock off.
const fn working_flags(flags: EventFlags) -> EventFlags {
    if flags.contains(EventFlags::COMMAND) {
        flags.difference(EventFlags::ALPHA_SHIFT)
    } else {
        flags
    }
}

/// The fields 76 to 78 and the flags of a key that has a fixed character whatever the layout says, or `None`.
fn special_key(code: VirtualKeycode, flags: EventFlags) -> Option<KeyCharacters> {
    // AppKit's characters for keys that type none (`NSUpArrowFunctionKey` and so on).
    let character = match code.0 {
        0x33 => 0x7f,
        0x40 => 0xf714,
        0x47 => 0xf739,
        0x4f => 0xf715,
        0x50 => 0xf716,
        0x60 => 0xf708,
        0x61 => 0xf709,
        0x62 => 0xf70a,
        0x63 => 0xf706,
        0x64 => 0xf70b,
        0x65 => 0xf70c,
        0x67 => 0xf70e,
        0x69 => 0xf710,
        0x6a => 0xf713,
        0x6b => 0xf711,
        0x6d => 0xf70d,
        0x6f => 0xf70f,
        0x71 => 0xf712,
        0x72 => 0xf746,
        0x73 => 0xf729,
        0x74 => 0xf72c,
        0x75 => 0xf728,
        0x76 => 0xf707,
        0x77 => 0xf72b,
        0x78 => 0xf705,
        0x79 => 0xf72d,
        0x7a => 0xf704,
        0x7b => 0xf702,
        0x7c => 0xf703,
        0x7d => 0xf701,
        0x7e => 0xf700,
        _ => return None,
    };
    let mut flags = working_flags(flags);
    // Backspace has a character of its own, so it is no function key.
    if character != 0x7f {
        flags |= EventFlags::SECONDARY_FN;
    }
    Some(KeyCharacters {
        flags,
        character_set: CHARACTER_SET,
        character,
        plain_character: character,
        contents: KeyContents::CHARACTERS,
        ..KeyCharacters::default()
    })
}

/// What Control and Shift make of a character that the layout gave: Shift-Tab is 25 (back tab), and Control turns a letter
/// and some signs into control codes.
fn with_control(character: u16, flags: EventFlags) -> u16 {
    const TAB: u16 = 9;
    const BACK_TAB: u16 = 0x19;
    if character == TAB && flags.contains(EventFlags::SHIFT) {
        return BACK_TAB;
    }
    match u8::try_from(character) {
        Ok(
            b'a'..=b'z'
            | b'A'..=b'Z'
            | b' '
            | b'-'
            | b'['
            | b'\\'
            | b']'
            | b'_'
            | b'{'
            | b'|'
            | b'}',
        ) if flags.contains(EventFlags::CONTROL) => character & 0x1f,
        _ => character,
    }
}
