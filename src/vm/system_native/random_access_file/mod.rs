use crate::vm::error::Result;
use bitflags::bitflags;
use std::io::{Read, Seek, Write};

#[cfg(windows)]
mod windows_impl;
#[cfg(windows)]
use windows_impl::open0 as open0_impl;

#[cfg(unix)]
mod unix_impl;
use crate::vm::exception::helpers::check_bounds;
use crate::vm::exception::pending_helpers::{
    set_pending_illegal_argument_exception, set_pending_io_exception,
};
use crate::vm::heap::heap::HEAP;
use crate::vm::safepoint;
use crate::vm::system_native::platform_file::Mode::RandomAccessFile;
use crate::vm::system_native::platform_file::{get_by_raw_id, length};
#[cfg(unix)]
use unix_impl::open0 as open0_impl;

bitflags! {
    pub(crate) struct RandomAccessFileMode: i32 {
        const O_RDONLY = 1;
        const O_RDWR = 2;
        const O_SYNC = 4;
        const O_DSYNC = 8;
        const O_TEMPORARY = 16;
    }
}

/// `java.io.RandomAccessFile.initIDs()V`
pub(crate) fn init_ids() -> Result<()> {
    // todo: implement me
    Ok(())
}

/// `java.io.RandomAccessFile.open0(Ljava/lang/String;I)V`
pub(crate) fn open0(obj_ref: i32, file_name_ref: i32, mode_raw: i32) -> Result<()> {
    let Some(mode) = RandomAccessFileMode::from_bits(mode_raw) else {
        set_pending_illegal_argument_exception(&format!("Invalid mode: {}", mode_raw))?;
        return Ok(());
    };

    open0_impl(obj_ref, file_name_ref, mode)
}

/// `java.io.RandomAccessFile.seek0(J)V`
pub(crate) fn seek0(obj_ref: i32, offset: i64) -> Result<()> {
    let Some(mut file) = get_by_raw_id(obj_ref, RandomAccessFile)? else {
        return Ok(());
    };

    if offset < 0 {
        set_pending_io_exception(&format!("Negative seek offset {}", offset))?;
        return Ok(());
    }

    file.seek(std::io::SeekFrom::Start(offset as u64))?;
    Ok(())
}

pub(crate) fn write0(obj_ref: i32, byte: i32) -> Result<()> {
    let Some(mut file) = get_by_raw_id(obj_ref, RandomAccessFile)? else {
        return Ok(());
    };
    if let Err(error) = safepoint::blocking(|| file.write_all(&[byte as u8])) {
        set_pending_io_exception(&error.to_string())?;
    }
    Ok(())
}

pub(crate) fn read0(obj_ref: i32) -> Result<i32> {
    let Some(mut file) = get_by_raw_id(obj_ref, RandomAccessFile)? else {
        return Ok(-1);
    };
    let mut byte = [0u8; 1];
    match safepoint::blocking(|| file.read(&mut byte)) {
        Ok(0) => Ok(-1),
        Ok(_) => Ok(byte[0] as i32),
        Err(error) => {
            set_pending_io_exception(&error.to_string())?;
            Ok(-1)
        }
    }
}

pub(crate) fn get_file_pointer(obj_ref: i32) -> Result<i64> {
    let Some(mut file) = get_by_raw_id(obj_ref, RandomAccessFile)? else {
        return Ok(-1);
    };
    match file.stream_position() {
        Ok(position) => Ok(position.min(i64::MAX as u64) as i64),
        Err(error) => {
            set_pending_io_exception(&error.to_string())?;
            Ok(-1)
        }
    }
}

/// `java.io.RandomAccessFile.writeBytes0([BII)V`
pub(crate) fn write_bytes0(obj_ref: i32, bytes_ref: i32, offset: i32, len: i32) -> Result<()> {
    if !check_bounds(bytes_ref, offset, len)? {
        return Ok(());
    }

    let Some(mut file) = get_by_raw_id(obj_ref, RandomAccessFile)? else {
        return Ok(());
    };

    // Copied out of the array first: the write may block, and the array is not to be held on to
    // by a thread that is blocked.
    let input =
        HEAP.get_entire_raw_data(bytes_ref)?[offset as usize..(offset + len) as usize].to_vec();
    safepoint::blocking(|| file.write_all(&input))?;

    Ok(())
}

/// `java.io.RandomAccessFile.readBytes0([BII)I`
pub(crate) fn read_bytes0(obj_ref: i32, bytes_ref: i32, offset: i32, len: i32) -> Result<i32> {
    if !check_bounds(bytes_ref, offset, len)? {
        return Ok(-1);
    }

    if len == 0 {
        return Ok(0);
    }

    let Some(mut file) = get_by_raw_id(obj_ref, RandomAccessFile)? else {
        return Ok(-1);
    };

    // Read into a buffer of the VM's own, and put into the array after: the read may block, and
    // the array is not to be held on to by a thread that is blocked.
    let mut input = vec![0u8; len as usize];
    let read = safepoint::blocking(|| file.read(&mut input));

    match read {
        Ok(n) if n == 0 => Ok(-1),
        Ok(n) => {
            let mut array = HEAP.get_entire_raw_data_mut(bytes_ref)?;
            array[offset as usize..offset as usize + n].copy_from_slice(&input[..n]);
            Ok(n as i32)
        }
        Err(e) => {
            set_pending_io_exception(&e.to_string())?;
            Ok(-1)
        }
    }
}

/// `java.io.RandomAccessFile.length0()J`
pub(crate) fn length0(obj_ref: i32) -> Result<i64> {
    let len = length(obj_ref, RandomAccessFile)?.unwrap_or(-1);
    Ok(len)
}

pub(crate) fn set_length0(obj_ref: i32, new_length: i64) -> Result<()> {
    if new_length < 0 {
        set_pending_io_exception(&format!("Negative length {new_length}"))?;
        return Ok(());
    }
    let Some(mut file) = get_by_raw_id(obj_ref, RandomAccessFile)? else {
        return Ok(());
    };
    if let Err(error) = file.set_len(new_length as u64) {
        set_pending_io_exception(&error.to_string())?;
        return Ok(());
    }
    match file.stream_position() {
        Ok(position) if position > new_length as u64 => {
            if let Err(error) = file.seek(std::io::SeekFrom::Start(new_length as u64)) {
                set_pending_io_exception(&error.to_string())?;
            }
        }
        Ok(_) => {}
        Err(error) => set_pending_io_exception(&error.to_string())?,
    }
    Ok(())
}
