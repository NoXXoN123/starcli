//! Reachability probes.
//!
//! Default mode shells out to the OS `ping` (ICMP) and treats a successful,
//! TTL-bearing reply as "up". Raw ICMP sockets would need administrator/root
//! privileges, so using the system utility keeps the tool portable.
//! `--tcp PORT` switches to a plain TCP connect instead.

use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Clone)]
pub struct Config {
    pub tcp_port: Option<u16>,
    pub timeout_ms: u64,
}

pub fn probe(target: &str, cfg: &Config) -> bool {
    let (host, explicit_port) = split_target(target);
    match cfg.tcp_port {
        Some(default_port) => probe_tcp(host, explicit_port.unwrap_or(default_port), cfg.timeout_ms),
        None => probe_icmp(host, cfg.timeout_ms),
    }
}

/// Split `host`, `host:port`, `[::1]` or `[::1]:port` into host + optional port.
pub fn split_target(target: &str) -> (&str, Option<u16>) {
    if let Some(rest) = target.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail.strip_prefix(':').and_then(|p| p.parse().ok());
            return (host, port);
        }
    }
    if let Some((host, port)) = target.rsplit_once(':') {
        if !host.is_empty() && !host.contains(':') {
            if let Ok(port) = port.parse::<u16>() {
                return (host, Some(port));
            }
        }
    }
    (target, None)
}

fn probe_icmp(host: &str, timeout_ms: u64) -> bool {
    let mut cmd = Command::new("ping");

    #[cfg(windows)]
    cmd.args(["-n", "1", "-w", &timeout_ms.to_string(), host]);

    #[cfg(target_os = "macos")]
    cmd.args(["-c", "1", "-W", &timeout_ms.to_string(), host]);

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let secs = ((timeout_ms + 999) / 1000).max(1).to_string();
        cmd.args(["-c", "1", "-W", &secs, host]);
    }

    #[cfg(not(any(windows, unix)))]
    {
        let _ = timeout_ms;
        return false;
    }

    cmd.stdin(Stdio::null()).stderr(Stdio::null());

    match cmd.output() {
        Ok(out) => {
            if !out.status.success() {
                return false;
            }
            #[cfg(windows)]
            {
                // Windows ping can return 0 for "Destination host unreachable"
                // when the error comes from a local router; a real echo reply
                // always carries a TTL field.
                let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                text.contains("ttl=") || text.contains("ttl =")
            }
            #[cfg(not(windows))]
            {
                true
            }
        }
        Err(_) => false,
    }
}

fn probe_tcp(host: &str, port: u16, timeout_ms: u64) -> bool {
    let addrs = match (host, port).to_socket_addrs() {
        Ok(addrs) => addrs.take(4).collect::<Vec<_>>(),
        Err(_) => return false,
    };
    if addrs.is_empty() {
        return false;
    }
    let timeout = Duration::from_millis(timeout_ms.max(1));
    addrs
        .iter()
        .any(|addr| TcpStream::connect_timeout(addr, timeout).is_ok())
}

#[cfg(test)]
mod tests {
    use super::split_target;

    #[test]
    fn splits_plain_host() {
        assert_eq!(split_target("example.com"), ("example.com", None));
        assert_eq!(split_target("1.1.1.1"), ("1.1.1.1", None));
    }

    #[test]
    fn splits_host_and_port() {
        assert_eq!(split_target("example.com:8080"), ("example.com", Some(8080)));
        assert_eq!(split_target("1.1.1.1:443"), ("1.1.1.1", Some(443)));
    }

    #[test]
    fn splits_bracketed_ipv6() {
        assert_eq!(split_target("[::1]"), ("::1", None));
        assert_eq!(split_target("[::1]:22"), ("::1", Some(22)));
    }
}
