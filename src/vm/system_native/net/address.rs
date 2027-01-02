//! The addresses of sockets between Java and the system, by the rules that are the same on every
//! system.

use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::set_pending_socket_exception;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::heap::heap::HEAP;
use crate::vm::system_native::inet_address::ipv6_available;
use crate::vm::system_native::network_interface::{
    create_inet_address_of_a_host, java_inet_address, JavaInetAddress,
};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The address and the scope that the system gets for the `InetAddress` `address_ref`, or none with
/// a `SocketException` where the system has no IPv6 for an address of IPv6.
pub(super) fn address_for_the_system(
    address_ref: i32,
    prefer_ipv6: bool,
) -> Result<Option<(IpAddr, u32)>> {
    let address = match java_inet_address(address_ref)? {
        Some(address) => for_the_system(address, ipv6_available()?, prefer_ipv6),
        None => None,
    };
    if address.is_none() {
        set_pending_socket_exception("Protocol family unavailable")?;
    }
    Ok(address)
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

/// Gives Java the connection `socket` that was accepted: its number goes into the `FileDescriptor`
/// `fd_ref`, and the address `peer` of its other end, with the scope and the port, into the first
/// element of the `InetSocketAddress[]` `addresses_ref`.
pub(super) fn give_the_connection(
    fd_ref: i32,
    socket: i32,
    peer: Option<(IpAddr, u32, u16)>,
    addresses_ref: i32,
) -> Result<()> {
    HEAP.set_object_field_value(fd_ref, "java/io/FileDescriptor", "fd", vec![socket])?;
    let (ip, scope_id, port) = peer.unwrap_or((IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0, 0));
    let address_ref = create_inet_address_of_a_host(ip, scope_id, 0)?;
    let socket_address_ref = Executor::invoke_args_constructor(
        "java/net/InetSocketAddress",
        "<init>:(Ljava/net/InetAddress;I)V",
        &[address_ref.into(), i32::from(port).into()],
        None,
    )?;
    HEAP.set_array_value(addresses_ref, 0, vec![socket_address_ref])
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
}
