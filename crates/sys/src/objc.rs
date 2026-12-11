//! Retained objects and method replacement through objc2.

use crate::darwin::Raw;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use std::ffi::CStr;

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
    let method = AnyClass::get(class_name)?.instance_method(Sel::register(method_name))?;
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
