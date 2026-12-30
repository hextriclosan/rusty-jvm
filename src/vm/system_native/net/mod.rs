//! Sockets: the natives of `sun.nio.ch.Net`, of `sun.nio.ch.SocketDispatcher` and of
//! `sun.nio.ch.UnixDispatcher`, which do what `Net.c`, `SocketDispatcher.c` and
//! `UnixDispatcher.c` of the JDK do.
//!
//! `java.nio.channels.SocketChannel` and `ServerSocketChannel` are made of them, and so are
//! `java.net.Socket` and `ServerSocket`, which the JDK builds on the same natives
//! (`sun.nio.ch.NioSocketImpl`).
//!
//! A `java.nio.channels.Selector` is made of `sun.nio.ch.KQueue` on macOS and of
//! `sun.nio.ch.EPoll` and `sun.nio.ch.EventFD` on Linux.
//!
//! A socket is a file descriptor of the system, which the JDK keeps in the field `fd` of a
//! `java.io.FileDescriptor`. The VM keeps nothing of a socket itself.

#[cfg(unix)]
pub(crate) mod dispatcher;
#[cfg(target_os = "linux")]
pub(crate) mod epoll;
#[cfg(target_os = "macos")]
pub(crate) mod kqueue;
#[cfg(unix)]
pub(crate) mod unix;

/// What a native of a channel returns in place of a count, as `sun.nio.ch.IOStatus` has it.
pub(crate) mod ios {
    /// The end of the stream.
    pub(crate) const EOF: i32 = -1;
    /// Nothing is there now, for a channel that does not wait.
    pub(crate) const UNAVAILABLE: i32 = -2;
    /// A signal came before anything was done: the JDK makes the call again.
    pub(crate) const INTERRUPTED: i32 = -3;
    /// The native threw.
    pub(crate) const THROWN: i32 = -5;
    /// The system cannot do it with these arguments: the JDK does it another way.
    #[cfg(target_os = "linux")]
    pub(crate) const UNSUPPORTED_CASE: i32 = -6;
}

/// `jdk.net.MacOSXSocketOptions.keepAliveOptionsSupported0()Z` and those like it, of macOS and
/// of Linux: whether the VM has an option of a socket that only some systems have, as the
/// times of keep-alive. It has none of them yet, so a socket does not name them among the
/// options that it supports.
pub(crate) fn extended_option_supported0() -> crate::vm::error::Result<bool> {
    Ok(false)
}
