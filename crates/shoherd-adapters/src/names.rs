//! IP アドレスと名前の対応。DNS に聞く。

use std::net::{IpAddr, ToSocketAddrs};

/// 名前の調べ方。テストでは固定の答えに差し替える。
pub trait Resolver: Send + Sync {
    fn addresses(&self, host: &str) -> Vec<IpAddr>;
    /// IP アドレスの持ち主が付けた名前。なければ `None`
    fn name(&self, address: IpAddr) -> Option<String>;
}

pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn addresses(&self, host: &str) -> Vec<IpAddr> {
        let found = (host, 443).to_socket_addrs();
        found.into_iter().flatten().map(|one| one.ip()).collect()
    }

    #[cfg(unix)]
    fn name(&self, address: IpAddr) -> Option<String> {
        use std::ffi::CStr;
        use std::mem::{size_of, zeroed};
        use std::ptr::{from_ref, null_mut};

        // SAFETY: 整数だけの構造体なので、0 で埋めた値も正しい。
        let (mut v4, mut v6): (libc::sockaddr_in, libc::sockaddr_in6) =
            unsafe { (zeroed(), zeroed()) };
        let (pointer, size) = match address {
            IpAddr::V4(address) => {
                v4.sin_family = libc::AF_INET as libc::sa_family_t;
                v4.sin_addr.s_addr = u32::from_ne_bytes(address.octets());
                (from_ref(&v4).cast(), size_of::<libc::sockaddr_in>())
            }
            IpAddr::V6(address) => {
                v6.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                v6.sin6_addr.s6_addr = address.octets();
                (from_ref(&v6).cast(), size_of::<libc::sockaddr_in6>())
            }
        };
        let mut name = [0_u8; 1025];
        // SAFETY: `pointer` は `size` の大きさの構造体を指し、`name` には渡した長さまでしか書かれない。
        let result = unsafe {
            libc::getnameinfo(
                pointer,
                libc::socklen_t::try_from(size).ok()?,
                name.as_mut_ptr().cast(),
                libc::socklen_t::try_from(name.len()).ok()?,
                null_mut(),
                0,
                libc::NI_NAMEREQD,
            )
        };
        let name = CStr::from_bytes_until_nul(&name).ok()?;
        (result == 0).then(|| name.to_string_lossy().into_owned())
    }

    #[cfg(not(unix))]
    fn name(&self, _: IpAddr) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_has_a_name_and_an_address() {
        let address = IpAddr::from([127, 0, 0, 1]);
        assert!(SystemResolver.addresses("localhost").contains(&address));
        assert_eq!(SystemResolver.name(address).as_deref(), Some("localhost"));
        // 説明のための IP アドレスには、名前がない。
        assert_eq!(SystemResolver.name(IpAddr::from([192, 0, 2, 1])), None);
    }
}
