//! Text Input Sources, key translation and the Carbon menu bar.

use crate::Unavailable;
use crate::cf;
use crate::darwin::Raw;
use crate::late::{late_bound, symbol};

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
    menu_title_bounds_get = c"_GetMenuTitleBounds":
        unsafe extern "C" fn(Raw, Raw, *mut [i16; 4]) -> i32;
}

/// Read one of HIToolbox's exported `CFStringRef` constants.
fn constant(name: &'static std::ffi::CStr) -> Result<Raw, Unavailable> {
    let address = symbol(name)?.cast::<Raw>().as_ptr();
    // SAFETY: the symbol is an exported pointer-sized constant.
    let value = unsafe { *address };
    if value.is_null() {
        Err(Unavailable(name))
    } else {
        Ok(value)
    }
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

    /// Translate a virtual key code with `UCKeyTranslate`.
    ///
    /// `modifiers` is the Carbon modifier state shifted right by eight bits, and
    /// `dead_state` carries dead keys between calls. Returns how much of
    /// `buffer` was filled, or `None` if the translation failed.
    ///
    /// # Errors
    /// If the translation function is not loaded.
    pub fn translate(
        &self,
        key: u16,
        down: bool,
        modifiers: u32,
        keyboard_type: u32,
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
                key,
                u16::from(!down),
                modifiers,
                keyboard_type,
                u32::from(!down),
                dead_state,
                buffer.len(),
                &mut length,
                buffer.as_mut_ptr(),
            )
        };
        Ok((status == 0 && length <= buffer.len()).then_some(length))
    }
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

    /// The first installed or installable source with this input source ID.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn with_id(id: &str) -> Result<Option<Self>, Unavailable> {
        let create = source_list()?;
        let key = constant(c"kTISPropertyInputSourceID")?;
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
    fn property(&self, key: &'static std::ffi::CStr) -> Result<Raw, Unavailable> {
        let property = source_property()?;
        let key = constant(key)?;
        // SAFETY: the source and the key are live.
        Ok(unsafe { property(self.0.as_raw(), key) })
    }

    /// The input source ID, such as `com.apple.keylayout.US`.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn id(&self) -> Result<Option<String>, Unavailable> {
        let value = self.property(c"kTISPropertyInputSourceID")?;
        // SAFETY: the property is null or a CF object owned by the source.
        Ok(unsafe { cf::read_string(value) })
    }

    /// The source's `uchr` layout data, if it has any.
    ///
    /// # Errors
    /// If Text Input Sources is not loaded.
    pub fn layout(&self) -> Result<Option<Layout>, Unavailable> {
        let value = self.property(c"kTISPropertyUnicodeKeyLayoutData")?;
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

/// The global `[top, left, bottom, right]` of a menu's title in the current bar.
///
/// Big Sur HIToolbox `_GetMenuTitleBounds` (0x7fff28a2e127) takes the current
/// bar (NULL), a borrowed `MenuRef` and a QuickDraw `Rect`.
///
/// # Safety
/// `menu` must be a live `MenuRef`.
pub(crate) unsafe fn menu_title_bounds(menu: Raw) -> Option<[i16; 4]> {
    let bounds = menu_title_bounds_get().ok()?;
    let mut rect = [0i16; 4];
    // SAFETY: the caller guarantees the menu, and `rect` is a valid out pointer.
    let status = unsafe { bounds(std::ptr::null_mut(), menu, &mut rect) };
    (status == 0).then_some(rect)
}
