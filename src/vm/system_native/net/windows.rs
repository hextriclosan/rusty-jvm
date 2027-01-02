//! The natives of `sun.nio.ch.Net`, of `sun.nio.ch.SocketDispatcher` and of `sun.nio.ch.IOUtil` on
//! Windows, by Winsock.
//!
//! A socket is a handle there. The JDK keeps it as an `int` in the field `fd` of a
//! `java.io.FileDescriptor`, as handles have no more than 32 bits that count.

use super::address::{address_for_the_system, give_the_connection};
use super::ios;
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_exception_with_message, set_pending_io_exception,
};
use crate::vm::heap::heap::HEAP;
use crate::vm::safepoint;
use crate::vm::system_native::inet_address::ipv6_available;
use crate::vm::system_native::network_interface::create_inet_address_of_a_host;
use crate::vm::system_native::platform_native_dispatcher::windows_helpers::message_of_the_system;
use std::mem::{size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr::{null, null_mut};
use std::sync::Once;
use winapi::shared::minwindef::DWORD;
use winapi::shared::ws2def::{AF_INET, AF_INET6, SOCKADDR, SOCKADDR_IN, SOCKADDR_STORAGE, WSABUF};
use winapi::shared::ws2ipdef::SOCKADDR_IN6_LH;
use winapi::um::handleapi::SetHandleInformation;
use winapi::um::winbase::HANDLE_FLAG_INHERIT;
use winapi::um::winnt::HANDLE;
use winapi::um::winsock2 as ws;
use winapi::um::winsock2::{fd_set, linger, timeval, SOCKET, SOCKET_ERROR};

/// `sun.nio.ch.Net.SHUT_RD` and `SHUT_WR`. Any other number is both.
const SHUT_RD: i32 = 0;
const SHUT_WR: i32 = 1;
const SD_RECEIVE: i32 = 0;
const SD_SEND: i32 = 1;
const SD_BOTH: i32 = 2;

const SOL_SOCKET: i32 = 0xffff;
const SO_REUSEADDR: i32 = 0x0004;
const SO_LINGER: i32 = 0x0080;
const SO_ERROR: i32 = 0x1007;
const SO_TYPE: i32 = 0x1008;
const SO_EXCLUSIVEADDRUSE: i32 = !SO_REUSEADDR;
const SOCK_STREAM: i32 = 1;
const SOCK_DGRAM: i32 = 2;
const IPPROTO_IP: i32 = 0;
const IPPROTO_IPV6: i32 = 41;
const IP_TOS: i32 = 3;
const IP_MULTICAST_LOOP: i32 = 11;
const IPV6_V6ONLY: i32 = 27;
const IPV6_TCLASS: i32 = 39;
const MSG_OOB: i32 = 1;

const POLLIN: i16 = 0x0300;
const POLLOUT: i16 = 0x0010;
const POLLERR: i16 = 0x0001;
const POLLHUP: i16 = 0x0002;
const POLLNVAL: i16 = 0x0004;

/// Whether sockets of datagrams tell of an address that took none (`SIO_UDP_CONNRESET`).
const SIO_UDP_CONNRESET: DWORD = 0x9800_000c;
/// A shorter way for the connections of this machine (`SIO_LOOPBACK_FAST_PATH`).
const SIO_LOOPBACK_FAST_PATH: DWORD = 0x9800_0010;
/// How long and how often a connect tries (`SIO_TCP_INITIAL_RTO`).
const SIO_TCP_INITIAL_RTO: DWORD = 0x9800_0011;

/// The bits of the type of service that a program may set (`IPTOS_TOS_MASK` and
/// `IPTOS_PREC_MASK` of the JDK).
const TYPE_OF_SERVICE_BITS: i32 = 0x1e | 0xe0;

/// The most bytes of one read or write (`MAX_BUFFER_SIZE` of the JDK).
const MOST_AT_ONCE: usize = 128 * 1024;

/// Makes Winsock ready, before the first socket of the process.
fn start_winsock() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        // SAFETY: the call writes to the structure it is given. It is never undone: the process
        // has sockets for as long as it lives.
        unsafe {
            let mut data: ws::WSADATA = zeroed();
            ws::WSAStartup(0x0202, &mut data);
        }
    });
}

/// What went wrong with the last call of this thread.
fn last_error() -> i32 {
    // SAFETY: the call takes nothing.
    unsafe { ws::WSAGetLastError() }
}

/// The socket of the `java.io.FileDescriptor` `fd_ref`.
fn socket_of(fd_ref: i32) -> Result<SOCKET> {
    Ok(number_of(fd_ref)? as SOCKET)
}

fn number_of(fd_ref: i32) -> Result<i32> {
    Ok(HEAP.get_object_field_value(fd_ref, "java/io/FileDescriptor", "fd")?[0])
}

/// `sun.nio.ch.Net.initIDs()V`
pub(crate) fn init_ids() -> Result<()> {
    start_winsock();
    Ok(())
}

/// `sun.nio.ch.Net.isIPv6Available0()Z`
pub(crate) fn is_ipv6_available0() -> Result<bool> {
    ipv6_available()
}

/// `sun.nio.ch.Net.isReusePortAvailable0()Z`: a thing of a Unix, which Windows does not have.
pub(crate) fn is_reuse_port_available0() -> Result<bool> {
    Ok(false)
}

/// `sun.nio.ch.Net.isExclusiveBindAvailable()I`
pub(crate) fn is_exclusive_bind_available() -> Result<i32> {
    Ok(1)
}

/// `sun.nio.ch.Net.shouldShutdownWriteBeforeClose0()Z`
pub(crate) fn should_shutdown_write_before_close0() -> Result<bool> {
    Ok(true)
}

/// `sun.nio.ch.Net.shouldSetBothIPv4AndIPv6Options0()Z`
pub(crate) fn should_set_both_ipv4_and_ipv6_options0() -> Result<bool> {
    Ok(true)
}

/// `sun.nio.ch.Net.canIPv6SocketJoinIPv4Group0()Z`
pub(crate) fn can_ipv6_socket_join_ipv4_group0() -> Result<bool> {
    Ok(true)
}

/// `sun.nio.ch.Net.canJoin6WithIPv4Group0()Z`
pub(crate) fn can_join6_with_ipv4_group0() -> Result<bool> {
    Ok(false)
}

/// `sun.nio.ch.Net.canUseIPv6OptionsWithIPv4LocalAddress0()Z`
pub(crate) fn can_use_ipv6_options_with_ipv4_local_address0() -> Result<bool> {
    Ok(false)
}

/// `sun.nio.ch.Net.pollinValue()S` and the five like it: the bits of `WSAPoll`.
pub(crate) fn pollin_value() -> Result<i16> {
    Ok(POLLIN)
}

pub(crate) fn pollout_value() -> Result<i16> {
    Ok(POLLOUT)
}

pub(crate) fn pollerr_value() -> Result<i16> {
    Ok(POLLERR)
}

pub(crate) fn pollhup_value() -> Result<i16> {
    Ok(POLLHUP)
}

pub(crate) fn pollnval_value() -> Result<i16> {
    Ok(POLLNVAL)
}

/// A connect that ended shows as a socket that can be written.
pub(crate) fn pollconn_value() -> Result<i16> {
    Ok(POLLOUT)
}

/// `sun.nio.ch.Net.socket0(ZZZZ)I`
///
/// Makes a socket, for a stream or for datagrams, and returns it. With `prefer_ipv6` it is a socket
/// of IPv6 that takes IPv4 as well.
pub(crate) fn socket0(
    prefer_ipv6: bool,
    stream: bool,
    _reuse: bool,
    fast_loopback: bool,
) -> Result<i32> {
    start_winsock();
    let (domain, kind) = (
        if prefer_ipv6 { AF_INET6 } else { AF_INET },
        if stream { SOCK_STREAM } else { SOCK_DGRAM },
    );
    // SAFETY: the call takes numbers.
    let socket = unsafe { ws::socket(domain, kind, 0) };
    if socket == ws::INVALID_SOCKET {
        return throw(last_error(), "socket");
    }
    keep_from_children(socket);
    if domain == AF_INET6 {
        // it takes IPv4 too, and where it cannot it is one of IPv6 alone
        set(socket, IPPROTO_IPV6, IPV6_V6ONLY, &0i32);
    }
    if !stream {
        control(socket, SIO_UDP_CONNRESET, &0i32);
    } else if fast_loopback {
        // newer systems do not know it, and need none
        control(socket, SIO_LOOPBACK_FAST_PATH, &1i32);
    }
    Ok(socket as i32)
}

/// Keeps the socket from the processes that this one starts.
fn keep_from_children(socket: SOCKET) {
    // SAFETY: the call takes a handle and numbers.
    unsafe { SetHandleInformation(socket as HANDLE, HANDLE_FLAG_INHERIT, 0) };
}

/// Sets something of the socket that has no option, to `value`. Returns whether the system did it.
fn control<T>(socket: SOCKET, code: DWORD, value: &T) -> bool {
    let mut returned: DWORD = 0;
    // SAFETY: the call reads `value`, whose size it is told, and writes one number.
    let result = unsafe {
        ws::WSAIoctl(
            socket,
            code,
            std::ptr::from_ref(value).cast_mut().cast(),
            size_of::<T>() as DWORD,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
            None,
        )
    };
    result != SOCKET_ERROR
}

/// `sun.nio.ch.Net.bind0(Ljava/io/FileDescriptor;ZZLjava/net/InetAddress;I)V`
pub(crate) fn bind0(
    fd_ref: i32,
    prefer_ipv6: bool,
    use_exclusive_bind: bool,
    address_ref: i32,
    port: i32,
) -> Result<()> {
    let Some((ip, scope_id)) = address_for_the_system(address_ref, prefer_ipv6)? else {
        return Ok(());
    };
    let address = SocketAddress::of(ip, scope_id, port as u16);
    let socket = socket_of(fd_ref)?;
    if use_exclusive_bind && get::<i32>(socket, SOL_SOCKET, SO_REUSEADDR) == Ok(0) {
        set(socket, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, &1i32);
    }
    // SAFETY: the address is one that `SocketAddress` made, with its length.
    if unsafe { ws::bind(socket, address.as_ptr(), address.len) } == SOCKET_ERROR {
        // a port that somebody has for themselves is refused as one that nobody may have
        let error = match last_error() {
            ws::WSAEACCES => ws::WSAEADDRINUSE,
            error => error,
        };
        throw(error, "bind")?;
    }
    Ok(())
}

/// `sun.nio.ch.Net.listen(Ljava/io/FileDescriptor;I)V`
pub(crate) fn listen(fd_ref: i32, backlog: i32) -> Result<()> {
    // the system cuts a longer queue to 200, unless the number says that it is meant
    // (`SOMAXCONN_HINT`)
    let backlog = if backlog > 200 { -backlog } else { backlog };
    let socket = socket_of(fd_ref)?;
    // SAFETY: the call takes numbers.
    if unsafe { ws::listen(socket, backlog) } == SOCKET_ERROR {
        throw(last_error(), "listen")?;
    }
    Ok(())
}

/// How often a connect tries again, and after which time (`TCP_INITIAL_RTO_PARAMETERS`).
#[repr(C)]
struct InitialRto {
    rtt: u16,
    max_syn_retransmissions: u8,
}

/// `sun.nio.ch.Net.connect0(ZLjava/io/FileDescriptor;Ljava/net/InetAddress;I)I`
///
/// Returns 1 for a connection that is made, and [`ios::UNAVAILABLE`] for one that is on its way,
/// which a socket that does not wait gives.
pub(crate) fn connect0(
    prefer_ipv6: bool,
    fd_ref: i32,
    address_ref: i32,
    port: i32,
) -> Result<i32> {
    let Some((ip, scope_id)) = address_for_the_system(address_ref, prefer_ipv6)? else {
        return Ok(ios::THROWN);
    };
    let address = SocketAddress::of(ip, scope_id, port as u16);
    let socket = socket_of(fd_ref)?;
    let kind = get::<i32>(socket, SOL_SOCKET, SO_TYPE);
    if kind == Ok(SOCK_STREAM) && is_loopback(ip) {
        // Windows tries for two seconds before it says that nobody listens. On this machine the
        // first answer is the last one.
        const USUAL_TIME: u16 = 0xffff;
        const NEVER_AGAIN: u8 = 0xfe;
        let tries = |max_syn_retransmissions| InitialRto {
            rtt: USUAL_TIME,
            max_syn_retransmissions,
        };
        // an older system takes one more try at the least
        if !control(socket, SIO_TCP_INITIAL_RTO, &tries(NEVER_AGAIN)) {
            control(socket, SIO_TCP_INITIAL_RTO, &tries(1));
        }
    }
    // What went wrong is asked for right after the call, before anything else the thread
    // does changes it.
    let error = safepoint::blocking(|| {
        // SAFETY: the address is one that `SocketAddress` made, with its length.
        match unsafe { ws::connect(socket, address.as_ptr(), address.len) } {
            0 => None,
            _ => Some(last_error()),
        }
    });
    match error {
        None => {
            if kind == Ok(SOCK_DGRAM) {
                control(socket, SIO_UDP_CONNRESET, &1i32);
            }
            Ok(1)
        }
        Some(ws::WSAEINPROGRESS | ws::WSAEWOULDBLOCK) => Ok(ios::UNAVAILABLE),
        Some(error) => throw(error, "connect"),
    }
}

/// Whether the address is one of this machine, also where it is one of IPv6 that maps one of IPv4.
fn is_loopback(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// `sun.nio.ch.Net.accept(Ljava/io/FileDescriptor;Ljava/io/FileDescriptor;[Ljava/net/InetSocketAddress;)I`
///
/// Takes the next connection of the listening socket `fd_ref`. Its number goes into `new_fd_ref`,
/// and the address of its peer into the first element of `addresses_ref`. Returns 1, or
/// [`ios::UNAVAILABLE`] where no connection is there and the socket does not wait.
pub(crate) fn accept(fd_ref: i32, new_fd_ref: i32, addresses_ref: i32) -> Result<i32> {
    let socket = socket_of(fd_ref)?;
    let mut peer = SocketAddress::empty();
    let accepted = safepoint::blocking(|| {
        // SAFETY: the address has room for any address, and its length says so.
        match unsafe { ws::accept(socket, peer.as_mut_ptr(), &mut peer.len) } {
            ws::INVALID_SOCKET => Err(last_error()),
            accepted => Ok(accepted),
        }
    });
    match accepted {
        Ok(accepted) => {
            keep_from_children(accepted);
            let peer = peer.ip_scope_port();
            give_the_connection(new_fd_ref, accepted as i32, peer, addresses_ref)?;
            Ok(1)
        }
        Err(ws::WSAEWOULDBLOCK) => Ok(ios::UNAVAILABLE),
        Err(error) => throw_io_exception(error, "Accept failed"),
    }
}

/// `sun.nio.ch.Net.shutdown(Ljava/io/FileDescriptor;I)V`
pub(crate) fn shutdown(fd_ref: i32, how: i32) -> Result<()> {
    let how = match how {
        SHUT_RD => SD_RECEIVE,
        SHUT_WR => SD_SEND,
        _ => SD_BOTH,
    };
    let socket = socket_of(fd_ref)?;
    // SAFETY: the call takes numbers.
    if unsafe { ws::shutdown(socket, how) } == SOCKET_ERROR {
        throw(last_error(), "shutdown")?;
    }
    Ok(())
}

/// Which end of a connection an address is asked of.
#[derive(Clone, Copy)]
enum Side {
    Local,
    Remote,
}

/// The address of one end of the socket, or the number of the error.
fn name_of(socket: SOCKET, side: Side) -> std::result::Result<SocketAddress, i32> {
    let mut address = SocketAddress::empty();
    // SAFETY: the address has room for any address, and its length says so.
    let result = unsafe {
        match side {
            Side::Local => ws::getsockname(socket, address.as_mut_ptr(), &mut address.len),
            Side::Remote => ws::getpeername(socket, address.as_mut_ptr(), &mut address.len),
        }
    };
    match result {
        0 => Ok(address),
        _ => Err(last_error()),
    }
}

/// The port of one end of the socket: 0 for a socket that is not bound.
fn port_of(fd_ref: i32, side: Side) -> Result<i32> {
    match name_of(socket_of(fd_ref)?, side) {
        Ok(address) => Ok(address
            .ip_scope_port()
            .map_or(0, |(_, _, port)| port.into())),
        Err(ws::WSAEINVAL) => Ok(0),
        Err(error) => throw(error, "getsockname"),
    }
}

/// The `InetAddress` of one end of the socket, or null with an exception.
fn inet_address_of(fd_ref: i32, side: Side) -> Result<i32> {
    match name_of(socket_of(fd_ref)?, side) {
        Ok(address) => match address.ip_scope_port() {
            Some((ip, scope_id, _)) => create_inet_address_of_a_host(ip, scope_id, 0),
            None => Ok(0),
        },
        Err(error) => {
            throw(error, "getsockname")?;
            Ok(0)
        }
    }
}

/// `sun.nio.ch.Net.localPort(Ljava/io/FileDescriptor;)I`
pub(crate) fn local_port(fd_ref: i32) -> Result<i32> {
    port_of(fd_ref, Side::Local)
}

/// `sun.nio.ch.Net.localInetAddress(Ljava/io/FileDescriptor;)Ljava/net/InetAddress;`
pub(crate) fn local_inet_address(fd_ref: i32) -> Result<i32> {
    inet_address_of(fd_ref, Side::Local)
}

/// `sun.nio.ch.Net.remotePort(Ljava/io/FileDescriptor;)I`
pub(crate) fn remote_port(fd_ref: i32) -> Result<i32> {
    port_of(fd_ref, Side::Remote)
}

/// `sun.nio.ch.Net.remoteInetAddress(Ljava/io/FileDescriptor;)Ljava/net/InetAddress;`
pub(crate) fn remote_inet_address(fd_ref: i32) -> Result<i32> {
    inet_address_of(fd_ref, Side::Remote)
}

/// `sun.nio.ch.Net.getIntOption0(Ljava/io/FileDescriptor;ZII)I`
///
/// The value of the option `option` of the level `level`, which are numbers of the system. An
/// option is an `int`, but for the time that a close waits, which is -1 where it is off.
pub(crate) fn get_int_option0(
    fd_ref: i32,
    _may_need_conversion: bool,
    level: i32,
    option: i32,
) -> Result<i32> {
    let socket = socket_of(fd_ref)?;
    let got = match (level, option) {
        (SOL_SOCKET, SO_LINGER) => {
            get::<linger>(socket, level, option).map(|linger| match linger.l_onoff {
                0 => -1,
                _ => i32::from(linger.l_linger),
            })
        }
        (IPPROTO_IPV6, IPV6_TCLASS) => Ok(0),
        _ => get::<i32>(socket, level, option),
    };
    match got {
        Ok(value) => Ok(value),
        // newer systems do not tell the type of service
        Err(ws::WSAENOPROTOOPT) if (level, option) == (IPPROTO_IP, IP_TOS) => Ok(0),
        Err(error) => throw(error, "getsockopt"),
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
    let socket = socket_of(fd_ref)?;
    let error = match (level, option) {
        // the system does not have it
        (IPPROTO_IPV6, IPV6_TCLASS) => None,
        (SOL_SOCKET, SO_LINGER) => {
            let linger = linger {
                l_onoff: u16::from(value >= 0),
                l_linger: value.max(0) as u16,
            };
            set(socket, level, option, &linger)
        }
        _ if may_need_conversion => set_converted(socket, level, option, value),
        _ => set(socket, level, option, &value),
    };
    if let Some(error) = error {
        throw(error, "setsocketopt")?;
    }
    Ok(())
}

/// Sets an option as the JDK sets it for Windows (`NET_SetSockOpt`). Returns what went wrong.
fn set_converted(socket: SOCKET, level: i32, option: i32, value: i32) -> Option<i32> {
    let is_type_of_service = (level, option) == (IPPROTO_IP, IP_TOS);
    let value = match is_type_of_service {
        true => value & TYPE_OF_SERVICE_BITS,
        false => value,
    };
    // a socket that has its port for itself shares it with nobody
    if option == SO_REUSEADDR && get::<i32>(socket, SOL_SOCKET, SO_EXCLUSIVEADDRUSE) == Ok(1) {
        return None;
    }
    let error = set(socket, level, option, &value)?;
    let is_missing = error == ws::WSAENOPROTOOPT
        && (is_type_of_service || (level, option) == (IPPROTO_IP, IP_MULTICAST_LOOP));
    // the type of service of a socket of datagrams that is not bound cannot be set
    let is_too_early = error == ws::WSAEINVAL && is_type_of_service;
    (!is_missing && !is_too_early).then_some(error)
}

/// The option of the socket, which the system has as a `T`, or the number of the error.
fn get<T>(socket: SOCKET, level: i32, option: i32) -> std::result::Result<T, i32> {
    // SAFETY: `T` is a number or a struct of numbers, of which zero is a value, and the
    // system is told its size.
    unsafe {
        let mut value: T = zeroed();
        let mut len = size_of::<T>() as i32;
        match ws::getsockopt(socket, level, option, (&raw mut value).cast(), &mut len) {
            0 => Ok(value),
            _ => Err(last_error()),
        }
    }
}

/// Sets the option of the socket to `value`. Returns the number of the error, if there is one.
fn set<T>(socket: SOCKET, level: i32, option: i32, value: &T) -> Option<i32> {
    // SAFETY: the system reads as many bytes of the value as it is told the value has.
    let result = unsafe {
        let value = std::ptr::from_ref(value).cast();
        ws::setsockopt(socket, level, option, value, size_of::<T>() as i32)
    };
    (result == SOCKET_ERROR).then(last_error)
}

/// What [`wait_for`] found of a socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ready {
    to_read: bool,
    to_write: bool,
    failed: bool,
}

/// Waits until the socket is ready to be read or written, whichever is asked for, or has failed,
/// for `timeout` milliseconds at the most, or with no end if that is negative.
fn wait_for(
    socket: SOCKET,
    to_read: bool,
    to_write: bool,
    timeout: i64,
) -> std::result::Result<Ready, i32> {
    let of_one = |is_in: bool| {
        // SAFETY: a struct of numbers, of which zero is a value of each.
        let mut set: fd_set = unsafe { zeroed() };
        if is_in {
            set.fd_count = 1;
            set.fd_array[0] = socket;
        }
        set
    };
    let (mut reading, mut writing, mut failing) =
        (of_one(to_read), of_one(to_write), of_one(true));
    let time = timeval {
        tv_sec: (timeout / 1000).min(i32::MAX.into()) as i32,
        tv_usec: (timeout % 1000) as i32 * 1000,
    };
    let time = match timeout >= 0 {
        true => &raw const time,
        false => null(),
    };
    // the first number means nothing on Windows
    let error = safepoint::blocking(|| {
        // SAFETY: the sets and the time live until the call returns.
        let result = unsafe { ws::select(0, &mut reading, &mut writing, &mut failing, time) };
        (result == SOCKET_ERROR).then(last_error)
    });
    match error {
        Some(error) => Err(error),
        None => Ok(Ready {
            to_read: reading.fd_count > 0,
            to_write: writing.fd_count > 0,
            failed: failing.fd_count > 0,
        }),
    }
}

/// `sun.nio.ch.Net.poll(Ljava/io/FileDescriptor;IJ)I`
///
/// Waits until the socket is ready for one of `events`, for `timeout` milliseconds at the most, or
/// with no end if that is negative. Returns the events that it is ready for.
pub(crate) fn poll(fd_ref: i32, events: i32, timeout: i64) -> Result<i32> {
    let asked_for = |event: i16| events & i32::from(event) != 0;
    let socket = socket_of(fd_ref)?;
    match wait_for(socket, asked_for(POLLIN), asked_for(POLLOUT), timeout) {
        Ok(ready) => {
            let event = |is_it: bool, event: i16| if is_it { i32::from(event) } else { 0 };
            Ok(event(ready.to_read, POLLIN)
                | event(ready.to_write, POLLOUT)
                | event(ready.failed, POLLERR))
        }
        Err(error) => throw(error, "select"),
    }
}

/// `sun.nio.ch.Net.pollConnect(Ljava/io/FileDescriptor;J)Z`
///
/// Waits for a connect that is on its way, as [`poll`] waits. Returns whether the connection is
/// made, and throws if it failed.
pub(crate) fn poll_connect(fd_ref: i32, timeout: i64) -> Result<bool> {
    let socket = socket_of(fd_ref)?;
    let (error, what) = match wait_for(socket, false, true, timeout) {
        Ok(ready) if ready.to_write && !ready.failed => return Ok(true),
        Ok(ready) if !ready.to_write && !ready.failed => return Ok(false),
        // the socket tells how the connect ended
        Ok(_) => match get::<i32>(socket, SOL_SOCKET, SO_ERROR) {
            Ok(0) | Err(ws::WSAEINPROGRESS) => return Ok(false),
            Ok(error) | Err(error) => (error, "getsockopt"),
        },
        Err(error) => (error, "select"),
    };
    throw(error, what)?;
    Ok(false)
}

/// `sun.nio.ch.Net.available(Ljava/io/FileDescriptor;)I`: how many bytes can be read of the
/// socket with no wait.
pub(crate) fn available(fd_ref: i32) -> Result<i32> {
    let mut count = 0;
    let socket = socket_of(fd_ref)?;
    // SAFETY: `FIONREAD` writes one number.
    if unsafe { ws::ioctlsocket(socket, ws::FIONREAD as i32, &mut count) } == SOCKET_ERROR {
        return throw(last_error(), "ioctlsocket");
    }
    Ok(count as i32)
}

/// `sun.nio.ch.Net.sendOOB(Ljava/io/FileDescriptor;B)I`
pub(crate) fn send_oob(fd_ref: i32, byte: i8) -> Result<i32> {
    let socket = socket_of(fd_ref)?;
    // SAFETY: one byte is read.
    match unsafe { ws::send(socket, &byte, 1, MSG_OOB) } {
        SOCKET_ERROR => match last_error() {
            ws::WSAEWOULDBLOCK => Ok(ios::UNAVAILABLE),
            error => throw_io_exception(error, "send failed"),
        },
        count => Ok(count),
    }
}

/// `sun.nio.ch.Net.discardOOB(Ljava/io/FileDescriptor;)Z`
///
/// Takes the urgent data that a selector found, which nobody asked for. Returns whether there was
/// any.
pub(crate) fn discard_oob(fd_ref: i32) -> Result<bool> {
    take_all(socket_of(fd_ref)?, MSG_OOB)
}

/// Reads all that a socket that does not wait has, and tells whether there was anything.
fn take_all(socket: SOCKET, flags: i32) -> Result<bool> {
    let mut bytes = [0i8; 16];
    let mut any = false;
    loop {
        // SAFETY: the buffer is writable for the length that is given.
        let count = unsafe { ws::recv(socket, bytes.as_mut_ptr(), bytes.len() as i32, flags) };
        if count == SOCKET_ERROR {
            let error = last_error();
            if error != ws::WSAEWOULDBLOCK {
                throw_io_exception(error, "recv failed")?;
            }
            return Ok(any);
        }
        any |= count > 0;
        if count < bytes.len() as i32 {
            return Ok(any);
        }
    }
}

/// `sun.nio.ch.SocketDispatcher.read0(Ljava/io/FileDescriptor;JI)I`
///
/// Reads up to `len` bytes of the socket into the memory at `address`. A connection that its
/// peer reset is a `ConnectionResetException`, which the JDK tells from any other error.
pub(crate) fn read0(fd_ref: i32, address: i64, len: i32) -> Result<i32> {
    let mut pieces = [piece(address as usize, (len as usize).min(MOST_AT_ONCE))];
    Ok(read(socket_of(fd_ref)?, &mut pieces, "Read failed")? as i32)
}

/// `sun.nio.ch.SocketDispatcher.readv0(Ljava/io/FileDescriptor;JI)J`
///
/// [`read0`] into the `len` pieces of memory that the structures at `address` name.
pub(crate) fn readv0(fd_ref: i32, address: i64, len: i32) -> Result<i64> {
    let mut left = MOST_AT_ONCE;
    let mut pieces = Vec::new();
    for (at, bytes) in named_at(address, len) {
        let bytes = bytes.min(left);
        pieces.push(piece(at, bytes));
        left -= bytes;
        if left == 0 {
            break;
        }
    }
    read(socket_of(fd_ref)?, &mut pieces, "Vector read failed")
}

/// The pieces of memory that the `count` structures `iovec` of the JDK at `address` name: where
/// each is, and how many bytes it has. They are two words each.
fn named_at(address: i64, count: i32) -> impl Iterator<Item = (usize, usize)> {
    let words = address as usize as *const usize;
    (0..count as usize).map(move |index| {
        // SAFETY: the JDK gives `count` structures of its own.
        unsafe {
            let of_it = words.add(2 * index);
            (of_it.read(), of_it.add(1).read())
        }
    })
}

fn piece(at: usize, bytes: usize) -> WSABUF {
    WSABUF {
        len: bytes as u32,
        buf: at as *mut i8,
    }
}

fn read(socket: SOCKET, pieces: &mut [WSABUF], what: &str) -> Result<i64> {
    let received = safepoint::blocking(|| {
        let (mut count, mut flags): (DWORD, DWORD) = (0, 0);
        // SAFETY: the pieces are memory of the JDK, each of the length it says.
        let result = unsafe {
            ws::WSARecv(
                socket,
                pieces.as_mut_ptr(),
                pieces.len() as DWORD,
                &mut count,
                &mut flags,
                null_mut(),
                None,
            )
        };
        match result {
            0 => Ok(count),
            _ => Err(last_error()),
        }
    });
    match received {
        Ok(0) => Ok(ios::EOF.into()),
        Ok(count) => Ok(count.into()),
        Err(ws::WSAEWOULDBLOCK) => Ok(ios::UNAVAILABLE.into()),
        Err(ws::WSAECONNRESET) => {
            set_pending_exception_with_message(
                "sun/net/ConnectionResetException",
                "Connection reset",
            )?;
            Ok(ios::THROWN.into())
        }
        Err(error) => Ok(throw_io_exception(error, what)?.into()),
    }
}

/// `sun.nio.ch.SocketDispatcher.write0(Ljava/io/FileDescriptor;JI)I`
pub(crate) fn write0(fd_ref: i32, address: i64, len: i32) -> Result<i32> {
    let all = [(address as usize, len as usize)];
    Ok(write(socket_of(fd_ref)?, &all, "Write failed")? as i32)
}

/// `sun.nio.ch.SocketDispatcher.writev0(Ljava/io/FileDescriptor;JI)J`
pub(crate) fn writev0(fd_ref: i32, address: i64, len: i32) -> Result<i64> {
    let all: Vec<_> = named_at(address, len).collect();
    write(socket_of(fd_ref)?, &all, "Vector write failed")
}

/// Writes the pieces of memory `all`, a part of them at a time, until the socket takes no more.
fn write(socket: SOCKET, all: &[(usize, usize)], what: &str) -> Result<i64> {
    let (written, error) = safepoint::blocking(|| {
        let mut written = 0i64;
        for part in &mut parts_of(all) {
            let mut count: DWORD = 0;
            // SAFETY: the pieces are memory of the JDK, each of the length it says.
            let result = unsafe {
                ws::WSASend(
                    socket,
                    part.as_mut_ptr(),
                    part.len() as DWORD,
                    &mut count,
                    0,
                    null_mut(),
                    None,
                )
            };
            if result == SOCKET_ERROR {
                return (written, Some(last_error()));
            }
            written += i64::from(count);
            let asked_for: i64 = part.iter().map(|piece| i64::from(piece.len)).sum();
            if i64::from(count) < asked_for {
                break;
            }
        }
        (written, None)
    });
    match error {
        // what was written counts, and the next write tells of the error
        Some(error) if written == 0 => match error {
            ws::WSAEWOULDBLOCK => Ok(ios::UNAVAILABLE.into()),
            ws::WSAECONNRESET => {
                set_pending_io_exception("Connection reset by peer")?;
                Ok(ios::THROWN.into())
            }
            error => Ok(throw_io_exception(error, what)?.into()),
        },
        _ => Ok(written),
    }
}

/// The pieces of memory `all` in parts of [`MOST_AT_ONCE`] bytes at the most, one for each write.
fn parts_of(all: &[(usize, usize)]) -> Vec<Vec<WSABUF>> {
    let mut parts = vec![Vec::new()];
    let mut left = MOST_AT_ONCE;
    for &(mut at, mut bytes) in all {
        while bytes > 0 {
            if left == 0 {
                parts.push(Vec::new());
                left = MOST_AT_ONCE;
            }
            let of_it = bytes.min(left);
            if let Some(part) = parts.last_mut() {
                part.push(piece(at, of_it));
            }
            (at, bytes, left) = (at + of_it, bytes - of_it, left - of_it);
        }
    }
    parts
}

/// `sun.nio.ch.SocketDispatcher.close0(I)V`
pub(crate) fn close0(socket: i32) -> Result<()> {
    // SAFETY: the call takes a number. The JDK closes a socket once.
    if unsafe { ws::closesocket(socket as SOCKET) } == SOCKET_ERROR {
        throw_io_exception(last_error(), "Socket close failed")?;
    }
    Ok(())
}

/// `sun.nio.ch.IOUtil.fdVal(Ljava/io/FileDescriptor;)I`
pub(crate) fn fd_val(fd_ref: i32) -> Result<i32> {
    number_of(fd_ref)
}

/// `sun.nio.ch.IOUtil.setfdVal(Ljava/io/FileDescriptor;I)V`
pub(crate) fn setfd_val(fd_ref: i32, value: i32) -> Result<()> {
    HEAP.set_object_field_value(fd_ref, "java/io/FileDescriptor", "fd", vec![value])
}

/// `sun.nio.ch.IOUtil.configureBlocking(Ljava/io/FileDescriptor;Z)V`
///
/// Has a read or a write of the socket wait for what it needs, or return at once with nothing
/// done.
pub(crate) fn configure_blocking(fd_ref: i32, blocking: bool) -> Result<()> {
    configure_blocking_by_number(number_of(fd_ref)?, blocking)
}

/// `sun.nio.ch.IOUtil.configureBlocking(IZ)V`: [`configure_blocking`] as JDK 27 has it.
pub(crate) fn configure_blocking_by_number(socket: i32, blocking: bool) -> Result<()> {
    let socket = socket as SOCKET;
    let mut does_not_wait = u32::from(!blocking);
    // SAFETY: the calls take numbers, and read one.
    let result = unsafe {
        if blocking {
            // a socket that tells of events by an event cannot wait
            ws::WSAEventSelect(socket, null_mut(), 0);
        }
        ws::ioctlsocket(socket, ws::FIONBIO, &mut does_not_wait)
    };
    if result == SOCKET_ERROR {
        throw(last_error(), "ioctlsocket")?;
    }
    Ok(())
}

/// `sun.nio.ch.IOUtil.write1(IB)I`: writes one byte.
pub(crate) fn write1(socket: i32, byte: i8) -> Result<i32> {
    // SAFETY: one byte is read.
    match unsafe { ws::send(socket as SOCKET, &byte, 1, 0) } {
        SOCKET_ERROR => match last_error() {
            ws::WSAEWOULDBLOCK => Ok(0),
            error => throw_io_exception(error, "send failed"),
        },
        count => Ok(count),
    }
}

/// `sun.nio.ch.IOUtil.drain(I)Z`
pub(crate) fn drain(socket: i32) -> Result<bool> {
    take_all(socket as SOCKET, 0)
}

/// Throws an `IOException` with the message of the system for `error`, or with `what` where the
/// system has none, and returns [`ios::THROWN`].
fn throw_io_exception(error: i32, what: &str) -> Result<i32> {
    let message = message_of_the_system(error as DWORD);
    set_pending_io_exception(&message.unwrap_or_else(|| what.to_string()))?;
    Ok(ios::THROWN)
}

/// Throws what the JDK throws for the error `error` of Winsock in the call `what` (`NET_ThrowNew`),
/// and returns [`ios::THROWN`].
fn throw(error: i32, what: &str) -> Result<i32> {
    let (class_name, message) = exception_of(error, what);
    set_pending_exception_with_message(class_name, &message)?;
    Ok(ios::THROWN)
}

/// The class and the message of the exception for an error of Winsock. The system has no texts like
/// those of a Unix, so the JDK has them.
fn exception_of(error: i32, what: &str) -> (&'static str, String) {
    let class_name = match error {
        ws::WSAEADDRINUSE | ws::WSAEADDRNOTAVAIL => "java/net/BindException",
        ws::WSAECONNREFUSED | ws::WSAETIMEDOUT => "java/net/ConnectException",
        ws::WSAEHOSTUNREACH => "java/net/NoRouteToHostException",
        _ => "java/net/SocketException",
    };
    let text = match error {
        ws::WSAEACCES => "Permission denied",
        ws::WSAEADDRINUSE => "Address already in use",
        ws::WSAEADDRNOTAVAIL => "Cannot assign requested address",
        ws::WSAEAFNOSUPPORT => "Address family not supported by protocol family",
        ws::WSAEALREADY => "Operation already in progress",
        ws::WSAECONNABORTED => "Software caused connection abort",
        ws::WSAECONNREFUSED => "Connection refused",
        ws::WSAECONNRESET => "Connection reset by peer",
        ws::WSAEDESTADDRREQ => "Destination address required",
        ws::WSAEFAULT => "Bad address",
        ws::WSAEHOSTDOWN => "Host is down",
        ws::WSAEHOSTUNREACH => "No route to host",
        ws::WSAEINPROGRESS => "Operation now in progress",
        ws::WSAEINTR => "Interrupted function call",
        ws::WSAEINVAL => "Invalid argument",
        ws::WSAEISCONN => "Socket is already connected",
        ws::WSAEMFILE => "Too many open files",
        ws::WSAEMSGSIZE => {
            "The message is larger than the maximum supported by the underlying transport"
        }
        ws::WSAENETDOWN => "Network is down",
        ws::WSAENETRESET => "Network dropped connection on reset",
        ws::WSAENETUNREACH => "Network is unreachable",
        ws::WSAENOBUFS => "No buffer space available (maximum connections reached?)",
        ws::WSAENOPROTOOPT => "Bad protocol option",
        ws::WSAENOTCONN => "Socket is not connected",
        ws::WSAENOTSOCK => "Socket operation on nonsocket",
        ws::WSAEOPNOTSUPP => "Operation not supported",
        ws::WSAEPFNOSUPPORT => "Protocol family not supported",
        ws::WSAEPROCLIM => "Too many processes",
        ws::WSAEPROTONOSUPPORT => "Protocol not supported",
        ws::WSAEPROTOTYPE => "Protocol wrong type for socket",
        ws::WSAESHUTDOWN => "Cannot send after socket shutdown",
        ws::WSAESOCKTNOSUPPORT => "Socket type not supported",
        ws::WSAETIMEDOUT => "Connection timed out",
        ws::WSAEWOULDBLOCK => "Resource temporarily unavailable",
        ws::WSANOTINITIALISED => "Successful WSAStartup not yet performed",
        _ => {
            let message = format!("Unrecognized Windows Sockets error: {error}: {what}");
            return (class_name, message);
        }
    };
    (class_name, format!("{text}: {what}"))
}

/// An address of a socket as the system has it, of IPv4 or of IPv6, with its length.
struct SocketAddress {
    storage: SOCKADDR_STORAGE,
    len: i32,
}

impl SocketAddress {
    /// Room for an address that the system writes.
    fn empty() -> Self {
        Self {
            // SAFETY: a struct of numbers, of which zero is a value of each.
            storage: unsafe { zeroed() },
            len: size_of::<SOCKADDR_STORAGE>() as i32,
        }
    }

    fn of(ip: IpAddr, scope_id: u32, port: u16) -> Self {
        let mut address = Self::empty();
        // SAFETY: the storage has room for, and the alignment of, any address. Each of the unions
        // has the one number that is written in all of its bytes.
        unsafe {
            match ip {
                IpAddr::V4(ip) => {
                    let v4 = &mut *(&raw mut address.storage).cast::<SOCKADDR_IN>();
                    v4.sin_family = AF_INET as u16;
                    v4.sin_port = port.to_be();
                    *v4.sin_addr.S_un.S_addr_mut() = u32::from_ne_bytes(ip.octets());
                    address.len = size_of::<SOCKADDR_IN>() as i32;
                }
                IpAddr::V6(ip) => {
                    let v6 = &mut *(&raw mut address.storage).cast::<SOCKADDR_IN6_LH>();
                    v6.sin6_family = AF_INET6 as u16;
                    v6.sin6_port = port.to_be();
                    *v6.sin6_addr.u.Byte_mut() = ip.octets();
                    *v6.u.sin6_scope_id_mut() = scope_id;
                    address.len = size_of::<SOCKADDR_IN6_LH>() as i32;
                }
            }
        }
        address
    }

    fn as_ptr(&self) -> *const SOCKADDR {
        (&raw const self.storage).cast()
    }

    fn as_mut_ptr(&mut self) -> *mut SOCKADDR {
        (&raw mut self.storage).cast()
    }

    /// The address, its scope and its port (`NET_SockaddrToInetAddress`), or none for an
    /// address that is neither of IPv4 nor of IPv6. An address of IPv6 that maps one of IPv4
    /// is given as that one: a socket of IPv6 has such a peer for a connection of IPv4.
    fn ip_scope_port(&self) -> Option<(IpAddr, u32, u16)> {
        // SAFETY: the family says which address the storage holds.
        unsafe {
            match i32::from(self.storage.ss_family) {
                AF_INET => {
                    let v4 = &*(&raw const self.storage).cast::<SOCKADDR_IN>();
                    let ip = Ipv4Addr::from(v4.sin_addr.S_un.S_addr().to_ne_bytes());
                    Some((IpAddr::V4(ip), 0, u16::from_be(v4.sin_port)))
                }
                AF_INET6 => {
                    let v6 = &*(&raw const self.storage).cast::<SOCKADDR_IN6_LH>();
                    let ip = Ipv6Addr::from(*v6.sin6_addr.u.Byte());
                    let port = u16::from_be(v6.sin6_port);
                    match ip.to_ipv4_mapped() {
                        Some(mapped) => Some((IpAddr::V4(mapped), 0, port)),
                        None => Some((IpAddr::V6(ip), *v6.u.sin6_scope_id(), port)),
                    }
                }
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    #[test]
    fn should_keep_an_address_through_the_form_of_the_system() {
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
        let v4 = SocketAddress::of(ip, 0, 25565);
        assert_eq!(v4.ip_scope_port(), Some((ip, 0, 25565)));
        let ip: IpAddr = "fe80::1".parse().unwrap();
        let v6 = SocketAddress::of(ip, 7, 443);
        assert_eq!(v6.ip_scope_port(), Some((ip, 7, 443)));
        let mapped: IpAddr = "::ffff:10.1.2.3".parse().unwrap();
        let ip = IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3));
        let address = SocketAddress::of(mapped, 0, 80);
        assert_eq!(address.ip_scope_port(), Some((ip, 0, 80)));
        assert_eq!(SocketAddress::empty().ip_scope_port(), None);
        assert!(is_loopback("::ffff:127.0.0.1".parse().unwrap()));
    }

    #[test]
    fn should_name_the_exception_of_an_error_of_winsock() {
        let refused = ("java/net/ConnectException", "Connection refused: connect");
        let (class_name, message) = exception_of(ws::WSAECONNREFUSED, "connect");
        assert_eq!((class_name, message.as_str()), refused);
        let (class_name, message) = exception_of(12345, "bind");
        assert_eq!(class_name, "java/net/SocketException");
        assert_eq!(message, "Unrecognized Windows Sockets error: 12345: bind");
    }

    #[test]
    fn should_cut_what_is_written_into_parts() {
        let sizes = |all: &[(usize, usize)]| {
            let parts = parts_of(all).into_iter();
            let parts = parts.map(|part| part.iter().map(|p| p.len as usize).collect());
            parts.collect::<Vec<Vec<usize>>>()
        };
        assert_eq!(sizes(&[(0, 5), (100, 0), (200, 7)]), [vec![5, 7]]);
        assert_eq!(
            sizes(&[(0, 10), (100, 2 * MOST_AT_ONCE)]),
            [vec![10, MOST_AT_ONCE - 10], vec![MOST_AT_ONCE], vec![10]]
        );
        // a write of nothing is one of no bytes
        assert_eq!(sizes(&[(0, 0)]), [Vec::<usize>::new()]);
    }

    #[test]
    fn should_make_a_connection_on_this_machine_and_tell_its_ends() {
        start_winsock();
        // SAFETY: sockets that this test makes and closes, with addresses of `SocketAddress`.
        unsafe {
            let listener = ws::socket(AF_INET, SOCK_STREAM, 0);
            assert_ne!(listener, ws::INVALID_SOCKET);
            let any_port = SocketAddress::of(LOOPBACK, 0, 0);
            assert_eq!(ws::bind(listener, any_port.as_ptr(), any_port.len), 0);
            assert_eq!(ws::listen(listener, 1), 0);
            let bound = name_of(listener, Side::Local).ok().unwrap();
            let nothing = wait_for(listener, true, false, 0).unwrap();
            assert!(!nothing.to_read && !nothing.failed);

            let client = ws::socket(AF_INET, SOCK_STREAM, 0);
            assert_eq!(ws::connect(client, bound.as_ptr(), bound.len), 0);
            assert!(wait_for(listener, true, false, 5_000).unwrap().to_read);
            assert!(wait_for(client, false, true, 5_000).unwrap().to_write);
            assert_eq!(
                set(
                    client,
                    SOL_SOCKET,
                    SO_LINGER,
                    &linger {
                        l_onoff: 1,
                        l_linger: 5
                    }
                ),
                None
            );
            assert_eq!(
                get::<linger>(client, SOL_SOCKET, SO_LINGER)
                    .unwrap()
                    .l_linger,
                5
            );
            let no_peer = name_of(listener, Side::Remote).err();
            assert_eq!(no_peer, Some(ws::WSAENOTCONN));
            ws::closesocket(client);
            ws::closesocket(listener);
        }
    }
}
