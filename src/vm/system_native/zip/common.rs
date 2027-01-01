use crate::vm::commons::auto_dash_map::auto_dash_map::AutoDashMap;
use crate::vm::commons::auto_dash_map::auto_dash_map_i64::AutoDashMapI64;
use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_internal_error, set_pending_internal_error_with_message,
};
use crate::vm::heap::heap::HEAP;
use libz_sys::{deflateEnd, inflateEnd, z_stream};
use std::ffi::CStr;
use std::mem::MaybeUninit;

/// `MAX_WBITS` of zlib: a window of 32 KB. Below zero it is that of a stream with no header.
const MAX_WINDOW_BITS: i32 = 15;

/// The window of a stream, which has no header and no checksum with `nowrap`.
pub(super) fn window_bits(nowrap: bool) -> i32 {
    if nowrap {
        -MAX_WINDOW_BITS
    } else {
        MAX_WINDOW_BITS
    }
}

/// The `len` bytes from `off` of the direct buffer at `address`.
///
/// # Safety
///
/// The buffer must have these bytes and must stay as long as the result is used.
pub(super) unsafe fn direct_bytes<'a>(address: i64, off: i32, len: i32) -> &'a [u8] {
    if len <= 0 {
        return &[]; // the address can be zero then
    }
    std::slice::from_raw_parts((address as *const u8).add(off as usize), len as usize)
}

/// What a stream of zlib does: it tells how the stream ends.
pub(super) enum Kind {
    Deflate,
    Inflate,
}

/// A stream of zlib. It stays where it is, as its state points back at it.
pub(super) struct Stream {
    stream: Box<z_stream>,
    kind: Kind,
}

// SAFETY: a stream is used through `&mut` only, which the registry gives to one thread at a time,
// and nothing in it belongs to a thread.
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}

/// What one call of zlib did.
pub(super) struct Step {
    /// What the call returned.
    pub(super) code: i32,
    /// How many bytes it took from the input.
    pub(super) read: i32,
    /// How many bytes it put in the output.
    pub(super) written: i32,
    /// Why it failed, if the stream says so.
    pub(super) message: Option<String>,
}

impl Stream {
    /// The stream that `init` starts, or what that returned if it is not `Z_OK`.
    pub(super) fn start(
        kind: Kind,
        init: impl FnOnce(*mut z_stream) -> i32,
    ) -> std::result::Result<Self, i32> {
        // with no allocator, in whose place zlib puts its own
        let mut stream = Box::new(MaybeUninit::<z_stream>::zeroed());
        match init(stream.as_mut_ptr()) {
            // SAFETY: zlib has set the allocator, and the other fields can be zero.
            libz_sys::Z_OK => Ok(Self {
                stream: unsafe { stream.assume_init() },
                kind,
            }),
            code => Err(code),
        }
    }

    /// Calls `run` with the stream.
    pub(super) fn with(&mut self, run: impl FnOnce(*mut z_stream) -> i32) -> i32 {
        run(&mut *self.stream)
    }

    /// Calls `run` with the stream, which goes on from `input` to `output`.
    pub(super) fn step(
        &mut self,
        input: &[u8],
        output: &mut [u8],
        run: impl FnOnce(*mut z_stream) -> i32,
    ) -> Step {
        let stream = &mut *self.stream;
        stream.next_in = input.as_ptr().cast_mut(); // zlib only reads from there
        stream.avail_in = input.len() as u32;
        stream.next_out = output.as_mut_ptr();
        stream.avail_out = output.len() as u32;
        let code = run(stream);
        let step = Step {
            code,
            read: input.len() as i32 - stream.avail_in as i32,
            written: output.len() as i32 - stream.avail_out as i32,
            message: self.message(),
        };
        // the two do not stay
        self.stream.next_in = std::ptr::null_mut();
        self.stream.avail_in = 0;
        self.stream.next_out = std::ptr::null_mut();
        self.stream.avail_out = 0;
        step
    }

    /// The checksum of what went through, or that of the dictionary that the stream asks for.
    pub(super) fn adler(&self) -> i32 {
        self.stream.adler as i32
    }

    /// Why the last call failed, if the stream says so.
    pub(super) fn message(&self) -> Option<String> {
        if self.stream.msg.is_null() {
            return None;
        }
        // SAFETY: the messages of zlib are constants.
        let message = unsafe { CStr::from_ptr(self.stream.msg) };
        Some(message.to_string_lossy().into_owned())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the stream was started as one of its kind, and is not used after this.
        unsafe {
            match self.kind {
                Kind::Deflate => deflateEnd(&mut *self.stream),
                Kind::Inflate => inflateEnd(&mut *self.stream),
            }
        };
    }
}

/// The streams of one class by the number that it has in place of an address.
pub(super) struct Streams(AutoDashMapI64<Stream>);

impl Streams {
    pub(super) fn new() -> Self {
        Self(AutoDashMapI64::new(1))
    }

    pub(super) fn add(&self, stream: Stream) -> i64 {
        self.0.insert_auto(stream)
    }

    /// What `run` makes of the stream `addr`. It must not run Java, as the table is locked.
    pub(super) fn with<R>(&self, addr: i64, run: impl FnOnce(&mut Stream) -> R) -> Result<R> {
        let mut entry = self.0.get_mut(addr).ok_or_else(|| no_stream(addr))?;
        Ok(run(entry.value_mut()))
    }

    pub(super) fn end(&self, addr: i64) -> Result<()> {
        self.0.remove(addr).ok_or_else(|| no_stream(addr))?;
        Ok(())
    }
}

fn no_stream(addr: i64) -> Error {
    Error::new_execution(&format!("There is no stream {addr}"))
}

/// Where a stream reads from.
pub(super) enum Input {
    /// `len` bytes of a `byte[]` from `off` on.
    Array { array_ref: i32, off: i32, len: i32 },
    /// `len` bytes of a direct buffer.
    Direct { address: i64, len: i32 },
}

/// Where a stream writes to.
pub(super) enum Output {
    /// `len` bytes of a `byte[]` from `off` on.
    Array { array_ref: i32, off: i32, len: i32 },
    /// `len` bytes of a direct buffer.
    Direct { address: i64, len: i32 },
}

impl Input {
    /// What `read` makes of the bytes.
    pub(super) fn read<R>(&self, read: impl FnOnce(&[u8]) -> R) -> Result<R> {
        Ok(match *self {
            Self::Array {
                array_ref,
                off,
                len,
            } => read(&HEAP.get_array_bytes(array_ref, off as usize, len as usize)?),
            // SAFETY: the JDK checks the bounds of the buffer, and keeps it until the native returns.
            Self::Direct { address, len } => read(unsafe { direct_bytes(address, 0, len) }),
        })
    }
}

impl Output {
    /// Lets `write` fill the place, and keeps as much of it as the step wrote.
    pub(super) fn write(&self, write: impl FnOnce(&mut [u8]) -> Result<Step>) -> Result<Step> {
        match *self {
            Self::Array {
                array_ref,
                off,
                len,
            } => {
                let mut bytes = vec![0; len as usize];
                let step = write(&mut bytes)?;
                let written = &bytes[..step.written as usize];
                HEAP.set_array_bytes(array_ref, off as usize, written)?;
                Ok(step)
            }
            Self::Direct { len, .. } if len <= 0 => write(&mut []),
            // SAFETY: the JDK checks the bounds of the buffer, and keeps it until the native returns.
            Self::Direct { address, len } => {
                write(unsafe { std::slice::from_raw_parts_mut(address as *mut u8, len as usize) })
            }
        }
    }
}

/// The answer that `Deflater` and `Inflater` take apart: how much was read and written, and two
/// bits that each of them reads in its own way.
pub(super) fn pack(step: &Step, bit_62: bool, bit_63: bool) -> i64 {
    i64::from(step.read)
        | (i64::from(step.written) << 31)
        | (i64::from(bit_62) << 62)
        | (i64::from(bit_63) << 63)
}

/// Sets a pending `InternalError` with `message`, if there is one.
pub(super) fn set_pending_internal_error_of(message: Option<&str>) -> Result<()> {
    match message {
        Some(message) => set_pending_internal_error_with_message(message),
        None => set_pending_internal_error(),
    }
}
