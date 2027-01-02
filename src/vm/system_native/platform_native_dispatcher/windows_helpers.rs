use crate::vm::error::Result;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use std::ptr::null_mut;
use winapi::shared::minwindef::DWORD;
use winapi::um::errhandlingapi::GetLastError;
use winapi::um::winbase::{
    FormatMessageW, FORMAT_MESSAGE_FROM_SYSTEM, FORMAT_MESSAGE_IGNORE_INSERTS,
};
use winapi::um::winnt::WCHAR;

pub fn get_last_error() -> Result<String> {
    error_message(unsafe { GetLastError() })
}

/// What the system says of the error `error_code`, with the code after it.
pub fn error_message(error_code: DWORD) -> Result<String> {
    let mut message = [0 as WCHAR; 256];

    let msg_len = unsafe {
        FormatMessageW(
            FORMAT_MESSAGE_FROM_SYSTEM,
            null_mut(),
            error_code,
            0,
            message.as_mut_ptr(),
            255,
            null_mut(),
        )
    };

    let message = &message[..msg_len as usize];
    Ok(format!(
        "{} ({})",
        String::from_utf16(&message)?,
        error_code
    ))
}

/// What the system says of the error `error_code` as the JDK puts it in an exception: without the
/// full stop and the end of the line. `None` if the system has nothing to say.
pub fn message_of_the_system(error_code: DWORD) -> Option<String> {
    let mut message = [0 as WCHAR; 256];
    // SAFETY: the call writes as many characters as it is told there is room for.
    let length = unsafe {
        FormatMessageW(
            FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
            null_mut(),
            error_code,
            0,
            message.as_mut_ptr(),
            255,
            null_mut(),
        )
    };
    let message = String::from_utf16_lossy(&message[..length as usize]);
    let message = message.trim_end_matches(['\r', '\n', '.']);
    (!message.is_empty()).then(|| message.to_string())
}

pub fn strip_string(win_string: &[WCHAR]) -> Result<String> {
    let mut len = 0;
    while win_string[len] != 0 {
        len += 1;
    }
    let slice = &win_string[0..len];
    let stripped = String::from_utf16(&slice)?;
    Ok(stripped)
}

pub fn wchar_to_string_ref(win_string: &[WCHAR]) -> Result<i32> {
    let stripped = strip_string(win_string)?;
    StringPoolHelper::get_string(&stripped)
}
