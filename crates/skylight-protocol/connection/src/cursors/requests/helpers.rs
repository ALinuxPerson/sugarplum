//! The limits of the requests about cursors.

/// The most words of images one [`RegisterCursorImages`](crate::RegisterCursorImages) has, four for each:
/// `cmp esi, 0x100; ja` in `__XRegisterCursorImages`.
pub(super) const MAX_CURSOR_IMAGE_WORDS: usize = 0x100;
