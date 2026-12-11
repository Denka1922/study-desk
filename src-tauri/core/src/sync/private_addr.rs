//! Which network addresses count as "this home or school network". Port of isPrivateAddress in desktop/sync/lan-server.js.
//! The Wi-Fi door answers only these; a request from the open internet gets nothing.

use std::net::{IpAddr, Ipv4Addr};

fn v4_private(a: Ipv4Addr) -> bool {
    let [p, q, ..] = a.octets();
    p == 10 || p == 127 || (p == 172 && (16..=31).contains(&q)) || (p == 192 && q == 168) || (p == 169 && q == 254)
}

pub fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4_private(v4),
        IpAddr::V6(v6) => {
            if let Some(m) = v6.to_ipv4_mapped() {
                return v4_private(m);
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 // fc00::/7 and fe80::/10
        }
    }
}

pub fn is_private_address(s: &str) -> bool {
    s.parse::<IpAddr>().is_ok_and(is_private_ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_ranges() {
        for ok in ["10.0.0.1", "10.255.255.255", "127.0.0.1", "172.16.0.1", "172.31.255.255", "192.168.1.20", "169.254.3.4", "::1", "fc00::1", "fdff::1", "fe80::1", "febf::1", "::ffff:192.168.1.5", "::FFFF:10.1.2.3"] {
            assert!(is_private_address(ok), "{ok}");
        }
    }

    #[test]
    fn public_and_malformed_are_refused() {
        for bad in ["8.8.8.8", "172.15.0.1", "172.32.0.1", "192.169.0.1", "11.0.0.1", "169.253.0.1", "2001:db8::1", "fec0::1", "::ffff:8.8.8.8", "", "abc", "256.1.1.1", "1.2.3", "10.0.0.1:80", "::ffff:"] {
            assert!(!is_private_address(bad), "{bad}");
        }
    }
}

/// The PC's addresses worth showing the phone: private IPv4 only, no loopback and no link-local, best first
/// (home Wi-Fi 192.168.x, then 10.x, then the rest). Port of listAddresses in desktop/sync/service.js.
pub fn rank_addresses(ips: impl IntoIterator<Item = Ipv4Addr>) -> Vec<String> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    for ip in ips {
        let [p, q, ..] = ip.octets();
        if p == 127 || (p == 169 && q == 254) || !v4_private(ip) || out.contains(&ip) {
            continue;
        }
        out.push(ip);
    }
    let rank = |ip: &Ipv4Addr| match ip.octets()[0] {
        192 => 0,
        10 => 1,
        _ => 2,
    };
    out.sort_by_key(rank); // stable: equal ranks keep the order they were found in
    out.into_iter().map(|ip| ip.to_string()).collect()
}

#[cfg(test)]
mod rank_tests {
    use super::*;

    fn ips(v: &[&str]) -> Vec<Ipv4Addr> {
        v.iter().map(|s| s.parse().unwrap()).collect()
    }

    #[test]
    fn best_first_without_loopback_link_local_public_or_duplicates() {
        let got = rank_addresses(ips(&["172.20.0.5", "10.0.0.7", "127.0.0.1", "169.254.1.1", "8.8.8.8", "192.168.1.20", "10.0.0.7", "172.16.9.9", "192.168.0.4"]));
        assert_eq!(got, ["192.168.1.20", "192.168.0.4", "10.0.0.7", "172.20.0.5", "172.16.9.9"]);
        assert!(rank_addresses(ips(&["127.0.0.1", "8.8.8.8"])).is_empty());
    }
}
