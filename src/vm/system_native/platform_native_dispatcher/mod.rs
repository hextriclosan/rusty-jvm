#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod windows_helpers;

#[cfg(unix)]
pub mod file_copy;
#[cfg(unix)]
pub mod unix;
#[cfg(unix)]
pub mod unix_attributes;

#[cfg(target_os = "macos")]
pub mod bsd;
#[cfg(target_os = "macos")]
pub mod core_foundation;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(unix)]
mod mount_entry;
