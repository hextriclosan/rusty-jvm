//! The memory of the machine code: the code of one method right after that of another.
//!
//! What Cranelift brings along makes the memory of each function able to run by itself, and a
//! system does that for whole pages only. So each function had pages of its own, 16 KB at
//! the least on a Mac, and each began at the start of a page: the code of a program was
//! spread over many pages, and the first lines of all functions wanted the same few places
//! in the cache of the processor.
//!
//! Here the code comes out of pieces of [`PIECE`] bytes that can be written to and run from
//! the start, as the code cache of HotSpot can. On a Mac with an ARM processor no memory is
//! both at once for one thread: a thread says which of the two it wants, for itself alone
//! ([`Writing`]), so the others run code while one writes some.

use cranelift_jit::{BranchProtection, JITMemoryKind, JITMemoryProvider};
use cranelift_module::ModuleResult;
use std::io;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

/// How many bytes of memory are asked of the system at a time. A page of it takes memory of
/// the machine only when code is written to it.
const PIECE: usize = 2 << 20;

/// Where the code of a function begins: at the start of a line of the cache. So a thread that
/// writes code never writes to a line that another one runs, which a processor is slow at.
const LINE: usize = 64;

/// The bytes of the pages that have code, of all pieces.
static TAKEN: AtomicU64 = AtomicU64::new(0);

/// The bytes of the pages that have code.
pub(super) fn taken() -> u64 {
    TAKEN.load(Ordering::Relaxed)
}

/// The memory that code is written to. It is never given back: no class is ever unloaded.
pub(super) struct CodeMemory {
    /// Where the piece begins that code is written to now.
    piece: *mut u8,
    /// How many bytes the piece has.
    size: usize,
    /// How many bytes of the piece are in use.
    used: usize,
    /// How many bytes of the piece are counted in [`TAKEN`]: whole pages.
    counted: usize,
    /// What was given out and is not ready to run yet: where it begins, and its bytes.
    written: Vec<(*mut u8, usize)>,
}

// SAFETY: the pointers are to memory that is this value's own and of no thread.
unsafe impl Send for CodeMemory {}

impl CodeMemory {
    pub(super) fn new() -> Self {
        Self {
            piece: std::ptr::null_mut(),
            size: 0,
            used: 0,
            counted: 0,
            written: Vec::new(),
        }
    }
}

impl JITMemoryProvider for CodeMemory {
    fn allocate(&mut self, size: usize, align: u64, kind: JITMemoryKind) -> io::Result<*mut u8> {
        if !matches!(kind, JITMemoryKind::Executable) {
            // a method has all it needs in its code
            return Err(io::Error::other(
                "memory for data was asked of that for code",
            ));
        }
        let align = (align as usize).max(LINE);
        let page = page_size::get();
        if align > page {
            return Err(io::Error::other(
                "code cannot begin at the place it asks for",
            ));
        }
        let mut start = self.used.next_multiple_of(align);
        if start + size > self.size {
            let bytes = size.next_multiple_of(page).max(PIECE);
            self.piece = system::piece(bytes)?;
            self.size = bytes;
            self.counted = 0;
            start = 0;
        }
        self.used = start + size;
        let pages = self.used.next_multiple_of(page);
        TAKEN.fetch_add((pages - self.counted) as u64, Ordering::Relaxed);
        self.counted = pages;
        // SAFETY: `start + size` is within the piece.
        let code = unsafe { self.piece.add(start) };
        self.written.push((code, size));
        Ok(code)
    }

    unsafe fn free_memory(&mut self) {
        // code is never freed
    }

    /// Makes the processor see what was written. The memory itself can be run already.
    ///
    /// The pages get no mark of the branch protection of ARM: without it the instructions
    /// that the protection adds to the code do nothing.
    fn finalize(&mut self, _: BranchProtection) -> ModuleResult<()> {
        for (code, size) in self.written.drain(..) {
            // SAFETY: the bytes are of a piece, which is never given back.
            unsafe { jit_icache_coherence::clear_cache(code.cast_const().cast(), size) }
                .map_err(|error| io::Error::other(error.to_string()))
                .map_err(|err| cranelift_module::ModuleError::Allocation { err })?;
        }
        jit_icache_coherence::pipeline_flush_mt()
            .map_err(|error| io::Error::other(error.to_string()))
            .map_err(|err| cranelift_module::ModuleError::Allocation { err })
    }
}

/// While there is one, this thread writes to the memory of the code and runs none of it.
pub(super) struct Writing {
    /// It tells of one thread, so it stays on it.
    _of_this_thread: PhantomData<*const ()>,
}

impl Writing {
    pub(super) fn start() -> Self {
        system::set_writing(true);
        Self {
            _of_this_thread: PhantomData,
        }
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        system::set_writing(false);
    }
}

#[cfg(unix)]
mod system {
    use nix::libc;
    use std::io;

    #[cfg(target_os = "macos")]
    const OF_THIS_SYSTEM: libc::c_int = libc::MAP_JIT;
    #[cfg(not(target_os = "macos"))]
    const OF_THIS_SYSTEM: libc::c_int = 0;

    /// Memory of `bytes` bytes, which are whole pages, that code can be written to and run
    /// from.
    pub(super) fn piece(bytes: usize) -> io::Result<*mut u8> {
        // SAFETY: new memory, at a place that the system picks.
        let piece = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                libc::MAP_PRIVATE | libc::MAP_ANON | OF_THIS_SYSTEM,
                -1,
                0,
            )
        };
        if piece == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(piece.cast())
    }

    /// Lets this thread write to the memory of the code, or run it.
    pub(super) fn set_writing(writing: bool) {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        // SAFETY: it changes what this thread can do with memory of `MAP_JIT`, and the thread
        // runs no code out of that memory while it writes.
        unsafe {
            libc::pthread_jit_write_protect_np(libc::c_int::from(!writing));
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        let _ = writing;
    }
}

#[cfg(windows)]
mod system {
    use std::io;
    use winapi::um::memoryapi::VirtualAlloc;
    use winapi::um::winnt::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE};

    /// Memory of `bytes` bytes, which are whole pages, that code can be written to and run
    /// from.
    pub(super) fn piece(bytes: usize) -> io::Result<*mut u8> {
        // SAFETY: new memory, at a place that the system picks.
        let piece = unsafe {
            VirtualAlloc(
                std::ptr::null_mut(),
                bytes,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_EXECUTE_READWRITE,
            )
        };
        if piece.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(piece.cast())
    }

    /// Every thread can do both here.
    pub(super) fn set_writing(_: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(memory: &mut CodeMemory, size: usize) -> usize {
        memory.allocate(size, 4, JITMemoryKind::Executable).unwrap() as usize
    }

    #[test]
    fn should_put_code_right_after_other_code() {
        let mut memory = CodeMemory::new();
        let first = code(&mut memory, 100);
        assert_eq!(first % page_size::get(), 0);
        assert_eq!(code(&mut memory, 64), first + 128);
        assert_eq!(code(&mut memory, 1), first + 192);
        assert_eq!(code(&mut memory, 1), first + 256);
    }

    #[test]
    fn should_take_another_piece_when_one_is_full() {
        let mut memory = CodeMemory::new();
        let first = code(&mut memory, PIECE - LINE);
        assert_eq!(code(&mut memory, LINE), first + PIECE - LINE);
        let next = code(&mut memory, 8);
        assert!(next < first || next >= first + PIECE);
        // and one of its own size for code that no piece has room for
        let large = code(&mut memory, PIECE + 1);
        let _writing = Writing::start();
        // SAFETY: the last byte of what was given out.
        unsafe { (large as *mut u8).add(PIECE).write(1) };
    }

    #[test]
    fn should_count_the_pages_that_have_code() {
        // other tests of this process take memory too: the count only grows
        let before = taken();
        let mut memory = CodeMemory::new();
        code(&mut memory, 1);
        assert_eq!(memory.counted, page_size::get());
        code(&mut memory, page_size::get());
        assert_eq!(memory.counted, 2 * page_size::get());
        assert!(taken() >= before + 2 * page_size::get() as u64);
    }

    #[test]
    fn should_have_no_memory_for_data() {
        let mut memory = CodeMemory::new();
        assert!(memory.allocate(8, 8, JITMemoryKind::Writable).is_err());
        assert!(memory.allocate(8, 8, JITMemoryKind::ReadOnly).is_err());
    }
}
