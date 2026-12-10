//! Which addresses and headers the phone remote accepts. Pure functions, so they can be tested without a network.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

/// An address on the user's own network (or this computer): the only ones the remote answers.
pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_private(IpAddr::V4(v4)),
            None => v6.is_loopback(),
        },
    }
}

/// The `Host` header is this computer by a private address or `localhost`, on our port. A page on the internet that
/// points its own name at this computer (DNS rebinding) has the wrong `Host`, so it is refused.
pub fn host_ok(host: &str, port: u16) -> bool {
    let Some((name, p)) = host.rsplit_once(':') else {
        return false;
    };
    if p.parse::<u16>().ok() != Some(port) {
        return false;
    }
    if name.eq_ignore_ascii_case("localhost") {
        return true;
    }
    name.parse::<Ipv4Addr>()
        .is_ok_and(|ip| is_private(IpAddr::V4(ip)))
}

/// A page posting from another site sends an `Origin` that isn't this page's own address.
pub fn origin_ok(origin: Option<&str>, host: &str) -> bool {
    match origin {
        None => true,
        Some(o) => o.strip_prefix("http://") == Some(host),
    }
}

/// The value of cookie `name` in a `Cookie` header.
pub fn cookie<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        (k == name).then_some(v)
    })
}

/// The decoded value of `key` in a URL's query string.
pub fn query_value(url: &str, key: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (k == key).then(|| percent_decode(v))
    })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let digit = |c: u8| (c as char).to_digit(16);
                match (digit(b[i + 1]), digit(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// This computer's address on the network it reaches the world by, if it is a private one. A UDP socket "connected"
/// to an outside address sends nothing; it only makes the system pick the route, and so the address, to use. (This
/// skips the virtual adapters of WSL and Hyper-V, which would give the wrong address to type into a phone.)
pub fn own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(a) if is_private(IpAddr::V4(*a.ip())) && !a.ip().is_loopback() => {
            Some(*a.ip())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_home_network_addresses_are_private() {
        for ok in [
            "192.168.1.5",
            "10.0.0.2",
            "172.16.4.4",
            "169.254.1.1",
            "127.0.0.1",
            "::1",
        ] {
            assert!(is_private(ok.parse().unwrap()), "{ok}");
        }
        for bad in [
            "8.8.8.8",
            "172.32.0.1",
            "1.1.1.1",
            "2001:db8::1",
            "100.64.0.1",
        ] {
            assert!(!is_private(bad.parse().unwrap()), "{bad}");
        }
        assert!(is_private("::ffff:192.168.1.5".parse().unwrap()));
        assert!(!is_private("::ffff:8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn host_must_be_us_by_a_private_address_on_our_port() {
        assert!(host_ok("192.168.1.5:47320", 47320));
        assert!(host_ok("localhost:47320", 47320));
        assert!(!host_ok("192.168.1.5:80", 47320));
        assert!(!host_ok("192.168.1.5", 47320));
        assert!(!host_ok("evil.example.com:47320", 47320));
        assert!(!host_ok("8.8.8.8:47320", 47320));
    }

    #[test]
    fn a_post_from_another_site_is_refused() {
        assert!(origin_ok(None, "192.168.1.5:47320"));
        assert!(origin_ok(
            Some("http://192.168.1.5:47320"),
            "192.168.1.5:47320"
        ));
        assert!(!origin_ok(
            Some("https://evil.example.com"),
            "192.168.1.5:47320"
        ));
        assert!(!origin_ok(
            Some("http://192.168.1.6:47320"),
            "192.168.1.5:47320"
        ));
    }

    #[test]
    fn cookies_and_queries() {
        assert_eq!(
            cookie("a=1; mote_remote=abc; b=2", "mote_remote"),
            Some("abc")
        );
        assert_eq!(cookie("a=1", "mote_remote"), None);
        assert_eq!(
            query_value("/api/search?q=cold%20play+live&x=1", "q").as_deref(),
            Some("cold play live")
        );
        assert_eq!(query_value("/api/state", "q"), None);
        assert_eq!(query_value("/a?q=%E2%9C%93", "q").as_deref(), Some("✓"));
        assert_eq!(query_value("/a?q=100%", "q").as_deref(), Some("100%"));
        assert_eq!(query_value("/a?q=%4", "q").as_deref(), Some("%4"));
        assert_eq!(query_value("/a?q=%aé", "q").as_deref(), Some("%aé"));
    }
}
