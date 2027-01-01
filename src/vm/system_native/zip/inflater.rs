use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_exception_with_message, set_pending_illegal_argument_exception,
    set_pending_illegal_argument_exception_without_message,
};
use crate::vm::heap::heap::HEAP;
use crate::vm::system_native::zip::common::{
    pack, set_pending_internal_error_of, window_bits, Input, Kind, Output, Step, Stream, Streams,
};
use libz_sys::{
    inflate, inflateInit2_, inflateReset, inflateSetDictionary, z_stream, zlibVersion,
    Z_BUF_ERROR, Z_DATA_ERROR, Z_NEED_DICT, Z_OK, Z_PARTIAL_FLUSH, Z_STREAM_END, Z_STREAM_ERROR,
};
use std::sync::LazyLock;

const INFLATER: &str = "java/util/zip/Inflater";

static STREAMS: LazyLock<Streams> = LazyLock::new(Streams::new);

/// `java.util.zip.Inflater.initIDs()V`
pub(crate) fn init_ids() -> Result<()> {
    Ok(()) // the VM finds the two fields by their names
}

/// `java.util.zip.Inflater.init(Z)J`
pub(crate) fn init(nowrap: bool) -> Result<i64> {
    match start(nowrap) {
        Ok(stream) => Ok(STREAMS.add(stream)),
        Err(_) => {
            set_pending_internal_error_of(None)?;
            Ok(0)
        }
    }
}

fn start(nowrap: bool) -> std::result::Result<Stream, i32> {
    Stream::start(Kind::Inflate, |stream| {
        // SAFETY: the stream is a new one.
        unsafe {
            inflateInit2_(
                stream,
                window_bits(nowrap),
                zlibVersion(),
                size_of::<z_stream>() as i32,
            )
        }
    })
}

/// `java.util.zip.Inflater.setDictionary(J[BII)V`
pub(crate) fn set_dictionary(addr: i64, array_ref: i32, off: i32, len: i32) -> Result<()> {
    set_dictionary_of(
        addr,
        Input::Array {
            array_ref,
            off,
            len,
        },
    )
}

/// `java.util.zip.Inflater.setDictionaryBuffer(JJI)V`
pub(crate) fn set_dictionary_buffer(addr: i64, address: i64, len: i32) -> Result<()> {
    set_dictionary_of(addr, Input::Direct { address, len })
}

fn set_dictionary_of(addr: i64, dictionary: Input) -> Result<()> {
    let (code, message) = dictionary.read(|bytes| {
        STREAMS.with(addr, |stream| {
            // SAFETY: the stream is one that was started, and the bytes stay during the call.
            let code = stream.with(|stream| unsafe {
                inflateSetDictionary(stream, bytes.as_ptr(), bytes.len() as u32)
            });
            (code, stream.message())
        })
    })??;
    match (code, message) {
        (Z_OK, _) => Ok(()),
        (Z_STREAM_ERROR | Z_DATA_ERROR, Some(message)) => {
            set_pending_illegal_argument_exception(&message)
        }
        (Z_STREAM_ERROR | Z_DATA_ERROR, None) => {
            set_pending_illegal_argument_exception_without_message()
        }
        (_, message) => set_pending_internal_error_of(message.as_deref()),
    }
}

/// `java.util.zip.Inflater.inflateBytesBytes(J[BII[BII)J`
pub(crate) fn inflate_bytes_bytes(
    this: i32,
    addr: i64,
    input_array_ref: i32,
    input_off: i32,
    input_len: i32,
    output_array_ref: i32,
    output_off: i32,
    output_len: i32,
) -> Result<i64> {
    let input = Input::Array {
        array_ref: input_array_ref,
        off: input_off,
        len: input_len,
    };
    let output = Output::Array {
        array_ref: output_array_ref,
        off: output_off,
        len: output_len,
    };
    inflate_from_to(this, addr, input, output)
}

/// `java.util.zip.Inflater.inflateBytesBuffer(J[BIIJI)J`
pub(crate) fn inflate_bytes_buffer(
    this: i32,
    addr: i64,
    input_array_ref: i32,
    input_off: i32,
    input_len: i32,
    output_address: i64,
    output_len: i32,
) -> Result<i64> {
    let input = Input::Array {
        array_ref: input_array_ref,
        off: input_off,
        len: input_len,
    };
    let output = Output::Direct {
        address: output_address,
        len: output_len,
    };
    inflate_from_to(this, addr, input, output)
}

/// `java.util.zip.Inflater.inflateBufferBytes(JJI[BII)J`
pub(crate) fn inflate_buffer_bytes(
    this: i32,
    addr: i64,
    input_address: i64,
    input_len: i32,
    output_array_ref: i32,
    output_off: i32,
    output_len: i32,
) -> Result<i64> {
    let input = Input::Direct {
        address: input_address,
        len: input_len,
    };
    let output = Output::Array {
        array_ref: output_array_ref,
        off: output_off,
        len: output_len,
    };
    inflate_from_to(this, addr, input, output)
}

/// `java.util.zip.Inflater.inflateBufferBuffer(JJIJI)J`
pub(crate) fn inflate_buffer_buffer(
    this: i32,
    addr: i64,
    input_address: i64,
    input_len: i32,
    output_address: i64,
    output_len: i32,
) -> Result<i64> {
    let input = Input::Direct {
        address: input_address,
        len: input_len,
    };
    let output = Output::Direct {
        address: output_address,
        len: output_len,
    };
    inflate_from_to(this, addr, input, output)
}

fn inflate_from_to(this: i32, addr: i64, input: Input, output: Output) -> Result<i64> {
    let step = input.read(|input| {
        output.write(|output| STREAMS.with(addr, |stream| expand(stream, input, output)))
    })??;
    match step.code {
        Z_OK => Ok(pack(&step, false, false)),
        Z_STREAM_END => Ok(pack(&step, true, false)),
        Z_NEED_DICT => Ok(pack(&step, false, true)),
        Z_BUF_ERROR => Ok(0), // no input or no room for the output: the caller gives more
        Z_DATA_ERROR => {
            HEAP.set_object_field_value(this, INFLATER, "inputConsumed", vec![step.read])?;
            HEAP.set_object_field_value(this, INFLATER, "outputConsumed", vec![step.written])?;
            let message = step.message.unwrap_or_default();
            set_pending_exception_with_message("java/util/zip/DataFormatException", &message)?;
            Ok(0)
        }
        _ => {
            set_pending_internal_error_of(step.message.as_deref())?;
            Ok(0)
        }
    }
}

/// Goes on from `input` to `output`.
fn expand(stream: &mut Stream, input: &[u8], output: &mut [u8]) -> Step {
    // SAFETY: the stream is one that was started, and it has its input and output.
    stream.step(input, output, |stream| unsafe {
        inflate(stream, Z_PARTIAL_FLUSH)
    })
}

/// `java.util.zip.Inflater.getAdler(J)I`
pub(crate) fn get_adler(addr: i64) -> Result<i32> {
    STREAMS.with(addr, |stream| stream.adler())
}

/// `java.util.zip.Inflater.reset(J)V`
pub(crate) fn reset(addr: i64) -> Result<()> {
    // SAFETY: the stream is one that was started.
    let code = STREAMS.with(addr, |stream| {
        stream.with(|stream| unsafe { inflateReset(stream) })
    })?;
    match code {
        Z_OK => Ok(()),
        _ => set_pending_internal_error_of(None),
    }
}

/// `java.util.zip.Inflater.end(J)V`
pub(crate) fn end(addr: i64) -> Result<()> {
    STREAMS.end(addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "hello", as zlib compresses it
    const HELLO: [u8; 13] = [
        0x78, 0x9C, 0xCB, 0x48, 0xCD, 0xC9, 0xC9, 0x07, 0x00, 0x06, 0x2C, 0x02, 0x15,
    ];

    #[test]
    fn should_expand_between_direct_buffers_and_begin_again() {
        let addr = init(false).unwrap();
        assert_eq!(get_adler(addr).unwrap(), 1);
        for _ in 0..2 {
            let mut output = [0u8; 9];
            let (from, to) = (HELLO.as_ptr() as i64, output.as_mut_ptr() as i64);
            let result = inflate_buffer_buffer(0, addr, from, 13, to, 9).unwrap();
            assert_eq!(result, 13 | 5 << 31 | 1 << 62);
            assert_eq!(&output, b"hello\0\0\0\0");
            assert_eq!(get_adler(addr).unwrap(), 0x062C_0215);
            reset(addr).unwrap();
        }
        end(addr).unwrap();
        assert!(get_adler(addr).is_err());
    }

    #[test]
    fn should_tell_why_a_stream_is_wrong() {
        let mut output = [0u8; 9];
        let mut stream = start(false).unwrap();
        let step = expand(&mut stream, b"garbage", &mut output);
        assert_eq!((step.code, step.read, step.written), (Z_DATA_ERROR, 2, 0));
        assert_eq!(step.message.as_deref(), Some("incorrect header check"));

        let mut wrong = HELLO;
        wrong[12] += 1;
        let mut stream = start(false).unwrap();
        let step = expand(&mut stream, &wrong, &mut output);
        assert_eq!((step.code, step.written), (Z_DATA_ERROR, 5));
        assert_eq!(step.message.as_deref(), Some("incorrect data check"));
    }
}
