//! The natives of `sun.nio.ch.Net` on a Unix.

use super::ios;
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_exception_with_message, set_pending_io_exception, set_pending_socket_exception,
};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::get_handle;
use crate::vm::safepoint;
use crate::vm::system_native::inet_address::{ipv4_available, ipv6_available};
use crate::vm::system_native::network_interface::{
    create_inet_address_of_a_host, java_inet_address, JavaInetAddress,
};
use nix::errno::Errno;
use nix::libc;
use std::ffi::CStr;
use std::mem::{size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// `sun.nio.ch.Net.SHUT_RD` and `SHUT_WR`. Any other number is both.
const SHUT_RD: i32 = 0;
const SHUT_WR: i32 = 1;

/// The bits of the type of service that a program may set (`IPTOS_TOS_MASK` and
/// `IPTOS_PREC_MASK` of the JDK).
const TYPE_OF_SERVICE_BITS: i32 = 0x1e | 0xe0;

/// `sun.nio.ch.Net.initIDs()V`
///
/// The JDK looks up here what its natives use of `InetSocketAddress`. The VM looks nothing up
/// ahead.
pub(crate) fn init_ids() -> Result<()> {
    Ok(())
}

/// `sun.nio.ch.Net.isIPv6Available0()Z`
pub(crate) fn is_ipv6_available0() -> Result<bool> {
    ipv6_available()
}

/// `sun.nio.ch.Net.isReusePortAvailable0()Z`
///
/// Whether the system has `SO_REUSEPORT`, which the JDK asks by setting it on a socket.
pub(crate) fn is_reuse_port_available0() -> Result<bool> {
    // SAFETY: a socket that this function makes and closes.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return Ok(false);
        }
        let set = set_int(fd, libc::SOL_SOCKET, libc::SO_REUSEPORT, 1) == 0;
        libc::close(fd);
        Ok(set)
    }
}

/// `sun.nio.ch.Net.isExclusiveBindAvailable()I`: a thing of Windows, which a Unix does not
/// have.
pub(crate) fn is_exclusive_bind_available() -> Result<i32> {
    Ok(-1)
}

/// `sun.nio.ch.Net.shouldShutdownWriteBeforeClose0()Z`: a thing of Windows as well.
pub(crate) fn should_shutdown_write_before_close0() -> Result<bool> {
    Ok(false)
}

/// `sun.nio.ch.Net.shouldSetBothIPv4AndIPv6Options0()Z`
///
/// On Linux an option of IPv6 that is set on a socket of both protocols is set for IPv4 too.
pub(crate) fn should_set_both_ipv4_and_ipv6_options0() -> Result<bool> {
    Ok(cfg!(target_os = "linux"))
}

/// `sun.nio.ch.Net.canIPv6SocketJoinIPv4Group0()Z`
pub(crate) fn can_ipv6_socket_join_ipv4_group0() -> Result<bool> {
    Ok(cfg!(any(target_os = "linux", target_os = "macos")))
}

/// `sun.nio.ch.Net.canJoin6WithIPv4Group0()Z`
pub(crate) fn can_join6_with_ipv4_group0() -> Result<bool> {
    Ok(cfg!(target_os = "macos"))
}

/// `sun.nio.ch.Net.canUseIPv6OptionsWithIPv4LocalAddress0()Z`
pub(crate) fn can_use_ipv6_options_with_ipv4_local_address0() -> Result<bool> {
    Ok(true)
}

/// `sun.nio.ch.Net.pollinValue()S` and the five like it: the bits of `poll` of the system.
pub(crate) fn pollin_value() -> Result<i16> {
    Ok(libc::POLLIN)
}

pub(crate) fn pollout_value() -> Result<i16> {
    Ok(libc::POLLOUT)
}

pub(crate) fn pollerr_value() -> Result<i16> {
    Ok(libc::POLLERR)
}

pub(crate) fn pollhup_value() -> Result<i16> {
    Ok(libc::POLLHUP)
}

pub(crate) fn pollnval_value() -> Result<i16> {
    Ok(libc::POLLNVAL)
}

/// A connect that ended shows as a socket that can be written.
pub(crate) fn pollconn_value() -> Result<i16> {
    Ok(libc::POLLOUT)
}

/// `sun.nio.ch.Net.socket0(ZZZZ)I`
///
/// Makes a socket, for a stream or for datagrams, and returns its file descriptor. With
/// `prefer_ipv6`, and IPv6 there, it is a socket of IPv6 that takes IPv4 as well.
pub(crate) fn socket0(
    prefer_ipv6: bool,
    stream: bool,
    reuse: bool,
    _fast_loopback: bool,
) -> Result<i32> {
    let kind = match stream {
        true => libc::SOCK_STREAM,
        false => libc::SOCK_DGRAM,
    };
    let domain = match ipv6_available()? && prefer_ipv6 {
        true => libc::AF_INET6,
        false => libc::AF_INET,
    };
    // SAFETY: the call takes numbers.
    let fd = unsafe { libc::socket(domain, kind, 0) };
    if fd < 0 {
        return throw_socket_error(Errno::last_raw());
    }
    // a socket of IPv6 takes IPv4 too, if the system has IPv4
    let mut refused = None;
    if domain == libc::AF_INET6
        && ipv4_available()?
        && set_int(fd, libc::IPPROTO_IPV6, libc::IPV6_V6ONLY, 0) < 0
    {
        refused = Some((Errno::last_raw(), "Unable to set IPV6_V6ONLY"));
    } else if reuse && set_int(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, 1) < 0 {
        refused = Some((Errno::last_raw(), "Unable to set SO_REUSEADDR"));
    }
    if let Some((errno, what)) = refused {
        // SAFETY: the socket that was made above, which nothing else has.
        unsafe { libc::close(fd) };
        set_pending_socket_exception(&message_of(errno).unwrap_or_else(|| what.to_string()))?;
        return Ok(-1);
    }
    Ok(fd)
}

/// `sun.nio.ch.Net.bind0(Ljava/io/FileDescriptor;ZZLjava/net/InetAddress;I)V`
pub(crate) fn bind0(
    fd_ref: i32,
    prefer_ipv6: bool,
    _use_exclusive_bind: bool,
    address_ref: i32,
    port: i32,
) -> Result<()> {
    let Some(address) = socket_address_of(address_ref, port, prefer_ipv6)? else {
        return Ok(());
    };
    let fd = get_handle(fd_ref)?;
    // Linux takes 127.x.y.255 for an address of this machine. The JDK refuses it, as the
    // other systems do.
    if cfg!(target_os = "linux")
        && matches!(address.ip_scope_port(), Some((IpAddr::V4(ip), _, _)) if ip.is_loopback() && ip.octets()[3] == 255)
    {
        throw_socket_error(libc::EADDRNOTAVAIL)?;
        return Ok(());
    }
    // SAFETY: the address is one that `SocketAddress` made, with its length.
    if unsafe { libc::bind(fd, address.as_ptr(), address.len) } != 0 {
        throw_socket_error(Errno::last_raw())?;
    }
    Ok(())
}

/// `sun.nio.ch.Net.listen(Ljava/io/FileDescriptor;I)V`
pub(crate) fn listen(fd_ref: i32, backlog: i32) -> Result<()> {
    let fd = get_handle(fd_ref)?;
    // SAFETY: the call takes numbers.
    if unsafe { libc::listen(fd, backlog) } < 0 {
        throw_socket_error(Errno::last_raw())?;
    }
    Ok(())
}

/// `sun.nio.ch.Net.connect0(ZLjava/io/FileDescriptor;Ljava/net/InetAddress;I)I`
///
/// Returns 1 for a connection that is made, [`ios::UNAVAILABLE`] for one that is on its way,
/// which a socket that does not wait gives, and [`ios::INTERRUPTED`].
pub(crate) fn connect0(
    prefer_ipv6: bool,
    fd_ref: i32,
    address_ref: i32,
    port: i32,
) -> Result<i32> {
    let Some(address) = socket_address_of(address_ref, port, prefer_ipv6)? else {
        return Ok(ios::THROWN);
    };
    let fd = get_handle(fd_ref)?;
    // What went wrong is asked for right after the call, before anything else the thread
    // does changes it.
    let (returned, errno) = safepoint::blocking(|| {
        // SAFETY: the address is one that `SocketAddress` made, with its length.
        let returned = unsafe { libc::connect(fd, address.as_ptr(), address.len) };
        (returned, Errno::last_raw())
    });
    match (returned, errno) {
        (0, _) => Ok(1),
        (_, libc::EINPROGRESS) => Ok(ios::UNAVAILABLE),
        (_, libc::EINTR) => Ok(ios::INTERRUPTED),
        (_, errno) => throw_socket_error(errno),
    }
}

/// `sun.nio.ch.Net.accept(Ljava/io/FileDescriptor;Ljava/io/FileDescriptor;[Ljava/net/InetSocketAddress;)I`
///
/// Takes the next connection of the listening socket `fd_ref`. Its file descriptor goes into
/// `new_fd_ref`, and the address of its peer into the first element of `addresses_ref`.
/// Returns 1, or [`ios::UNAVAILABLE`] where no connection is there and the socket does not
/// wait, or [`ios::INTERRUPTED`].
pub(crate) fn accept(fd_ref: i32, new_fd_ref: i32, addresses_ref: i32) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    let mut peer = SocketAddress::empty();
    let (new_fd, errno) = safepoint::blocking(|| loop {
        // SAFETY: the address has room for any address, and its length says so.
        let new_fd = unsafe { libc::accept(fd, peer.as_mut_ptr(), &mut peer.len) };
        let errno = Errno::last_raw();
        // a connection that its peer gave up before it was taken: the next one is waited for
        if new_fd >= 0 || errno != libc::ECONNABORTED {
            break (new_fd, errno);
        }
    });
    if new_fd < 0 {
        return match errno {
            libc::EINTR => Ok(ios::INTERRUPTED),
            errno if errno == libc::EAGAIN || errno == libc::EWOULDBLOCK => Ok(ios::UNAVAILABLE),
            errno => {
                let message = message_of(errno).unwrap_or_else(|| "Accept failed".to_string());
                set_pending_io_exception(&message)?;
                Ok(ios::THROWN)
            }
        };
    }
    HEAP.set_object_field_value(new_fd_ref, "java/io/FileDescriptor", "fd", vec![new_fd])?;

    let (ip, scope_id, port) =
        peer.ip_scope_port()
            .unwrap_or((IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0, 0));
    let address_ref = create_inet_address_of_a_host(ip, scope_id, 0)?;
    let socket_address_ref = Executor::invoke_args_constructor(
        "java/net/InetSocketAddress",
        "<init>:(Ljava/net/InetAddress;I)V",
        &[address_ref.into(), i32::from(port).into()],
        None,
    )?;
    HEAP.set_array_value(addresses_ref, 0, vec![socket_address_ref])?;
    Ok(1)
}

/// `sun.nio.ch.Net.shutdown(Ljava/io/FileDescriptor;I)V`
///
/// Ends the reading, the writing or both of a connection. A socket with no connection has
/// nothing to end.
pub(crate) fn shutdown(fd_ref: i32, how: i32) -> Result<()> {
    let fd = get_handle(fd_ref)?;
    let how = match how {
        SHUT_RD => libc::SHUT_RD,
        SHUT_WR => libc::SHUT_WR,
        _ => libc::SHUT_RDWR,
    };
    // SAFETY: the call takes numbers.
    if unsafe { libc::shutdown(fd, how) } < 0 && Errno::last_raw() != libc::ENOTCONN {
        throw_socket_error(Errno::last_raw())?;
    }
    Ok(())
}

/// `sun.nio.ch.Net.localPort(Ljava/io/FileDescriptor;)I`
pub(crate) fn local_port(fd_ref: i32) -> Result<i32> {
    match name_of(get_handle(fd_ref)?, Side::Local) {
        Ok(address) => Ok(address.port()),
        Err(errno) => {
            throw_socket_error(errno)?;
            Ok(-1)
        }
    }
}

/// `sun.nio.ch.Net.localInetAddress(Ljava/io/FileDescriptor;)Ljava/net/InetAddress;`
pub(crate) fn local_inet_address(fd_ref: i32) -> Result<i32> {
    inet_address_of(get_handle(fd_ref)?, Side::Local)
}

/// `sun.nio.ch.Net.remotePort(Ljava/io/FileDescriptor;)I`
pub(crate) fn remote_port(fd_ref: i32) -> Result<i32> {
    match name_of(get_handle(fd_ref)?, Side::Remote) {
        Ok(address) => Ok(address.port()),
        Err(errno) => throw_socket_error(errno),
    }
}

/// `sun.nio.ch.Net.remoteInetAddress(Ljava/io/FileDescriptor;)Ljava/net/InetAddress;`
pub(crate) fn remote_inet_address(fd_ref: i32) -> Result<i32> {
    inet_address_of(get_handle(fd_ref)?, Side::Remote)
}

/// `sun.nio.ch.Net.getIntOption0(Ljava/io/FileDescriptor;ZII)I`
///
/// The value of the option `option` of the level `level`, which are numbers of the system.
/// An option is an `int`, but for the time that a close waits, which is -1 where it is off.
pub(crate) fn get_int_option0(
    fd_ref: i32,
    may_need_conversion: bool,
    level: i32,
    option: i32,
) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    let got = match (level, option) {
        (libc::SOL_SOCKET, libc::SO_LINGER) => get::<libc::linger>(fd, level, option)
            .map(|linger| linger_as_java(linger, may_need_conversion)),
        (libc::IPPROTO_IP, libc::IP_MULTICAST_TTL | libc::IP_MULTICAST_LOOP) => {
            get::<u8>(fd, level, option).map(i32::from)
        }
        _ => get::<i32>(fd, level, option).map(|value| {
            let is_buffer = level == libc::SOL_SOCKET
                && (option == libc::SO_SNDBUF || option == libc::SO_RCVBUF);
            // Linux tells twice the size that was set
            match may_need_conversion && is_buffer && cfg!(target_os = "linux") {
                true => value / 2,
                false => value,
            }
        }),
    };
    match got {
        Ok(value) => Ok(value),
        Err(errno) => {
            let message = message_of(errno);
            set_pending_socket_exception(
                &message.unwrap_or_else(|| "sun.nio.ch.Net.getIntOption".to_string()),
            )?;
            Ok(-1)
        }
    }
}

/// `sun.nio.ch.Net.setIntOption0(Ljava/io/FileDescriptor;ZIIIZ)V`
pub(crate) fn set_int_option0(
    fd_ref: i32,
    may_need_conversion: bool,
    level: i32,
    option: i32,
    value: i32,
    _is_ipv6: bool,
) -> Result<()> {
    let fd = get_handle(fd_ref)?;
    let set = match (level, option) {
        (libc::SOL_SOCKET, libc::SO_LINGER) => set(fd, level, option, &linger_of_java(value)),
        (libc::IPPROTO_IP, libc::IP_MULTICAST_TTL | libc::IP_MULTICAST_LOOP) => {
            set(fd, level, option, &(value as u8))
        }
        _ if may_need_conversion => set_converted(fd, level, option, value),
        _ => set_int(fd, level, option, value),
    };
    if set < 0 {
        let message = message_of(Errno::last_raw());
        set_pending_socket_exception(
            &message.unwrap_or_else(|| "sun.nio.ch.Net.setIntOption".to_string()),
        )?;
    }
    Ok(())
}

/// `sun.nio.ch.Net.poll(Ljava/io/FileDescriptor;IJ)I`
///
/// Waits until the socket is ready for one of `events`, for `timeout` milliseconds at the
/// most, or with no end if that is negative. Returns the events that it is ready for: none
/// if the time ran out or a signal came.
pub(crate) fn poll(fd_ref: i32, events: i32, timeout: i64) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    match wait_for(fd, events as i16, timeout) {
        Ok(ready) => Ok(i32::from(ready)),
        Err(libc::EINTR) => Ok(0),
        Err(errno) => throw_socket_error(errno),
    }
}

/// `sun.nio.ch.Net.pollConnect(Ljava/io/FileDescriptor;J)Z`
///
/// Waits for a connect that is on its way, as [`poll`] waits. Returns whether the connection
/// is made, and throws if it failed.
pub(crate) fn poll_connect(fd_ref: i32, timeout: i64) -> Result<bool> {
    let fd = get_handle(fd_ref)?;
    let ready = match wait_for(fd, libc::POLLOUT, timeout) {
        Ok(0) | Err(libc::EINTR) => return Ok(false),
        Ok(ready) => ready,
        Err(errno) => {
            let message = message_of(errno).unwrap_or_else(|| "poll failed".to_string());
            set_pending_io_exception(&message)?;
            return Ok(false);
        }
    };
    // the socket tells how the connect ended
    let failed = match get::<i32>(fd, libc::SOL_SOCKET, libc::SO_ERROR) {
        Err(errno) => Some(errno),
        Ok(0) if ready & libc::POLLHUP != 0 => Some(libc::ENOTCONN),
        Ok(0) => None,
        Ok(error) => Some(error),
    };
    match failed {
        Some(errno) => {
            throw_socket_error(errno)?;
            Ok(false)
        }
        None => Ok(true),
    }
}

/// `sun.nio.ch.Net.available(Ljava/io/FileDescriptor;)I`: how many bytes can be read of the
/// socket with no wait.
pub(crate) fn available(fd_ref: i32) -> Result<i32> {
    let fd = get_handle(fd_ref)?;
    let mut count: libc::c_int = 0;
    // SAFETY: `FIONREAD` writes one `int`.
    if unsafe { libc::ioctl(fd, libc::FIONREAD, &mut count) } != 0 {
        return throw_socket_error(Errno::last_raw());
    }
    Ok(count)
}

/// What a read or a write of `count` bytes gives the JDK (`convertReturnVal`): the count, the
/// end of the stream for a read of nothing, or what tells that nothing was done, and why. Any
/// other error is an `IOException` with the message of the system.
pub(crate) fn counted(count: isize, errno: i32, reading: bool) -> Result<i64> {
    match count {
        0 if reading => Ok(i64::from(ios::EOF)),
        count if count >= 0 => Ok(count as i64),
        _ if errno == libc::EAGAIN || errno == libc::EWOULDBLOCK => {
            Ok(i64::from(ios::UNAVAILABLE))
        }
        _ if errno == libc::EINTR => Ok(i64::from(ios::INTERRUPTED)),
        _ => {
            let what = match reading {
                true => "Read failed",
                false => "Write failed",
            };
            throw_io_exception(errno, what)?;
            Ok(i64::from(ios::THROWN))
        }
    }
}

/// The message of the system for the error `errno`, as `strerror` gives it, which is what the
/// JDK puts in an exception.
pub(crate) fn message_of(errno: i32) -> Option<String> {
    let mut text = [0 as libc::c_char; 1024];
    // SAFETY: the buffer is writable for its whole length, which is passed along, and holds a
    // string that ends with a zero after a call that succeeds.
    unsafe {
        if libc::strerror_r(errno, text.as_mut_ptr(), text.len()) != 0 {
            return None;
        }
        Some(CStr::from_ptr(text.as_ptr()).to_string_lossy().into_owned())
    }
}

/// Throws an `IOException` with the message of the system for the error `errno`, or with `what`
/// where the system has none.
pub(crate) fn throw_io_exception(errno: i32, what: &str) -> Result<()> {
    set_pending_io_exception(&message_of(errno).unwrap_or_else(|| what.to_string()))
}

/// Throws what the JDK throws for the error `errno` of a socket (`handleSocketError`), with
/// the message of the system, and returns [`ios::THROWN`]. A connect that is on its way is no
/// error: that returns 0.
fn throw_socket_error(errno: i32) -> Result<i32> {
    let Some(class_name) = exception_of(errno) else {
        return Ok(0);
    };
    let message = message_of(errno).unwrap_or_else(|| "NioSocketError".to_string());
    set_pending_exception_with_message(class_name, &message)?;
    Ok(ios::THROWN)
}

/// The class of the exception for the error `errno` of a socket, and none for a connect that
/// is on its way.
fn exception_of(errno: i32) -> Option<&'static str> {
    Some(match errno {
        libc::EINPROGRESS => return None,
        libc::EPROTO => "java/net/ProtocolException",
        libc::ECONNREFUSED | libc::ETIMEDOUT | libc::ENOTCONN => "java/net/ConnectException",
        libc::EHOSTUNREACH => "java/net/NoRouteToHostException",
        libc::EADDRINUSE | libc::EADDRNOTAVAIL | libc::EACCES => "java/net/BindException",
        _ => "java/net/SocketException",
    })
}

/// Which end of a connection an address is asked of.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Local,
    Remote,
}

/// The address of one end of the socket `fd`, or the number of the error of the system.
fn name_of(fd: i32, side: Side) -> std::result::Result<SocketAddress, i32> {
    let mut address = SocketAddress::empty();
    // SAFETY: the address has room for any address, and its length says so.
    let returned = unsafe {
        match side {
            Side::Local => libc::getsockname(fd, address.as_mut_ptr(), &mut address.len),
            Side::Remote => libc::getpeername(fd, address.as_mut_ptr(), &mut address.len),
        }
    };
    match returned {
        0 => Ok(address),
        // A BSD says this of a socket whose connection was reset. The JDK expects a local
        // address of every socket, so it gets the address that a socket has before it is
        // bound.
        _ if side == Side::Local
            && cfg!(not(target_os = "linux"))
            && Errno::last_raw() == libc::ECONNRESET =>
        {
            Ok(SocketAddress::of(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0, 0))
        }
        _ => Err(Errno::last_raw()),
    }
}

/// The `InetAddress` of one end of the socket `fd`, or null with an exception.
fn inet_address_of(fd: i32, side: Side) -> Result<i32> {
    let address = match name_of(fd, side) {
        Ok(address) => address,
        Err(errno) => {
            throw_socket_error(errno)?;
            return Ok(0);
        }
    };
    match address.ip_scope_port() {
        Some((ip, scope_id, _)) => create_inet_address_of_a_host(ip, scope_id, 0),
        None => Ok(0),
    }
}

/// The address `address_ref` with `port` as the system takes it, or none with a
/// `SocketException` where the system has no IPv6 for an address of IPv6.
fn socket_address_of(
    address_ref: i32,
    port: i32,
    prefer_ipv6: bool,
) -> Result<Option<SocketAddress>> {
    let for_the_system = match java_inet_address(address_ref)? {
        Some(address) => for_the_system(address, ipv6_available()?, prefer_ipv6),
        None => None,
    };
    match for_the_system {
        Some((ip, scope_id)) => Ok(Some(SocketAddress::of(ip, scope_id, port as u16))),
        None => {
            set_pending_socket_exception("Protocol family unavailable")?;
            Ok(None)
        }
    }
}

/// The address and the scope that the system gets for the address `address` of Java
/// (`NET_InetAddressToSockaddr`).
///
/// With IPv6 there, an address of IPv6 stays one. An address of IPv4 becomes one of IPv6 that
/// maps it if `prefer_ipv6` is set, which is how a socket of IPv6 names a peer of IPv4. The
/// address for any address of IPv4 becomes the one for any address of IPv6. Without IPv6 the
/// system gets an address of IPv4 as it is, and has nothing for one of IPv6.
fn for_the_system(
    address: JavaInetAddress,
    ipv6_available: bool,
    prefer_ipv6: bool,
) -> Option<(IpAddr, u32)> {
    match address {
        JavaInetAddress::V6(ip, scope_id) if ipv6_available => Some((IpAddr::V6(ip), scope_id)),
        JavaInetAddress::V6(..) => None,
        JavaInetAddress::V4(ip) if ipv6_available && prefer_ipv6 => {
            let mapped = match ip.is_unspecified() {
                true => Ipv6Addr::UNSPECIFIED,
                false => ip.to_ipv6_mapped(),
            };
            Some((IpAddr::V6(mapped), 0))
        }
        JavaInetAddress::V4(ip) => Some((IpAddr::V4(ip), 0)),
    }
}

/// An address of a socket as the system has it, of IPv4 or of IPv6, with its length.
struct SocketAddress {
    storage: libc::sockaddr_storage,
    len: libc::socklen_t,
}

impl SocketAddress {
    /// Room for an address that the system writes.
    fn empty() -> Self {
        Self {
            // SAFETY: a struct of numbers, of which zero is a value of each.
            storage: unsafe { zeroed() },
            len: size_of::<libc::sockaddr_storage>() as libc::socklen_t,
        }
    }

    fn of(ip: IpAddr, scope_id: u32, port: u16) -> Self {
        let mut address = Self::empty();
        match ip {
            IpAddr::V4(ip) => {
                // SAFETY: the storage has room for, and the alignment of, any address.
                let v4 = unsafe { &mut *(&raw mut address.storage).cast::<libc::sockaddr_in>() };
                v4.sin_family = libc::AF_INET as libc::sa_family_t;
                v4.sin_port = port.to_be();
                v4.sin_addr.s_addr = u32::from_ne_bytes(ip.octets());
                address.len = size_of::<libc::sockaddr_in>() as libc::socklen_t;
            }
            IpAddr::V6(ip) => {
                // SAFETY: as above.
                let v6 = unsafe { &mut *(&raw mut address.storage).cast::<libc::sockaddr_in6>() };
                v6.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                v6.sin6_port = port.to_be();
                v6.sin6_addr.s6_addr = ip.octets();
                v6.sin6_scope_id = scope_id;
                address.len = size_of::<libc::sockaddr_in6>() as libc::socklen_t;
            }
        }
        // a BSD has the length of an address in the address as well
        #[cfg(any(target_os = "macos", target_os = "freebsd"))]
        {
            address.storage.ss_len = address.len as u8;
        }
        address
    }

    fn as_ptr(&self) -> *const libc::sockaddr {
        (&raw const self.storage).cast()
    }

    fn as_mut_ptr(&mut self) -> *mut libc::sockaddr {
        (&raw mut self.storage).cast()
    }

    /// The address, its scope and its port (`NET_SockaddrToInetAddress`), or none for an
    /// address that is neither of IPv4 nor of IPv6. An address of IPv6 that maps one of IPv4
    /// is given as that one: a socket of IPv6 has such a peer for a connection of IPv4.
    fn ip_scope_port(&self) -> Option<(IpAddr, u32, u16)> {
        match i32::from(self.storage.ss_family) {
            libc::AF_INET => {
                // SAFETY: the family says which address the storage holds.
                let v4 = unsafe { &*(&raw const self.storage).cast::<libc::sockaddr_in>() };
                let ip = Ipv4Addr::from(v4.sin_addr.s_addr.to_ne_bytes());
                Some((IpAddr::V4(ip), 0, u16::from_be(v4.sin_port)))
            }
            libc::AF_INET6 => {
                // SAFETY: as above.
                let v6 = unsafe { &*(&raw const self.storage).cast::<libc::sockaddr_in6>() };
                let ip = Ipv6Addr::from(v6.sin6_addr.s6_addr);
                let port = u16::from_be(v6.sin6_port);
                match ip.to_ipv4_mapped() {
                    Some(mapped) => Some((IpAddr::V4(mapped), 0, port)),
                    None => Some((IpAddr::V6(ip), v6.sin6_scope_id, port)),
                }
            }
            _ => None,
        }
    }

    fn port(&self) -> i32 {
        self.ip_scope_port()
            .map_or(0, |(_, _, port)| i32::from(port))
    }
}

/// Waits until `fd` is ready for one of `events`, for `timeout` milliseconds at the most, or
/// with no end if that is negative. Returns the events that it is ready for, which are none
/// if the time ran out, or the number of the error of the system.
fn wait_for(fd: i32, events: i16, timeout: i64) -> std::result::Result<i16, i32> {
    let timeout = timeout.clamp(-1, i64::from(i32::MAX)) as libc::c_int;
    let mut polled = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    let (returned, errno) = safepoint::blocking(|| {
        // SAFETY: one `pollfd` is given, and one is said to be.
        let returned = unsafe { libc::poll(&mut polled, 1, timeout) };
        (returned, Errno::last_raw())
    });
    match returned {
        returned if returned >= 0 => Ok(polled.revents),
        _ => Err(errno),
    }
}

/// The option `option` of the level `level` of the socket `fd`, which the system has as a
/// `T`, or the number of the error of the system.
fn get<T>(fd: i32, level: i32, option: i32) -> std::result::Result<T, i32> {
    // SAFETY: `T` is a number or a struct of numbers, of which zero is a value, and the
    // system is told its size.
    unsafe {
        let mut value: T = zeroed();
        let mut len = size_of::<T>() as libc::socklen_t;
        match libc::getsockopt(fd, level, option, (&raw mut value).cast(), &mut len) {
            0 => Ok(value),
            _ => Err(Errno::last_raw()),
        }
    }
}

/// Sets the option `option` of the level `level` of the socket `fd` to `value`. Returns what
/// the system returns: 0, or -1 with its error number set.
fn set<T>(fd: i32, level: i32, option: i32, value: &T) -> i32 {
    // SAFETY: the system reads as many bytes of the value as it is told the value has.
    unsafe {
        libc::setsockopt(
            fd,
            level,
            option,
            (value as *const T).cast(),
            size_of::<T>() as libc::socklen_t,
        )
    }
}

fn set_int(fd: i32, level: i32, option: i32, value: i32) -> i32 {
    set(fd, level, option, &value)
}

/// Sets an option that the JDK asks to be set as its own code for the system sets it
/// (`NET_SetSockOpt`): a value that the system would refuse or take another way is changed
/// to what the program means.
fn set_converted(fd: i32, level: i32, option: i32, value: i32) -> i32 {
    let is_of_socket = level == libc::SOL_SOCKET;
    let value = match option {
        libc::IP_TOS if level == libc::IPPROTO_IP => value & TYPE_OF_SERVICE_BITS,
        // the system refuses a buffer for what is received that is too small
        libc::SO_RCVBUF if is_of_socket && value < 1024 => 1024,
        // a BSD refuses a buffer that is larger than it allows
        libc::SO_SNDBUF | libc::SO_RCVBUF if is_of_socket && cfg!(not(target_os = "linux")) => {
            value.min(largest_buffer())
        }
        _ => value,
    };
    // on a BSD, sockets of datagrams share a port by another option
    if cfg!(not(target_os = "linux")) && is_of_socket && option == libc::SO_REUSEADDR {
        match get::<i32>(fd, libc::SOL_SOCKET, libc::SO_TYPE) {
            Ok(libc::SOCK_DGRAM) => {
                if set_int(fd, level, libc::SO_REUSEPORT, value) < 0 {
                    return -1;
                }
            }
            Ok(_) => {}
            Err(_) => return -1,
        }
    }
    set_int(fd, level, option, value)
}

/// The largest buffer that a socket of a BSD can have: four fifths of `kern.ipc.maxsockbuf`,
/// as the JDK takes it.
#[cfg(target_os = "macos")]
fn largest_buffer() -> i32 {
    let mut largest: libc::c_int = 0;
    let mut len = size_of::<libc::c_int>();
    // SAFETY: the name ends with a zero, and the system writes one `int`, as it is told.
    let asked = unsafe {
        libc::sysctlbyname(
            c"kern.ipc.maxsockbuf".as_ptr(),
            (&raw mut largest).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    match asked {
        0 => largest / 5 * 4,
        _ => 1024 / 5 * 4,
    }
}

#[cfg(not(target_os = "macos"))]
fn largest_buffer() -> i32 {
    i32::MAX
}

/// The time that a close waits for what is not sent yet, as Java has it: seconds, or -1
/// where the socket does not wait.
fn linger_as_java(linger: libc::linger, may_need_conversion: bool) -> i32 {
    if linger.l_onoff == 0 {
        return -1;
    }
    // macOS keeps the time in 16 bits of the number
    match may_need_conversion && cfg!(target_os = "macos") {
        true => i32::from(linger.l_linger as u16),
        false => linger.l_linger,
    }
}

fn linger_of_java(seconds: i32) -> libc::linger {
    match seconds >= 0 {
        true => libc::linger {
            l_onoff: 1,
            l_linger: seconds,
        },
        false => libc::linger {
            l_onoff: 0,
            l_linger: 0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPBACK: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 1);

    #[test]
    fn should_give_the_system_an_address_of_the_family_of_its_socket() {
        let v4 = JavaInetAddress::V4(LOOPBACK);
        let v6 = JavaInetAddress::V6(Ipv6Addr::LOCALHOST, 3);
        let any = JavaInetAddress::V4(Ipv4Addr::UNSPECIFIED);

        // a socket of IPv6 names a peer of IPv4 by an address that maps it
        let mapped = IpAddr::V6("::ffff:127.0.0.1".parse().unwrap());
        assert_eq!(for_the_system(v4, true, true), Some((mapped, 0)));
        // and any address of IPv4 by any address of IPv6
        let any_v6 = IpAddr::V6(Ipv6Addr::UNSPECIFIED);
        assert_eq!(for_the_system(any, true, true), Some((any_v6, 0)));
        // a socket of IPv4 gets the address as it is
        assert_eq!(
            for_the_system(v4, true, false),
            Some((IpAddr::V4(LOOPBACK), 0))
        );
        assert_eq!(
            for_the_system(v4, false, true),
            Some((IpAddr::V4(LOOPBACK), 0))
        );
        // an address of IPv6 keeps its scope, and needs IPv6
        let localhost = IpAddr::V6(Ipv6Addr::LOCALHOST);
        assert_eq!(for_the_system(v6, true, false), Some((localhost, 3)));
        assert_eq!(for_the_system(v6, false, true), None);
    }

    #[test]
    fn should_keep_an_address_through_the_form_of_the_system() {
        let v4 = SocketAddress::of(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)), 0, 25565);
        assert_eq!(i32::from(v4.storage.ss_family), libc::AF_INET);
        assert_eq!(v4.len as usize, size_of::<libc::sockaddr_in>());
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
        assert_eq!(v4.ip_scope_port(), Some((ip, 0, 25565)));
        assert_eq!(v4.port(), 25565);
        // the port and the address are in the order of the network, on any machine
        // SAFETY: the address was made as one of IPv4.
        let raw = unsafe { &*(&raw const v4.storage).cast::<libc::sockaddr_in>() };
        assert_eq!(raw.sin_port.to_ne_bytes(), [0x63, 0xdd]);
        assert_eq!(raw.sin_addr.s_addr.to_ne_bytes(), [192, 168, 1, 20]);

        let link_local: Ipv6Addr = "fe80::1".parse().unwrap();
        let v6 = SocketAddress::of(IpAddr::V6(link_local), 7, 443);
        assert_eq!(i32::from(v6.storage.ss_family), libc::AF_INET6);
        assert_eq!(v6.len as usize, size_of::<libc::sockaddr_in6>());
        assert_eq!(v6.ip_scope_port(), Some((IpAddr::V6(link_local), 7, 443)));
    }

    #[test]
    fn should_give_an_address_that_maps_one_of_ipv4_as_that_one() {
        let mapped: Ipv6Addr = "::ffff:10.1.2.3".parse().unwrap();
        let address = SocketAddress::of(IpAddr::V6(mapped), 0, 80);
        let ip = IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3));
        assert_eq!(address.ip_scope_port(), Some((ip, 0, 80)));
        // an address that the system has not written is of no family
        assert_eq!(SocketAddress::empty().ip_scope_port(), None);
        assert_eq!(SocketAddress::empty().port(), 0);
    }

    #[test]
    fn should_name_the_exception_of_an_error_of_a_socket() {
        assert_eq!(
            exception_of(libc::ECONNREFUSED),
            Some("java/net/ConnectException")
        );
        assert_eq!(
            exception_of(libc::ETIMEDOUT),
            Some("java/net/ConnectException")
        );
        assert_eq!(
            exception_of(libc::EADDRINUSE),
            Some("java/net/BindException")
        );
        assert_eq!(exception_of(libc::EACCES), Some("java/net/BindException"));
        assert_eq!(
            exception_of(libc::EHOSTUNREACH),
            Some("java/net/NoRouteToHostException")
        );
        assert_eq!(
            exception_of(libc::EPROTO),
            Some("java/net/ProtocolException")
        );
        assert_eq!(exception_of(libc::EPIPE), Some("java/net/SocketException"));
        // a connect that is on its way is no error
        assert_eq!(exception_of(libc::EINPROGRESS), None);
        assert_eq!(
            message_of(libc::ECONNREFUSED).as_deref(),
            Some("Connection refused")
        );
    }

    #[test]
    fn should_have_the_time_of_a_close_as_java_has_it() {
        let off = linger_of_java(-1);
        assert_eq!((off.l_onoff, off.l_linger), (0, 0));
        assert_eq!(linger_as_java(off, true), -1);
        let on = linger_of_java(30);
        assert_eq!((on.l_onoff, on.l_linger), (1, 30));
        assert_eq!(linger_as_java(on, true), 30);
        assert_eq!(linger_as_java(linger_of_java(0), false), 0);
    }

    #[test]
    fn should_make_a_connection_on_this_machine_and_tell_its_ends() {
        // SAFETY: sockets that this test makes and closes, with addresses of `SocketAddress`.
        unsafe {
            let listener = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            assert!(listener >= 0);
            let any_port = SocketAddress::of(IpAddr::V4(LOOPBACK), 0, 0);
            assert_eq!(libc::bind(listener, any_port.as_ptr(), any_port.len), 0);
            assert_eq!(libc::listen(listener, 1), 0);
            let bound = name_of(listener, Side::Local).unwrap();
            let (ip, _, port) = bound.ip_scope_port().unwrap();
            assert_eq!(ip, IpAddr::V4(LOOPBACK));
            assert_ne!(port, 0);
            // nothing has come yet
            assert_eq!(wait_for(listener, libc::POLLIN, 0), Ok(0));

            let client = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            assert_eq!(libc::connect(client, bound.as_ptr(), bound.len), 0);
            assert_eq!(
                name_of(client, Side::Remote).unwrap().port(),
                i32::from(port)
            );
            // the connection is there to be taken, and the client can write
            assert_eq!(wait_for(listener, libc::POLLIN, 5_000), Ok(libc::POLLIN));
            assert_ne!(
                wait_for(client, libc::POLLOUT, 5_000).unwrap() & libc::POLLOUT,
                0
            );

            // an option goes in and comes out
            assert_eq!(
                get::<i32>(client, libc::SOL_SOCKET, libc::SO_KEEPALIVE),
                Ok(0)
            );
            assert_eq!(set_int(client, libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1), 0);
            assert_ne!(
                get::<i32>(client, libc::SOL_SOCKET, libc::SO_KEEPALIVE),
                Ok(0)
            );
            assert_eq!(
                set_converted(client, libc::SOL_SOCKET, libc::SO_RCVBUF, 1),
                0
            );
            assert!(get::<i32>(client, libc::SOL_SOCKET, libc::SO_RCVBUF).unwrap() >= 1024);

            // a socket with no peer has no remote address
            assert_eq!(name_of(listener, Side::Remote).err(), Some(libc::ENOTCONN));
            libc::close(client);
            libc::close(listener);
        }
    }
}
