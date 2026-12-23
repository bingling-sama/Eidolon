//! Access rules for client-supplied texture targets: which network addresses may be contacted and
//! which local files may be read.

use std::error::Error;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use reqwest::{dns, Url};

/// An address block in CIDR notation, e.g. `192.168.1.0/24`. A bare address means a single host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CidrBlock {
    network: IpAddr,
    prefix: u8,
}

impl CidrBlock {
    fn contains(&self, ip: IpAddr) -> bool {
        let (network, ip, width) = match (self.network, ip) {
            (IpAddr::V4(network), IpAddr::V4(ip)) => {
                (u128::from(network.to_bits()), u128::from(ip.to_bits()), 32)
            }
            (IpAddr::V6(network), IpAddr::V6(ip)) => (network.to_bits(), ip.to_bits(), 128),
            _ => return false,
        };
        // Any difference left after dropping the host bits is in the prefix. `/0` drops all bits.
        let host_bits = width - u32::from(self.prefix);
        (network ^ ip).checked_shr(host_bits).unwrap_or(0) == 0
    }
}

impl FromStr for CidrBlock {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("'{value}' is not an IP address or CIDR block");
        let (address, prefix) = match value.trim().split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (value.trim(), None),
        };
        let network: IpAddr = address.parse().map_err(|_| invalid())?;
        let max_prefix = if network.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(prefix) => prefix.parse().map_err(|_| invalid())?,
            None => max_prefix,
        };
        if prefix > max_prefix {
            return Err(invalid());
        }
        Ok(Self { network, prefix })
    }
}

/// Decides which addresses the texture client may connect to: public ones, plus the blocks an
/// operator explicitly allowed.
///
/// The HTTP client must use it in two places: as DNS resolver for host names, and through
/// `check_url` for the initial URL and each redirect.
#[derive(Clone, Debug, Default)]
pub struct NetworkPolicy {
    allowed: Vec<CidrBlock>,
}

impl NetworkPolicy {
    pub fn new(allowed: Vec<CidrBlock>) -> Self {
        Self { allowed }
    }

    pub fn allows(&self, ip: IpAddr) -> bool {
        // `::ffff:a.b.c.d` connects to a.b.c.d, so judge it as that IPv4 address.
        let ip = ip.to_canonical();
        is_public(ip) || self.allowed.iter().any(|block| block.contains(ip))
    }

    /// Check a URL whose host is a literal address. HTTP clients connect to those without asking
    /// the DNS resolver; host names pass here and are checked when they are resolved.
    pub fn check_url(&self, url: &Url) -> Result<(), DisallowedAddress> {
        // `Url` has already normalized alternative IPv4 spellings such as `127.1` or `0x7f000001`.
        let host = url.host_str().unwrap_or_default();
        let literal = host.trim_start_matches('[').trim_end_matches(']');
        match literal.parse::<IpAddr>() {
            Ok(ip) if !self.allows(ip) => Err(DisallowedAddress),
            _ => Ok(()),
        }
    }
}

/// Resolves host names to permitted addresses only. The client connects to exactly the returned
/// addresses, so a name cannot resolve differently between check and use.
impl dns::Resolve for NetworkPolicy {
    fn resolve(&self, name: dns::Name) -> dns::Resolving {
        let policy = self.clone();
        Box::pin(async move {
            let resolved: Vec<SocketAddr> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            let permitted: Vec<SocketAddr> = resolved
                .iter()
                .copied()
                .filter(|address| policy.allows(address.ip()))
                .collect();
            if permitted.is_empty() && !resolved.is_empty() {
                return Err(DisallowedAddress.into());
            }
            Ok::<dns::Addrs, Box<dyn Error + Send + Sync>>(Box::new(permitted.into_iter()))
        })
    }
}

#[derive(Debug)]
pub struct DisallowedAddress;

impl DisallowedAddress {
    /// Whether an HTTP client error was caused by the network policy.
    pub fn caused(error: &(dyn Error + 'static)) -> bool {
        error.is::<Self>() || error.source().is_some_and(Self::caused)
    }
}

impl fmt::Display for DisallowedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("destination address is not allowed")
    }
}

impl Error for DisallowedAddress {}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

/// Rejects the special-purpose blocks of the IANA IPv4 registry that are not globally reachable.
fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let special = ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0 // "this network"
        || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 192 && b == 88 && c == 99) // deprecated 6to4 relays
        || (a == 198 && (b == 18 || b == 19)) // benchmarking
        || a >= 224 // multicast, reserved and broadcast
        || ip == Ipv4Addr::new(168, 63, 129, 16); // Azure platform endpoint
    !special
}

/// Accepts only global unicast space (`2000::/3`), minus its special-purpose blocks. Transition
/// addresses that embed an IPv4 destination are judged by that destination.
fn is_public_v6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    let embedded_v4 = |high: u16, low: u16| {
        let [a, b] = high.to_be_bytes();
        let [c, d] = low.to_be_bytes();
        Ipv4Addr::new(a, b, c, d)
    };
    match segments {
        // NAT64 well-known prefix, 64:ff9b::/96
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => is_public_v4(embedded_v4(high, low)),
        // 6to4, 2002::/16
        [0x2002, high, low, ..] => is_public_v4(embedded_v4(high, low)),
        // IETF protocol assignments including Teredo, 2001::/23
        [0x2001, second, ..] if second < 0x200 => false,
        // Documentation, 2001:db8::/32 and 3fff::/20
        [0x2001, 0xdb8, ..] => false,
        [0x3fff, second, ..] if second < 0x1000 => false,
        [first, ..] => first & 0xe000 == 0x2000,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum LocalReadError {
    /// Missing, unreadable, not a regular file, or outside the root. Kept as one case so that
    /// callers cannot tell clients which of these applied.
    Unavailable,
    TooLarge,
}

/// The only directory local texture targets may be read from.
///
/// The directory itself is trusted: someone who can replace files in it while a request is being
/// served could swap in a symlink after the path has been checked.
#[derive(Clone, Debug)]
pub struct LocalTextureRoot {
    configured: PathBuf,
    canonical: PathBuf,
}

impl LocalTextureRoot {
    pub fn new(directory: &Path) -> std::io::Result<Self> {
        let canonical = directory.canonicalize()?;
        if !canonical.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotADirectory,
                "texture directory is not a directory",
            ));
        }
        Ok(Self {
            configured: directory.to_path_buf(),
            canonical,
        })
    }

    /// Read a texture given relative to the root, or as an absolute path below it. Blocking.
    pub fn read(&self, target: &str, max_bytes: usize) -> Result<Vec<u8>, LocalReadError> {
        // Settle this on the text alone, before the path reaches the filesystem: on Windows, merely
        // resolving `\\host\share` contacts that host.
        let relative = self
            .relative_path(Path::new(target))
            .ok_or(LocalReadError::Unavailable)?;

        // A symlink below the root may still lead out of it, so check the resolved path too.
        let path = self
            .canonical
            .join(relative)
            .canonicalize()
            .map_err(|_| LocalReadError::Unavailable)?;
        if !path.starts_with(&self.canonical) || !path.is_file() {
            return Err(LocalReadError::Unavailable);
        }

        let file = File::open(&path).map_err(|_| LocalReadError::Unavailable)?;
        let mut bytes = Vec::new();
        file.take(max_bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| LocalReadError::Unavailable)?;
        if bytes.len() > max_bytes {
            return Err(LocalReadError::TooLarge);
        }
        Ok(bytes)
    }

    fn relative_path<'a>(&self, target: &'a Path) -> Option<&'a Path> {
        let relative = if target.is_absolute() {
            target
                .strip_prefix(&self.configured)
                .or_else(|_| target.strip_prefix(&self.canonical))
                .ok()?
        } else {
            target
        };
        relative
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
            .then_some(relative)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(policy: &NetworkPolicy, ip: &str) -> bool {
        policy.allows(ip.parse().unwrap())
    }

    #[test]
    fn test_default_policy_blocks_non_public_addresses() {
        let policy = NetworkPolicy::default();
        for ip in [
            "0.0.0.0",
            "10.0.0.5",
            "100.100.100.200",
            "127.0.0.1",
            "127.8.8.8",
            "168.63.129.16",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.192",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "::ffff:10.0.0.5",
            "::ffff:169.254.169.254",
            "64:ff9b::a9fe:a9fe",
            "64:ff9b:1::1",
            "100::1",
            "2001::1",
            "2001:db8::1",
            "2002:7f00:1::",
            "2002:a00:5::1",
            "3fff::1",
            "fc00::1",
            "fd00:ec2::254",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!allows(&policy, ip), "{ip} must be blocked");
        }
    }

    #[test]
    fn test_default_policy_allows_public_addresses() {
        let policy = NetworkPolicy::default();
        for ip in [
            "1.1.1.1",
            "100.63.255.255",
            "100.128.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "192.0.1.1",
            "198.17.0.1",
            "198.20.0.1",
            "223.255.255.255",
            "::ffff:1.1.1.1",
            "64:ff9b::101:101",
            "2002:101:101::1",
            "2001:4860:4860::8888",
            "2606:4700:4700::1111",
        ] {
            assert!(allows(&policy, ip), "{ip} must be allowed");
        }
    }

    #[test]
    fn test_allowed_blocks_extend_the_policy() {
        let policy = NetworkPolicy::new(vec![
            "192.168.1.0/24".parse().unwrap(),
            "fd00:1234::/32".parse().unwrap(),
            "127.0.0.1".parse().unwrap(),
        ]);
        assert!(allows(&policy, "192.168.1.77"));
        assert!(allows(&policy, "::ffff:192.168.1.77"));
        assert!(allows(&policy, "fd00:1234:5678::1"));
        assert!(allows(&policy, "127.0.0.1"));
        assert!(!allows(&policy, "192.168.2.1"));
        assert!(!allows(&policy, "fd00:1235::1"));
        assert!(!allows(&policy, "127.0.0.2"));

        let any_v4 = NetworkPolicy::new(vec!["0.0.0.0/0".parse().unwrap()]);
        assert!(allows(&any_v4, "10.0.0.5"));
        assert!(!allows(&any_v4, "::1"));
    }

    #[test]
    fn test_cidr_block_rejects_malformed_input() {
        for value in [
            "",
            "localhost",
            "10.0.0.0/33",
            "10.0.0.0/-1",
            "10.0.0/8",
            "::/129",
            "10.0.0.0/",
        ] {
            assert!(value.parse::<CidrBlock>().is_err(), "{value:?}");
        }
    }

    /// A directory with `root/inside.png`, `root/sub/nested.png` and `secret.png` next to the root.
    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> Self {
            let base = std::env::temp_dir().join(format!("eidolon-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir_all(base.join("root/sub")).unwrap();
            std::fs::write(base.join("root/inside.png"), b"inside").unwrap();
            std::fs::write(base.join("root/sub/nested.png"), b"nested").unwrap();
            std::fs::write(base.join("secret.png"), b"secret").unwrap();
            Self(base)
        }

        fn root(&self) -> LocalTextureRoot {
            LocalTextureRoot::new(&self.0.join("root")).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_local_root_reads_files_below_it() {
        let fixture = Fixture::new("local-inside");
        let root = fixture.root();
        assert_eq!(root.read("inside.png", 100).unwrap(), b"inside");
        assert_eq!(root.read("./sub/nested.png", 100).unwrap(), b"nested");
        let absolute = fixture.0.join("root/inside.png");
        assert_eq!(
            root.read(absolute.to_str().unwrap(), 100).unwrap(),
            b"inside"
        );
    }

    #[test]
    fn test_local_root_hides_everything_else() {
        let fixture = Fixture::new("local-outside");
        let root = fixture.root();
        let absolute_secret = fixture.0.join("secret.png");
        let absolute_escape = fixture.0.join("root/../secret.png");
        for target in [
            "../secret.png",
            "sub/../../secret.png",
            absolute_secret.to_str().unwrap(),
            absolute_escape.to_str().unwrap(),
            "/etc/passwd",
            "missing.png",
            "sub",
            "",
        ] {
            assert_eq!(
                root.read(target, 100),
                Err(LocalReadError::Unavailable),
                "{target:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn test_local_root_rejects_symlinks_leading_out() {
        let fixture = Fixture::new("local-symlink");
        let link = fixture.0.join("root/link.png");
        std::os::unix::fs::symlink(fixture.0.join("secret.png"), &link).unwrap();
        let root = fixture.root();
        assert_eq!(root.read("link.png", 100), Err(LocalReadError::Unavailable));
    }

    #[test]
    fn test_local_root_enforces_size_limit() {
        let fixture = Fixture::new("local-size");
        let root = fixture.root();
        assert_eq!(root.read("inside.png", 6).unwrap(), b"inside");
        assert_eq!(root.read("inside.png", 5), Err(LocalReadError::TooLarge));
    }

    #[test]
    fn test_local_root_must_be_a_directory() {
        let fixture = Fixture::new("local-root");
        assert!(LocalTextureRoot::new(&fixture.0.join("secret.png")).is_err());
        assert!(LocalTextureRoot::new(&fixture.0.join("missing")).is_err());
    }
}
