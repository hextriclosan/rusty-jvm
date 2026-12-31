//! Addresses that are reserved in one piece, of which the memory is made as it is needed.
//!
//! A process has far more addresses than memory. So something that can get large, and must not
//! move, takes the addresses for the most that it can ever be, and the memory for what it is. To
//! reserve addresses costs nothing: the system counts no memory for them, not even where it
//! promises no more than it has.
//!
//! On Linux and macOS all of the piece can be read from the start on, and what was not made
//! reads as zeros. On Windows such a read is an access violation: whoever reads asks first how
//! much was made.

use std::io;

/// A piece of addresses that is this process' own, given back when it is dropped.
#[derive(Debug)]
pub(super) struct Reserved {
    first: *mut u8,
    bytes: usize,
}

// SAFETY: a piece of addresses is no thread's own. Who reads and writes it when is for the owner
// to say.
unsafe impl Send for Reserved {}
// SAFETY: as above.
unsafe impl Sync for Reserved {}

impl Reserved {
    /// Reserves `bytes` bytes, which are a multiple of the size of a page.
    ///
    /// # Panics
    ///
    /// If the system does not give them, as under a limit of the addresses of a process
    /// (`ulimit -v`).
    pub(super) fn new(bytes: usize) -> Self {
        let first = system::reserve(bytes).unwrap_or_else(|error| {
            panic!("cannot reserve {bytes} bytes of addresses for the heap: {error}")
        });
        Self { first, bytes }
    }

    /// Where the first byte is.
    pub(super) fn first(&self) -> *mut u8 {
        self.first
    }

    /// Has the `bytes` bytes from the byte `from` on be memory that can be written: zeros, of which
    /// the system gives the pages as they are first written to. Both are a multiple of the size of
    /// a page.
    ///
    /// # Panics
    ///
    /// If they are not in the piece, or the system has no memory for them.
    pub(super) fn make(&self, from: usize, bytes: usize) {
        assert!(from.checked_add(bytes).is_some_and(|end| end <= self.bytes));
        // SAFETY: the bytes are in the piece, which is this one's.
        let made = unsafe { system::make(self.first.add(from), bytes) };
        made.unwrap_or_else(|error| panic!("no memory for {bytes} bytes of the heap: {error}"));
    }
}

impl Drop for Reserved {
    fn drop(&mut self) {
        // SAFETY: `reserve` gave this piece, and nobody has it anymore.
        unsafe { system::give_back(self.first, self.bytes) };
    }
}

#[cfg(unix)]
mod system {
    use super::io;
    use nix::libc;
    use std::ptr;

    /// Pages that can only be read are counted as no memory, however the system counts.
    pub(super) fn reserve(bytes: usize) -> io::Result<*mut u8> {
        let flags = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE;
        // SAFETY: a new piece of addresses, wherever the system has it.
        let first = unsafe { libc::mmap(ptr::null_mut(), bytes, libc::PROT_READ, flags, -1, 0) };
        match first {
            libc::MAP_FAILED => Err(io::Error::last_os_error()),
            first => Ok(first.cast()),
        }
    }

    /// # Safety
    ///
    /// The bytes are of a piece that [`reserve`] gave.
    pub(super) unsafe fn make(first: *mut u8, bytes: usize) -> io::Result<()> {
        let access = libc::PROT_READ | libc::PROT_WRITE;
        // SAFETY: pages of a piece that is this process' own, by the contract.
        match unsafe { libc::mprotect(first.cast(), bytes, access) } {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// # Safety
    ///
    /// [`reserve`] gave the piece, and nobody reads or writes it from here on.
    pub(super) unsafe fn give_back(first: *mut u8, bytes: usize) {
        // SAFETY: by the contract.
        unsafe { libc::munmap(first.cast(), bytes) };
    }
}

#[cfg(windows)]
mod system {
    use super::io;
    use std::ptr;
    use winapi::um::memoryapi::{VirtualAlloc, VirtualFree};
    use winapi::um::winnt::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE};

    pub(super) fn reserve(bytes: usize) -> io::Result<*mut u8> {
        // SAFETY: a new piece of addresses, wherever the system has it.
        let first = unsafe { VirtualAlloc(ptr::null_mut(), bytes, MEM_RESERVE, PAGE_NOACCESS) };
        match first.is_null() {
            true => Err(io::Error::last_os_error()),
            false => Ok(first.cast()),
        }
    }

    /// # Safety
    ///
    /// The bytes are of a piece that [`reserve`] gave.
    pub(super) unsafe fn make(first: *mut u8, bytes: usize) -> io::Result<()> {
        // SAFETY: pages of a piece that is this process' own, by the contract.
        let made = unsafe { VirtualAlloc(first.cast(), bytes, MEM_COMMIT, PAGE_READWRITE) };
        match made.is_null() {
            true => Err(io::Error::last_os_error()),
            false => Ok(()),
        }
    }

    /// # Safety
    ///
    /// [`reserve`] gave the piece, and nobody reads or writes it from here on.
    pub(super) unsafe fn give_back(first: *mut u8, _: usize) {
        // SAFETY: by the contract. A piece is given back whole, with no size.
        unsafe { VirtualFree(first.cast(), 0, MEM_RELEASE) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A multiple of the size of a page on every machine.
    const STEP: usize = 1 << 20;

    #[test]
    fn should_make_memory_of_addresses_where_it_is_asked_to() {
        // sixteen gigabytes, of which two pieces of a megabyte are made
        let reserved = Reserved::new(1 << 34);
        let last = (1 << 34) - STEP;
        for from in [0, last] {
            reserved.make(from, STEP);
            for at in [from, from + STEP - 1] {
                // SAFETY: a byte that was made, which nobody else has.
                unsafe {
                    let byte = reserved.first().add(at);
                    assert_eq!(byte.read(), 0);
                    byte.write(7);
                    assert_eq!(byte.read(), 7);
                }
            }
        }
        // what is made once more keeps what it has
        reserved.make(last, STEP);
        // SAFETY: as above.
        assert_eq!(unsafe { reserved.first().add(last).read() }, 7);
    }

    #[test]
    #[cfg(unix)]
    fn should_read_zeros_where_no_memory_was_made() {
        let reserved = Reserved::new(1 << 34);
        for at in [0, STEP, (1 << 34) - 1] {
            // SAFETY: all of the piece can be read.
            assert_eq!(unsafe { reserved.first().add(at).read() }, 0);
        }
    }

    #[test]
    #[should_panic(expected = "end <= self.bytes")]
    fn should_make_nothing_past_its_end() {
        Reserved::new(STEP).make(STEP, STEP);
    }
}
