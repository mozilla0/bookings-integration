//! Adresse der Besucherin hinter dem Ingress von Azure Container Apps.
//!
//! Azure hängt die Adresse der Verbindung rechts an `X-Forwarded-For` an. Nur dieser letzte Eintrag
//! ist verlässlich, alles links davon kann der Client selbst gesetzt haben. Steht ein eigener Proxy
//! davor, überspringt `TRUSTED_PROXIES` dessen Adressen.

use std::net::{IpAddr, SocketAddr};

pub fn client_ip(forwarded: Option<&str>, trusted: &[String], peer: IpAddr) -> String {
    for part in forwarded.unwrap_or("").rsplit(',') {
        let part = part.trim();
        let ip = part
            .parse::<IpAddr>()
            .or_else(|_| part.parse::<SocketAddr>().map(|a| a.ip()));
        match ip {
            Ok(ip) if trusted.iter().any(|c| in_cidr(c, &ip)) => continue,
            Ok(ip) => return ip.to_string(),
            Err(_) => break,
        }
    }
    peer.to_string()
}

/// Enthält «10.0.0.0/8», «10.0.0.5» oder «fd00::/8» die Adresse?
fn in_cidr(cidr: &str, ip: &IpAddr) -> bool {
    let (net, bits) = cidr
        .split_once('/')
        .map_or((cidr, None), |(n, b)| (n, Some(b)));
    let max = if ip.is_ipv4() { 32 } else { 128 };
    let bits = match bits.map(str::parse::<u32>) {
        None => max,
        Some(Ok(b)) if b <= max => b,
        _ => return false,
    };
    let as_bits = |ip: &IpAddr| match ip {
        IpAddr::V4(v) => u128::from(u32::from(*v)),
        IpAddr::V6(v) => u128::from(*v),
    };
    match net.parse::<IpAddr>() {
        Ok(n) if n.is_ipv4() == ip.is_ipv4() => {
            (as_bits(&n) ^ as_bits(ip))
                .checked_shr(max - bits)
                .unwrap_or(0)
                == 0
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresse() {
        let peer: IpAddr = "100.100.0.5".parse().unwrap();
        let ip = |h: Option<&str>, t: &[&str]| {
            client_ip(
                h,
                &t.iter().map(|x| x.to_string()).collect::<Vec<_>>(),
                peer,
            )
        };
        // vorangestellte Fälschung wird ignoriert
        assert_eq!(ip(Some("1.2.3.4, 203.0.113.7"), &[]), "203.0.113.7");
        assert_eq!(ip(Some("203.0.113.7:51234"), &[]), "203.0.113.7");
        assert_eq!(ip(Some("2001:db8::1"), &[]), "2001:db8::1");
        assert_eq!(ip(None, &[]), "100.100.0.5");
        assert_eq!(ip(Some("203.0.113.7, unsinn"), &[]), "100.100.0.5");
        // eigener Proxy davor
        assert_eq!(
            ip(Some("203.0.113.7, 10.1.0.4"), &["10.1.0.0/16"]),
            "203.0.113.7"
        );
    }

    #[test]
    fn netze() {
        let c = |n: &str, i: &str| in_cidr(n, &i.parse().unwrap());
        assert!(c("192.168.3.0/24", "192.168.3.33") && !c("192.168.3.0/24", "192.168.4.1"));
        assert!(c("10.0.0.5", "10.0.0.5") && !c("10.0.0.5", "10.0.0.6"));
        assert!(c("fd00::/8", "fd12::1") && !c("fd00::/8", "10.0.0.1"));
        assert!(c("0.0.0.0/0", "8.8.8.8") && c("::/0", "2001:db8::1"));
        assert!(!c("10.0.0.0/99", "10.0.0.1"));
    }
}
