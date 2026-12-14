//! The private LaunchServices calls behind process serial numbers.
//!
//! Signatures match the Big Sur 20G1443 exports.

use std::ptr::null_mut;

use crate::Unavailable;
use crate::cf;
use crate::darwin::Raw;
use crate::late::{late_bound, symbol};

/// `kLSDefaultSessionID`.
const CURRENT_SESSION: i32 = -2;

late_bound! {
    current_asn = c"_LSGetCurrentApplicationASN": unsafe extern "C" fn() -> Raw;
    front_application = c"_LSCopyFrontApplication": unsafe extern "C" fn(i32) -> Raw;
    asn_create = c"_LSASNCreate": unsafe extern "C" fn(Raw, u32, u32) -> Raw;
    copy_info_item = c"_LSCopyApplicationInformationItem":
        unsafe extern "C" fn(i32, Raw, Raw) -> Raw;
    extract_parts = c"_LSASNExtractHighAndLowParts":
        unsafe extern "C" fn(Raw, *mut u32, *mut u32) -> bool;
    compare_long = c"_LSCompareASNsLong": unsafe extern "C" fn(i32, u32, u32, u32, u32) -> i32;
    set_front = c"_LSSetFrontApplication": unsafe extern "C" fn(i32, Raw, Raw) -> i32;
    set_front_long = c"_LSSetFrontApplicationLong":
        unsafe extern "C" fn(i32, u32, u32, Raw) -> i32;
}

/// Read one of LaunchServices' exported key constants.
fn key(name: &'static std::ffi::CStr) -> Result<Raw, Unavailable> {
    let address = symbol(name)?.cast::<Raw>().as_ptr();
    // SAFETY: the symbol is an exported pointer-sized constant.
    let value = unsafe { *address };
    if value.is_null() {
        Err(Unavailable(name))
    } else {
        Ok(value)
    }
}

/// An application serial number object.
pub struct Asn(cf::Object);

impl Asn {
    /// The calling process's ASN.
    ///
    /// # Errors
    /// If LaunchServices is not loaded.
    pub fn current() -> Result<Option<Self>, Unavailable> {
        let current = current_asn()?;
        // SAFETY: takes no arguments.
        let asn = unsafe { current() };
        // SAFETY: the function returns null or a borrowed CF object that
        // LaunchServices keeps live.
        Ok(unsafe { cf::Object::retain(asn) }.map(Self))
    }

    /// The frontmost application's ASN.
    ///
    /// # Errors
    /// If LaunchServices is not loaded.
    pub fn front() -> Result<Option<Self>, Unavailable> {
        let copy = front_application()?;
        // SAFETY: takes the session ID by value.
        let asn = unsafe { copy(CURRENT_SESSION) };
        // SAFETY: a Copy function returns null or a +1 reference.
        Ok(unsafe { cf::Object::from_owned(asn) }.map(Self))
    }

    /// An ASN with the given high and low words.
    ///
    /// # Errors
    /// If LaunchServices is not loaded.
    pub fn new(high: u32, low: u32) -> Result<Option<Self>, Unavailable> {
        let create = asn_create()?;
        // SAFETY: a null allocator is the default one.
        let asn = unsafe { create(null_mut(), high, low) };
        // SAFETY: a Create function returns null or a +1 reference.
        Ok(unsafe { cf::Object::from_owned(asn) }.map(Self))
    }

    /// One item of the application's information.
    fn item(&self, name: &'static std::ffi::CStr) -> Result<Option<cf::Object>, Unavailable> {
        let copy = copy_info_item()?;
        let key = key(name)?;
        // SAFETY: the ASN and the key are live CF objects.
        let item = unsafe { copy(CURRENT_SESSION, self.0.as_raw(), key) };
        // SAFETY: a Copy function returns null or a +1 reference.
        Ok(unsafe { cf::Object::from_owned(item) })
    }

    /// The ASN under which LaunchServices registered this application.
    ///
    /// # Errors
    /// If LaunchServices is not loaded.
    pub fn registered(&self) -> Result<Option<Self>, Unavailable> {
        Ok(self.item(c"_kLSASNKey")?.map(Self))
    }

    /// The application's process ID.
    ///
    /// # Errors
    /// If LaunchServices is not loaded.
    pub fn pid(&self) -> Result<Option<i64>, Unavailable> {
        let item = self.item(c"_kLSPIDKey")?;
        // SAFETY: the item is a live CF object.
        Ok(item.and_then(|item| unsafe { cf::read_i64(item.as_raw()) }))
    }

    /// The `(high, low)` words, and whether LaunchServices reported success.
    ///
    /// # Errors
    /// If LaunchServices is not loaded.
    pub fn parts(&self) -> Result<(bool, u32, u32), Unavailable> {
        let extract = extract_parts()?;
        let (mut high, mut low) = (0, 0);
        // SAFETY: the ASN is live and both out pointers are valid.
        let ok = unsafe { extract(self.0.as_raw(), &mut high, &mut low) };
        Ok((ok, high, low))
    }

    /// Make this application frontmost and return the `OSStatus`.
    ///
    /// # Errors
    /// If LaunchServices is not loaded.
    pub fn set_front(&self) -> Result<i32, Unavailable> {
        let set = set_front()?;
        // SAFETY: the ASN is borrowed for the call, and a null dictionary is allowed.
        Ok(unsafe { set(CURRENT_SESSION, self.0.as_raw(), null_mut()) })
    }
}

/// Whether two `(high, low)` serial numbers name the same process (Big Sur
/// 0x7fff2082e276).
///
/// # Errors
/// If LaunchServices is not loaded.
pub fn same_process(a: (u32, u32), b: (u32, u32)) -> Result<bool, Unavailable> {
    let compare = compare_long()?;
    // SAFETY: takes the session ID and two serial numbers by value.
    Ok(unsafe { compare(CURRENT_SESSION, a.0, a.1, b.0, b.1) } == 0)
}

/// Make the process with these serial number words frontmost (Big Sur
/// 0x7fff20987161) and return the `OSStatus`.
///
/// # Errors
/// If LaunchServices is not loaded.
pub fn set_front_process(high: u32, low: u32) -> Result<i32, Unavailable> {
    let set = set_front_long()?;
    // SAFETY: takes integers by value, and a null dictionary is allowed.
    Ok(unsafe { set(CURRENT_SESSION, high, low, null_mut()) })
}
