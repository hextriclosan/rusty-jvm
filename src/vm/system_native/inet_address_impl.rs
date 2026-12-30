//! The natives of `java.net.Inet4AddressImpl` and `java.net.Inet6AddressImpl`: the name of
//! this host, and the addresses of a host by its name.

use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_null_pointer_exception_with_message, set_pending_unknown_host_exception,
};
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::system_native::network_interface::create_inet_address_of_a_host;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

/// What a lookup is to give, as `InetAddressResolver.LookupPolicy` has it: addresses of
/// IPv4, of IPv6, and which of the two come first. With neither of the last two, they come
/// in the order of the system.
const IPV4: i32 = 1 << 0;
const IPV6: i32 = 1 << 1;
const IPV4_FIRST: i32 = 1 << 2;
const IPV6_FIRST: i32 = 1 << 3;

/// `java/net/Inet4AddressImpl:getLocalHostName:()Ljava/lang/String;` and the same of
/// `java/net/Inet6AddressImpl`
///
/// The name of this host as the system has it, and `localhost` if the system gives none, as
/// the reference JVM does.
pub(crate) fn get_local_host_name(_this: i32) -> Result<i32> {
    let name = local_host_name().unwrap_or_else(|| "localhost".to_string());
    StringPoolHelper::create_string(&name)
}

#[cfg(unix)]
fn local_host_name() -> Option<String> {
    nix::unistd::gethostname().ok()?.into_string().ok()
}

#[cfg(windows)]
fn local_host_name() -> Option<String> {
    use winapi::um::sysinfoapi::{ComputerNameDnsHostname, GetComputerNameExW};

    let mut length = 0;
    // SAFETY: with no buffer the function only tells how long the name is.
    unsafe { GetComputerNameExW(ComputerNameDnsHostname, std::ptr::null_mut(), &mut length) };
    let mut name = vec![0u16; length as usize];
    // SAFETY: the buffer has the length that is handed with it.
    let done =
        unsafe { GetComputerNameExW(ComputerNameDnsHostname, name.as_mut_ptr(), &mut length) };
    (done != 0).then(|| String::from_utf16_lossy(&name[..length as usize]))
}

/// `java/net/Inet4AddressImpl:lookupAllHostAddr:(Ljava/lang/String;)[Ljava/net/InetAddress;`
pub(crate) fn lookup_all_host_addr_of_ipv4(this: i32, host_ref: i32) -> Result<i32> {
    lookup_all_host_addr(this, host_ref, IPV4)
}

/// `java/net/Inet6AddressImpl:lookupAllHostAddr:(Ljava/lang/String;I)[Ljava/net/InetAddress;`
///
/// The addresses that the system has for the host `host_ref`, those that `characteristics`
/// asks for, in the order it asks for. Throws `UnknownHostException` if the system has
/// none.
pub(crate) fn lookup_all_host_addr(
    _this: i32,
    host_ref: i32,
    characteristics: i32,
) -> Result<i32> {
    if host_ref == 0 {
        set_pending_null_pointer_exception_with_message("host argument is null")?;
        return Ok(0);
    }
    let host = get_utf8_string_by_ref(host_ref)?;
    let found = match (host.as_str(), 0).to_socket_addrs() {
        Ok(found) => Ok(in_order(found.map(with_its_scope), characteristics)),
        Err(error) => Err(error.to_string()),
    };
    let addresses = match found {
        Ok(addresses) if !addresses.is_empty() => addresses,
        // the host, and what the system says of it
        Ok(_) => {
            set_pending_unknown_host_exception(&host)?;
            return Ok(0);
        }
        Err(error) => {
            let said = error
                .strip_prefix("failed to lookup address information: ")
                .unwrap_or(&error);
            set_pending_unknown_host_exception(&format!("{host}: {said}"))?;
            return Ok(0);
        }
    };

    let mut address_refs = Vec::with_capacity(addresses.len());
    for (address, scope_id) in addresses {
        address_refs.push(create_inet_address_of_a_host(address, scope_id, host_ref)?);
    }
    Ok(HEAP.create_array_with_values("[Ljava/net/InetAddress;", &address_refs))
}

/// An address that the system gave, with its scope: that of an address of IPv6, and zero
/// for one that has none.
fn with_its_scope(address: SocketAddr) -> (IpAddr, u32) {
    let scope_id = match address {
        SocketAddr::V4(_) => 0,
        SocketAddr::V6(address) => address.scope_id(),
    };
    (address.ip(), scope_id)
}

/// The addresses of `found`, each with its scope, that `characteristics` asks for, each
/// once, in the order it asks for: those of IPv4 first, those of IPv6 first, or as the
/// system gave them.
fn in_order(
    found: impl Iterator<Item = (IpAddr, u32)>,
    characteristics: i32,
) -> Vec<(IpAddr, u32)> {
    let mut addresses: Vec<(IpAddr, u32)> = Vec::new();
    for address in found {
        let asked_for = match address.0 {
            IpAddr::V4(_) => characteristics & IPV4 != 0,
            IpAddr::V6(_) => characteristics & IPV6 != 0,
        };
        if asked_for && !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    // a sort that keeps the order of the system among the addresses of one kind
    if characteristics & IPV4_FIRST != 0 {
        addresses.sort_by_key(|(address, _)| address.is_ipv6());
    } else if characteristics & IPV6_FIRST != 0 {
        addresses.sort_by_key(|(address, _)| address.is_ipv4());
    }
    addresses
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As a system gives them: one of them twice, and one with a scope.
    fn addresses() -> impl Iterator<Item = (IpAddr, u32)> {
        [
            ("::1", 0),
            ("10.0.0.7", 0),
            ("fe80::2", 4),
            ("10.0.0.7", 0),
            ("127.0.0.1", 0),
        ]
        .into_iter()
        .map(|(address, scope_id)| (address.parse().unwrap(), scope_id))
    }

    fn in_words(addresses: Vec<(IpAddr, u32)>) -> Vec<String> {
        addresses
            .iter()
            .map(|(address, scope_id)| match scope_id {
                0 => address.to_string(),
                _ => format!("{address}%{scope_id}"),
            })
            .collect()
    }

    #[test]
    fn should_give_the_addresses_that_are_asked_for_in_the_order_asked_for() {
        // as the system gave them, each once
        let both = in_words(in_order(addresses(), IPV4 | IPV6));
        assert_eq!(both, ["::1", "10.0.0.7", "fe80::2%4", "127.0.0.1"]);
        let ipv4_first = in_words(in_order(addresses(), IPV4 | IPV6 | IPV4_FIRST));
        assert_eq!(ipv4_first, ["10.0.0.7", "127.0.0.1", "::1", "fe80::2%4"]);
        let ipv6_first = in_words(in_order(addresses(), IPV4 | IPV6 | IPV6_FIRST));
        assert_eq!(ipv6_first, ["::1", "fe80::2%4", "10.0.0.7", "127.0.0.1"]);
        // of one kind alone
        let ipv4_alone = in_words(in_order(addresses(), IPV4));
        assert_eq!(ipv4_alone, ["10.0.0.7", "127.0.0.1"]);
        let ipv6_alone = in_words(in_order(addresses(), IPV6 | IPV6_FIRST));
        assert_eq!(ipv6_alone, ["::1", "fe80::2%4"]);
        assert!(in_order(addresses(), 0).is_empty());
    }

    #[test]
    fn should_keep_the_scope_of_an_address_of_ipv6() {
        let with_a_scope: SocketAddr = "[fe80::1%7]:0".parse().unwrap();
        assert_eq!(
            with_its_scope(with_a_scope),
            ("fe80::1".parse().unwrap(), 7)
        );
        let of_ipv4: SocketAddr = "10.0.0.7:0".parse().unwrap();
        assert_eq!(with_its_scope(of_ipv4), ("10.0.0.7".parse().unwrap(), 0));
    }

    #[test]
    fn should_have_a_name_for_this_host() {
        let name = local_host_name().expect("the system has a name for this host");
        assert!(!name.is_empty());
    }
}
