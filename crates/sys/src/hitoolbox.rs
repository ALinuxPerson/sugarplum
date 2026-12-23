//! Text Input Sources, key translation and the Carbon menu bar.

use sugarplum_models::{KeyAction, KeyboardType, VirtualKeycode};

use crate::Unavailable;
use crate::cf;
use crate::darwin::Raw;
use crate::late::{late_bound, late_constant};

// HIToolbox is part of Carbon.
#[cfg(feature = "link-frameworks")]
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {}

late_bound! {
    uc_key_translate = c"UCKeyTranslate": unsafe extern "C" fn(
        *const u32, u16, u16, u32, u32, u32, *mut u32, usize, *mut usize, *mut u16,
    ) -> i32;
    source_list = c"TISCreateInputSourceList": unsafe extern "C" fn(Raw, u8) -> Raw;
    current_layout_source = c"TISCopyCurrentKeyboardLayoutInputSource":
        unsafe extern "C" fn() -> Raw;
    source_property = c"TISGetInputSourceProperty": unsafe extern "C" fn(Raw, Raw) -> Raw;
    enable_source = c"TISEnableInputSource": unsafe extern "C" fn(Raw) -> i32;
    select_source = c"TISSelectInputSource": unsafe extern "C" fn(Raw) -> i32;
}

late_constant! {
    source_id = c"kTISPropertyInputSourceID";
    layout_data = c"kTISPropertyUnicodeKeyLayoutData";
}

/// A `uchr` keyboard layout, copied from an input source.
///
/// Only [`InputSource::layout`] makes one, because `UCKeyTranslate` trusts the
/// offsets inside the data.
pub struct Layout(Vec<u32>);

impl Layout {
    /// The size of the copied data in bytes, rounded up to whole words.
    pub const fn len(&self) -> usize {
        self.0.len() * 4
    }

    /// Whether there is no data.
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The `uchr` data, padded with zeros to whole words.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|word| word.to_ne_bytes()).collect()
    }

    /// Translate a virtual key code with `UCKeyTranslate`.
    ///
    /// `dead_state` carries dead keys between calls. Returns how much of
    /// `buffer` was filled, or `None` if the translation failed.
    ///
    /// # Errors
    /// If the translation function is not loaded.
    pub fn translate(
        &self,
        key: Translation,
        dead_state: &mut u32,
        buffer: &mut [u16],
    ) -> Result<Option<usize>, Unavailable> {
        let translate = uc_key_translate()?;
        let mut length = 0;
        // SAFETY: the layout is HIToolbox's own `uchr` data, the out pointers
        // are valid and `buffer.len()` bounds the output.
        let status = unsafe {
            translate(
                self.0.as_ptr(),
                key.code.0,
                key.action.into(),
                key.modifiers,
                key.keyboard_type.0,
                u32::from(key.no_dead_keys),
                dead_state,
                buffer.len(),
                &mut length,
                buffer.as_mut_ptr(),
            )
        };
        Ok((status == 0 && length <= buffer.len()).then_some(length))
    }
}

/// What [`Layout::translate`] translates.
#[derive(Clone, Copy, Debug)]
pub struct Translation {
    /// The virtual key code.
    pub code: VirtualKeycode,
    /// What the key does.
    pub action: KeyAction,
    /// The Carbon modifier state shifted right by eight bits.
    pub modifiers: u32,
    /// The keyboard type.
    pub keyboard_type: KeyboardType,
    /// `kUCKeyTranslateNoDeadKeysMask`: a dead key gives its own character and leaves the dead
    /// state alone.
    pub no_dead_keys: bool,
}

/// A retained `TISInputSourceRef`.
pub struct InputSource(cf::Object);

impl InputSource {
    /// The current keyboard layout source.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn current() -> Result<Option<Self>, Unavailable> {
        let copy = current_layout_source()?;
        // SAFETY: takes no arguments.
        let source = unsafe { copy() };
        // SAFETY: a Copy function returns null or a +1 reference.
        Ok(unsafe { cf::Object::from_owned(source) }.map(Self))
    }

    /// Every source that is installed, enabled or not.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn installed() -> Result<Vec<Self>, Unavailable> {
        let create = source_list()?;
        // SAFETY: a null filter asks for every source.
        let list = unsafe { create(std::ptr::null_mut(), 1) };
        // SAFETY: a Create function returns null or a +1 reference.
        let list = unsafe { cf::Object::from_owned(list) };
        let items = list.as_ref().map(cf::items).unwrap_or_default();
        Ok(items.into_iter().map(Self).collect())
    }

    /// The first installed or installable source with this input source ID.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn with_id(id: &str) -> Result<Option<Self>, Unavailable> {
        let create = source_list()?;
        let key = source_id()?;
        // SAFETY: the constant is a live CFString.
        let Some(key) = (unsafe { cf::Object::retain(key) }) else {
            return Ok(None);
        };
        let filter = cf::dictionary(&[(&key, &cf::string(id))]);
        // SAFETY: the filter is a live dictionary.
        let list = unsafe { create(filter.as_raw(), 1) };
        // SAFETY: a Create function returns null or a +1 reference.
        let list = unsafe { cf::Object::from_owned(list) };
        Ok(list.as_ref().and_then(cf::first).map(Self))
    }

    /// Enable the source and return the `OSStatus`.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn enable(&self) -> Result<i32, Unavailable> {
        let enable = enable_source()?;
        // SAFETY: the source is live.
        Ok(unsafe { enable(self.0.as_raw()) })
    }

    /// Make this the current source and return the `OSStatus`.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn select(&self) -> Result<i32, Unavailable> {
        let select = select_source()?;
        // SAFETY: the source is live.
        Ok(unsafe { select(self.0.as_raw()) })
    }

    /// A borrowed property value, valid while the source is.
    fn property(&self, key: Raw) -> Result<Raw, Unavailable> {
        let property = source_property()?;
        // SAFETY: the source and the key are live.
        Ok(unsafe { property(self.0.as_raw(), key) })
    }

    /// The input source ID, such as `com.apple.keylayout.US`.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn id(&self) -> Result<Option<String>, Unavailable> {
        let value = self.property(source_id()?)?;
        // SAFETY: the property is null or a CF object owned by the source.
        Ok(unsafe { cf::read_string(value) })
    }

    /// The source's `uchr` layout data, if it has any.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn layout(&self) -> Result<Option<Layout>, Unavailable> {
        let value = self.property(layout_data()?)?;
        // SAFETY: the property is null or a CF object owned by the source.
        let bytes = unsafe { cf::copy_data(value) };
        Ok(bytes.map(|bytes| {
            let word = |chunk: &[u8]| {
                let mut word = [0; 4];
                word[..chunk.len()].copy_from_slice(chunk);
                u32::from_ne_bytes(word)
            };
            Layout(bytes.chunks(4).map(word).collect())
        }))
    }
}
