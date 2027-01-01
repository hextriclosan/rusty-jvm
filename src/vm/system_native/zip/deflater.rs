use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::set_pending_illegal_argument_exception_without_message;
use crate::vm::system_native::zip::common::{
    pack, set_pending_internal_error_of, window_bits, Input, Kind, Output, Stream, Streams,
};
use libz_sys::{
    deflate, deflateInit2_, deflateParams, deflateReset, deflateSetDictionary, z_stream,
    zlibVersion, Z_BUF_ERROR, Z_DEFLATED, Z_OK, Z_STREAM_END, Z_STREAM_ERROR,
};
use std::sync::LazyLock;

/// `DEF_MEM_LEVEL` of zlib
const MEMORY_LEVEL: i32 = 8;

static STREAMS: LazyLock<Streams> = LazyLock::new(Streams::new);

/// `java.util.zip.Deflater.init(IIZ)J`
pub(crate) fn init(level: i32, strategy: i32, nowrap: bool) -> Result<i64> {
    match start(level, strategy, nowrap) {
        Ok(stream) => return Ok(STREAMS.add(stream)),
        Err(Z_STREAM_ERROR) => set_pending_illegal_argument_exception_without_message()?,
        Err(_) => set_pending_internal_error_of(Some("unknown error initializing zlib library"))?,
    }
    Ok(0)
}

fn start(level: i32, strategy: i32, nowrap: bool) -> std::result::Result<Stream, i32> {
    Stream::start(Kind::Deflate, |stream| {
        // SAFETY: the stream is a new one.
        unsafe {
            deflateInit2_(
                stream,
                level,
                Z_DEFLATED,
                window_bits(nowrap),
                MEMORY_LEVEL,
                strategy,
                zlibVersion(),
                size_of::<z_stream>() as i32,
            )
        }
    })
}

/// `java.util.zip.Deflater.setDictionary(J[BII)V`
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

/// `java.util.zip.Deflater.setDictionaryBuffer(JJI)V`
pub(crate) fn set_dictionary_buffer(addr: i64, address: i64, len: i32) -> Result<()> {
    set_dictionary_of(addr, Input::Direct { address, len })
}

fn set_dictionary_of(addr: i64, dictionary: Input) -> Result<()> {
    let (code, message) = dictionary.read(|bytes| {
        STREAMS.with(addr, |stream| {
            // SAFETY: the stream is one that was started, and the bytes stay during the call.
            let code = stream.with(|stream| unsafe {
                deflateSetDictionary(stream, bytes.as_ptr(), bytes.len() as u32)
            });
            (code, stream.message())
        })
    })??;
    match code {
        Z_OK => Ok(()),
        Z_STREAM_ERROR => set_pending_illegal_argument_exception_without_message(),
        _ => set_pending_internal_error_of(Some(
            message
                .as_deref()
                .unwrap_or("unknown error in checkSetDictionaryResult"),
        )),
    }
}

/// `java.util.zip.Deflater.deflateBytesBytes(J[BII[BIIII)J`
pub(crate) fn deflate_bytes_bytes(
    _this: i32,
    addr: i64,
    input_array_ref: i32,
    input_off: i32,
    input_len: i32,
    output_array_ref: i32,
    output_off: i32,
    output_len: i32,
    flush: i32,
    params: i32,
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
    deflate_from_to(addr, input, output, flush, params)
}

/// `java.util.zip.Deflater.deflateBytesBuffer(J[BIIJIII)J`
pub(crate) fn deflate_bytes_buffer(
    _this: i32,
    addr: i64,
    input_array_ref: i32,
    input_off: i32,
    input_len: i32,
    output_address: i64,
    output_len: i32,
    flush: i32,
    params: i32,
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
    deflate_from_to(addr, input, output, flush, params)
}

/// `java.util.zip.Deflater.deflateBufferBytes(JJI[BIIII)J`
pub(crate) fn deflate_buffer_bytes(
    _this: i32,
    addr: i64,
    input_address: i64,
    input_len: i32,
    output_array_ref: i32,
    output_off: i32,
    output_len: i32,
    flush: i32,
    params: i32,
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
    deflate_from_to(addr, input, output, flush, params)
}

/// `java.util.zip.Deflater.deflateBufferBuffer(JJIJIII)J`
pub(crate) fn deflate_buffer_buffer(
    _this: i32,
    addr: i64,
    input_address: i64,
    input_len: i32,
    output_address: i64,
    output_len: i32,
    flush: i32,
    params: i32,
) -> Result<i64> {
    let input = Input::Direct {
        address: input_address,
        len: input_len,
    };
    let output = Output::Direct {
        address: output_address,
        len: output_len,
    };
    deflate_from_to(addr, input, output, flush, params)
}

/// Compresses from `input` to `output`. `params` has a new level and strategy from its second bit
/// on if its first one is set: the call then only goes over to them, which can write too.
fn deflate_from_to(
    addr: i64,
    input: Input,
    output: Output,
    flush: i32,
    params: i32,
) -> Result<i64> {
    let sets_params = params & 1 != 0;
    let (strategy, level) = ((params >> 1) & 3, params >> 3);
    let step = input.read(|input| {
        output.write(|output| {
            STREAMS.with(addr, |stream| {
                // SAFETY: the stream is one that was started, and it has its input and output.
                stream.step(input, output, |stream| unsafe {
                    if sets_params {
                        deflateParams(stream, level, strategy)
                    } else {
                        deflate(stream, flush)
                    }
                })
            })
        })
    })??;
    match step.code {
        Z_OK => Ok(pack(&step, false, false)),
        Z_BUF_ERROR => Ok(pack(&step, false, sets_params)),
        Z_STREAM_END if !sets_params => Ok(pack(&step, true, false)),
        _ => {
            let unknown = if sets_params {
                "unknown error in checkDeflateStatus, setParams case"
            } else {
                "unknown error in checkDeflateStatus"
            };
            set_pending_internal_error_of(Some(step.message.as_deref().unwrap_or(unknown)))?;
            Ok(0)
        }
    }
}

/// `java.util.zip.Deflater.getAdler(J)I`
pub(crate) fn get_adler(addr: i64) -> Result<i32> {
    STREAMS.with(addr, |stream| stream.adler())
}

/// `java.util.zip.Deflater.reset(J)V`
pub(crate) fn reset(addr: i64) -> Result<()> {
    // SAFETY: the stream is one that was started.
    let code = STREAMS.with(addr, |stream| {
        stream.with(|stream| unsafe { deflateReset(stream) })
    })?;
    match code {
        Z_OK => Ok(()),
        _ => set_pending_internal_error_of(None),
    }
}

/// `java.util.zip.Deflater.end(J)V`
pub(crate) fn end(addr: i64) -> Result<()> {
    STREAMS.end(addr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use libz_sys::{Z_FINISH, Z_NO_FLUSH};

    /// Compresses `input` whole with the next step of `stream`.
    fn finish(stream: &mut Stream, input: &[u8]) -> Vec<u8> {
        let mut output = vec![0; 1000];
        // SAFETY: the stream was started, and it has its input and output.
        let step = stream.step(input, &mut output, |stream| unsafe {
            deflate(stream, Z_FINISH)
        });
        assert_eq!(
            (step.code, step.read),
            (Z_STREAM_END, input.len() as i32),
            "{:?}",
            step.message
        );
        output.truncate(step.written as usize);
        output
    }

    #[test]
    fn should_begin_again_after_a_reset() {
        let mut stream = start(-1, 0, false).unwrap();
        assert_eq!(stream.adler(), 1);
        let first = finish(&mut stream, b"one and one and one");
        assert_eq!(
            stream.adler() as u32,
            adler2::adler32_slice(b"one and one and one")
        );

        let addr = STREAMS.add(stream);
        reset(addr).unwrap();
        assert_eq!(get_adler(addr).unwrap(), 1);
        let again = STREAMS.with(addr, |stream| finish(stream, b"one and one and one"));
        assert_eq!(again.unwrap(), first);
        end(addr).unwrap();
        assert!(reset(addr).is_err());
    }

    #[test]
    fn should_refuse_a_level_that_there_is_not() {
        assert_eq!(start(10, 0, false).err(), Some(Z_STREAM_ERROR));
    }

    #[test]
    fn should_compress_between_direct_buffers_with_another_level() {
        let addr = STREAMS.add(start(0, 0, true).unwrap());
        let input = [b'a'; 500];
        let mut output = [0u8; 1000];
        let (from, to) = (input.as_ptr() as i64, output.as_mut_ptr() as i64);
        // level 9, strategy 0
        let result = deflate_buffer_buffer(0, addr, from, 0, to, 1000, Z_NO_FLUSH, 1 | 9 << 3);
        assert_eq!(result.unwrap(), 0);
        let result = deflate_buffer_buffer(0, addr, from, 500, to, 1000, Z_FINISH, 0).unwrap();
        let (read, written) = (result & 0x7FFF_FFFF, (result >> 31) & 0x7FFF_FFFF);
        assert_eq!((read, result >> 62), (500, 1));
        assert!((1..50).contains(&written), "{written} bytes");
        end(addr).unwrap();
    }
}
