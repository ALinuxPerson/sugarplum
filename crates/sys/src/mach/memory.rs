//! Memory shared through memory entries, and counters for tests of what leaks.

use std::cell::Cell;
use std::marker::PhantomData;

use mach2::vm::{mach_make_memory_entry_64, mach_vm_map};
use mach2::vm_inherit::VM_INHERIT_NONE;
use mach2::vm_page_size::{vm_kernel_page_size, vm_page_size};
use mach2::vm_prot::{VM_PROT_NONE, VM_PROT_READ, VM_PROT_WRITE};
use mach2::vm_statistics::{VM_FLAGS_ANYWHERE, VM_MEMORY_MACH_MSG};
use sugarplum_models::PortName;

use super::rights::SendRight;
use super::{MachError, check, task};

unsafe extern "C" {
    fn mach_port_names(
        task: mach2::port::mach_port_t,
        names: *mut *mut u32,
        names_count: *mut u32,
        types: *mut *mut u32,
        types_count: *mut u32,
    ) -> mach2::kern_return::kern_return_t;
}

/// `MAP_MEM_NAMED_CREATE`: make a memory entry of fresh anonymous memory.
const MAP_MEM_NAMED_CREATE: i32 = 0x0002_0000;

/// How a client may map a memory object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// The client's mapping can be read and not written.
    ReadOnly,
    /// The client's mapping can be read and written.
    ReadWrite,
}

/// A read or write outside a [`MemoryObject`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{len} bytes at {offset} are outside the object of {size} bytes")]
pub struct OutOfBounds {
    /// Where the access starts.
    pub offset: usize,
    /// How long it is.
    pub len: usize,
    /// How big the object is.
    pub size: usize,
}

/// Pages of a memory entry mapped into this task, shared with whatever else maps the same entry. Not `Sync`: the
/// pages may change under a reader at any time, so a shared reference must not be shared between threads, and a write
/// needs `&mut`.
#[derive(Debug)]
pub struct Mapping {
    address: u64,
    size: usize,
    writable: bool,
    /// Makes the type `Send` and not `Sync`.
    not_sync: PhantomData<Cell<()>>,
}

impl Mapping {
    /// Map `size` bytes of `entry`, read-write if `writable` and read-only otherwise.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if the entry cannot be mapped that way or is smaller than `size`.
    pub fn map(entry: &SendRight, size: usize, writable: bool) -> Result<Self, MachError> {
        let protection = if writable {
            VM_PROT_READ | VM_PROT_WRITE
        } else {
            VM_PROT_READ
        };
        let mut address = 0;
        // SAFETY: `address` is a valid out pointer, and a fresh mapping of `size` bytes of the entry is
        // requested anywhere in this task.
        let code = unsafe {
            mach_vm_map(
                task(),
                &mut address,
                size as u64,
                0,
                VM_FLAGS_ANYWHERE,
                entry.name().0,
                0,
                0,
                protection,
                protection,
                VM_INHERIT_NONE,
            )
        };
        check("mach_vm_map", code)?;
        Ok(Self {
            address,
            size,
            writable,
            not_sync: PhantomData,
        })
    }

    /// The size in bytes.
    #[must_use]
    pub const fn size(&self) -> usize {
        self.size
    }

    const fn range(&self, offset: usize, len: usize) -> Result<(), OutOfBounds> {
        match offset.checked_add(len) {
            Some(end) if end <= self.size => Ok(()),
            _ => Err(OutOfBounds {
                offset,
                len,
                size: self.size,
            }),
        }
    }

    /// Copy `bytes` into the pages at `offset`.
    ///
    /// # Errors
    ///
    /// Returns [`OutOfBounds`] if the bytes do not fit.
    ///
    /// # Panics
    ///
    /// Panics if the mapping is read-only: writing would fault the process.
    pub fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), OutOfBounds> {
        assert!(self.writable, "a read-only mapping cannot be written");
        self.range(offset, bytes.len())?;
        let destination = (self.address as *mut u8).wrapping_add(offset);
        // SAFETY: the range is inside the mapping this value owns until it is dropped, which is writable, and the
        // exclusive borrow keeps this task's other threads out. Another task may write the same pages at the same
        // time, which is the point of shared memory, so the copy is a plain byte copy and no reference to the pages
        // outlives it.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), destination, bytes.len()) };
        Ok(())
    }

    /// Copy `len` bytes at `offset` out of the pages.
    ///
    /// # Errors
    ///
    /// Returns [`OutOfBounds`] if the range does not fit.
    pub fn read(&self, offset: usize, len: usize) -> Result<Vec<u8>, OutOfBounds> {
        self.range(offset, len)?;
        let mut bytes = vec![0; len];
        let source = (self.address as *const u8).wrapping_add(offset);
        // SAFETY: the range is inside the mapping this value owns until it is dropped, and the destination is a
        // fresh vector of `len` bytes. As in `write`, the copy is a plain byte copy.
        unsafe { std::ptr::copy_nonoverlapping(source, bytes.as_mut_ptr(), len) };
        Ok(bytes)
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: plain task, and the address and size of the mapping this value made and owns.
        let _ = unsafe { mach2::vm::mach_vm_deallocate(task(), self.address, self.size as u64) };
    }
}

/// Anonymous memory this task shares through a memory entry: the entry's send right, which clients get copies of, and
/// a read-write mapping of the same pages in this task.
///
/// A client that maps the entry sees the pages this object reads and writes. Dropping the object unmaps its pages and
/// gives up its right to the entry; a client's own mapping keeps the pages alive.
#[derive(Debug)]
pub struct MemoryObject {
    entry: SendRight,
    mapping: Mapping,
}

impl MemoryObject {
    /// Make an object of at least `size` bytes, zeroed, rounded up to whole pages.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if the entry cannot be made or mapped, or `size` cannot be rounded to pages.
    pub fn create(size: usize) -> Result<Self, MachError> {
        // SAFETY: libSystem initializes these statics before any code runs and never changes them afterwards.
        let page = unsafe { vm_page_size.max(vm_kernel_page_size) };
        let size = size
            .max(1)
            .checked_next_multiple_of(page)
            .ok_or(MachError::Malformed)?;
        let mut entry_size = size as u64;
        let mut entry = 0;
        // SAFETY: the out pointers are valid, the task port is this task's own, and a named create takes no
        // parent entry.
        let code = unsafe {
            mach_make_memory_entry_64(
                task(),
                &mut entry_size,
                0,
                MAP_MEM_NAMED_CREATE | VM_PROT_READ | VM_PROT_WRITE,
                &mut entry,
                0,
            )
        };
        check("mach_make_memory_entry_64", code)?;
        let entry = SendRight::adopt(PortName(entry));
        let mapping = Mapping::map(&entry, size, true)?;
        Ok(Self { entry, mapping })
    }

    /// The size in bytes, a whole number of pages.
    #[must_use]
    pub const fn size(&self) -> usize {
        self.mapping.size()
    }

    /// A send right to hand to a client: a new reference to the object's own entry for read-write, a read-only child
    /// entry of it for read-only. The caller moves it into a message, or drops it.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error if the right or the child entry cannot be made.
    pub fn client_entry(&self, access: Access) -> Result<SendRight, MachError> {
        match access {
            Access::ReadWrite => self.entry.clone_right(),
            Access::ReadOnly => {
                let mut size = self.size() as u64;
                let mut child = 0;
                // SAFETY: the out pointers are valid, the task port is this task's own, and the parent is the entry
                // this value owns; the child covers its whole size with read permission only.
                let code = unsafe {
                    mach_make_memory_entry_64(
                        task(),
                        &mut size,
                        0,
                        VM_PROT_READ,
                        &mut child,
                        self.entry.name().0,
                    )
                };
                check("mach_make_memory_entry_64(read-only)", code)?;
                Ok(SendRight::adopt(PortName(child)))
            }
        }
    }

    /// Copy `bytes` into the pages at `offset`.
    ///
    /// # Errors
    ///
    /// Returns [`OutOfBounds`] if the bytes do not fit.
    pub fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), OutOfBounds> {
        self.mapping.write(offset, bytes)
    }

    /// Copy `len` bytes at `offset` out of the pages.
    ///
    /// # Errors
    ///
    /// Returns [`OutOfBounds`] if the range does not fit.
    pub fn read(&self, offset: usize, len: usize) -> Result<Vec<u8>, OutOfBounds> {
        self.mapping.read(offset, len)
    }
}

/// How many port names this task has (receive, send, send-once, dead and port-set names alike): what a test compares
/// before and after to see that nothing was leaked.
///
/// # Errors
///
/// Returns the kernel's error if the names cannot be listed.
pub fn port_name_count() -> Result<usize, MachError> {
    let mut names = std::ptr::null_mut();
    let mut types = std::ptr::null_mut();
    let (mut name_count, mut type_count) = (0, 0);
    // SAFETY: valid out pointers and this task's own port; the kernel allocates both arrays in this task.
    let code = unsafe {
        mach_port_names(
            task(),
            &mut names,
            &mut name_count,
            &mut types,
            &mut type_count,
        )
    };
    check("mach_port_names", code)?;
    let page = |count: u32| count as u64 * size_of::<u32>() as u64;
    // SAFETY: plain task and the arrays the kernel just allocated with these sizes, which are not used again.
    let _ = unsafe { mach2::vm::mach_vm_deallocate(task(), names as u64, page(name_count)) };
    // SAFETY: as above, for the second array.
    let _ = unsafe { mach2::vm::mach_vm_deallocate(task(), types as u64, page(type_count)) };
    Ok(name_count as usize)
}

/// Whether Rosetta is translating this process. [`port_name_count`] can then count names that this
/// process's own code did not make.
#[must_use]
pub fn is_translated() -> bool {
    let mut translated: i32 = 0;
    let mut size = size_of::<i32>();
    // SAFETY: a NUL-terminated name, an out pointer to `size` bytes and no new value.
    let code = unsafe {
        libc::sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&raw mut translated).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    // An Intel Mac does not have the value, and the call fails.
    code == 0 && translated == 1
}

/// A memory region of this task, as the kernel describes it.
struct TaskRegion {
    start: u64,
    size: u64,
    /// `VM_PROT_NONE` for address space that is only reserved.
    protection: i32,
    /// `user_tag`, which says what made the region.
    tag: u32,
}

/// The first memory region at or after `address`.
fn region_from(address: u64) -> Option<TaskRegion> {
    use mach2::vm::mach_vm_region;
    /// `VM_REGION_EXTENDED_INFO` and its size in words.
    const FLAVOR: i32 = 13;
    const COUNT: u32 = 9;
    let mut start = address;
    let mut size = 0u64;
    // `vm_region_extended_info_data_t`: protection, user_tag, then seven more words (the last three are packed).
    let mut info = [0u32; 16];
    let mut count = COUNT;
    let mut object = 0;
    // SAFETY: valid out pointers; `info` is large enough for the structure this flavor fills, with its count.
    let code = unsafe {
        mach_vm_region(
            task(),
            &mut start,
            &mut size,
            FLAVOR,
            info.as_mut_ptr().cast(),
            &mut count,
            &mut object,
        )
    };
    (code == 0).then_some(TaskRegion {
        start,
        size,
        protection: info[0].cast_signed(),
        tag: info[1],
    })
}

/// Whether anything is mapped at `address` in this task: what a test asks to see that one region was released.
#[must_use]
pub fn is_mapped(address: u64) -> bool {
    region_from(address).is_some_and(|region| region.start <= address)
}

/// The size of this task's accessible memory regions that are untagged or tagged as Mach message memory, in bytes: what
/// a test compares before and after to see that no out-of-line region was leaked. Received regions are untagged on Big
/// Sur; on macOS 27 the larger ones have the message tag.
///
/// The figure does not move with the heap. The allocator's memory has other tags, and the address space it reserves
/// (untagged on arm64, and smaller as the heap grows) is not accessible.
#[must_use]
pub fn mapped_bytes() -> u64 {
    let mut total = 0u64;
    let mut address = 0u64;
    while let Some(region) = region_from(address) {
        if region.protection != VM_PROT_NONE && matches!(region.tag, 0 | VM_MEMORY_MACH_MSG) {
            total += region.size;
        }
        address = region.start.saturating_add(region.size);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_object_is_shared_through_its_entry_and_checks_bounds() {
        let _serial = crate::mach::exclusive();
        let mut object = MemoryObject::create(10).unwrap();
        assert!(object.size() >= 10 && object.size().is_multiple_of(4096));
        object.write(3, b"pattern").unwrap();
        // Map the entry a second time, as a client would, and see the same pages.
        let entry = object.client_entry(Access::ReadWrite).unwrap();
        let mut client = Mapping::map(&entry, object.size(), true).unwrap();
        assert_eq!(client.read(3, 7).unwrap(), b"pattern");
        object.write(0, b"abc").unwrap();
        assert_eq!(client.read(0, 3).unwrap(), b"abc");
        client.write(0, b"xyz").unwrap();
        assert_eq!(object.read(0, 10).unwrap(), b"xyzpattern");
        let size = object.size();
        assert!(object.write(size - 2, b"xyz").is_err());
        assert!(object.read(size, 1).is_err());
        assert!(object.read(usize::MAX, 2).is_err());
        assert!(MemoryObject::create(usize::MAX).is_err());
    }

    #[test]
    fn a_read_only_entry_cannot_be_mapped_writable_and_a_read_write_one_can() {
        let _serial = crate::mach::exclusive();
        let mut object = MemoryObject::create(10).unwrap();
        object.write(0, b"visible").unwrap();
        let read_only = object.client_entry(Access::ReadOnly).unwrap();
        assert!(Mapping::map(&read_only, object.size(), true).is_err());
        let view = Mapping::map(&read_only, object.size(), false).unwrap();
        assert_eq!(view.read(0, 7).unwrap(), b"visible");
        object.write(0, b"changed").unwrap();
        assert_eq!(
            view.read(0, 7).unwrap(),
            b"changed",
            "a read-only client sees the server's writes"
        );
        let read_write = object.client_entry(Access::ReadWrite).unwrap();
        assert!(Mapping::map(&read_write, object.size(), true).is_ok());
    }
}
