//! Runtime messaging through objc2 without hard-linking AppKit or QuartzCore.

use crate::darwin::Raw;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use std::ffi::CStr;
use std::ptr::null_mut;

pub use objc2::ffi::objc_msgSend;

pub fn class(name: &CStr) -> Raw {
    AnyClass::get(name).map_or(null_mut(), |class| {
        std::ptr::from_ref(class).cast_mut().cast()
    })
}

pub fn selector(name: &CStr) -> Sel {
    Sel::register(name)
}

/// Replace a live class method with an implementation of the same ABI.
///
/// # Safety
/// `implementation` must have the method's calling signature and stay valid for
/// the rest of the process.
#[allow(unsafe_code)]
pub unsafe fn replace_method(
    class_name: &CStr,
    method_name: &CStr,
    implementation: Imp,
) -> Option<Imp> {
    let method = AnyClass::get(class_name)?.instance_method(selector(method_name))?;
    Some(unsafe { method.set_implementation(implementation) })
}

#[derive(Clone)]
pub struct Object(Retained<AnyObject>);

// This wrapper only shares a retain token for CAContext across threads. The
// rendering path is responsible for serializing CoreAnimation access.
#[allow(unsafe_code)]
unsafe impl Send for Object {}

#[allow(unsafe_code)]
impl Object {
    /// Retain a borrowed Objective-C object.
    ///
    /// # Safety
    /// `object` must be null or a live Objective-C object.
    pub unsafe fn retain(object: Raw) -> Option<Self> {
        unsafe { Retained::retain(object.cast()) }.map(Self)
    }

    pub fn autorelease(self) -> Raw {
        Retained::autorelease_ptr(self.0).cast()
    }

    pub fn as_raw(&self) -> Raw {
        Retained::as_ptr(&self.0).cast_mut().cast()
    }
}

pub use objc2::runtime::{Bool, Imp as Implementation, Sel as Selector};

/// Send an Objective-C message with its specified Darwin ABI.
/// Supported results use the normal objc_msgSend return convention.
#[macro_export]
macro_rules! objc_send {
    ($obj:expr, $selector:expr, ($($arg:expr => $ty:ty),*) -> $ret:ty) => {{
        let call = std::mem::transmute::<
            *const (),
            unsafe extern "C" fn($crate::darwin::Raw, $crate::objc::Selector, $($ty),*) -> $ret,
        >($crate::objc::objc_msgSend as *const ());
        call($obj, $crate::objc::selector($selector), $($arg),*)
    }};
}
