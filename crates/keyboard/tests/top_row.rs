//! [`KeyTranslation::top_row`] on a made-up layout. `key_layouts.rs` checks it on real ones.

#[path = "support/synthetic_layout.rs"]
mod synthetic_layout;

use sugarplum_keyboard::KeyTranslation;
use synthetic_layout::{Q, synthetic_layout};

/// The made-up layout with another entry for Q in the table without modifiers.
fn layout_with_q(entry: u16) -> Vec<u8> {
    let mut layout = synthetic_layout();
    let offset = |at: usize| u32::from_le_bytes(layout[at..at + 4].try_into().unwrap()) as usize;
    let q = offset(offset(24) + 8) + usize::from(Q) * 2;
    assert_eq!(layout[q..q + 2], u16::from(b'q').to_le_bytes());
    layout[q..q + 2].copy_from_slice(&entry.to_le_bytes());
    layout
}

fn top_row(layout: &[u8]) -> String {
    let mut translation = KeyTranslation::default();
    translation.set_table(layout).unwrap();
    translation.top_row()
}

#[test]
fn the_top_row_has_a_dash_for_a_key_that_shows_nothing() {
    // The layout has Q, E, U and `[`, and nothing on the others.
    assert_eq!(top_row(&synthetic_layout()), "q-e---u---");
    for (entry, what) in [
        (0x4003, "a dead key"),
        (0x20, "a space"),
        (0x11, "a control character"),
        (0x4000 | 63, "a state record that is missing"),
        (0xffff, "no character"),
    ] {
        assert_eq!(top_row(&layout_with_q(entry)), "--e---u---", "{what}");
    }
    assert_eq!(top_row(&layout_with_q(0x8000)), "ch-e---u---", "a sequence");
    assert_eq!(top_row(&layout_with_q(0x0439)), "й-e---u---");
}

#[test]
fn a_session_without_a_layout_has_only_dashes() {
    let mut translation = KeyTranslation::default();
    assert_eq!(translation.top_row(), "----------");
    translation.set_table(&synthetic_layout()).unwrap();
    // The keys then fall back to the first layout sent, but it is not the one the latest table asked for.
    translation.set_table(&[]).unwrap();
    assert_eq!(translation.top_row(), "----------");
    translation.set_table(&synthetic_layout()).unwrap();
    assert!(translation.set_table(&[1, 2, 3]).is_err());
    assert_eq!(translation.top_row(), "----------");
}
