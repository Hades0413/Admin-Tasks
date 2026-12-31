//! Lectura de `/proc` para datos que `sysinfo` no da con la precisión deseada:
//! E/S de discos físicos y sockets en escucha con su proceso propietario.
//! Los parsers son funciones puras sobre `&str` para poder testearlos.

use std::collections::HashMap;
use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr};

const SECTOR_BYTES: u64 = 512;

/// Contadores acumulados de un disco físico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskCounters {
    pub name: String,
    pub read_bytes: u64,
    pub write_bytes: u64,
    /// Milisegundos con E/S en curso (campo `io_ticks`).
    pub io_ms: u64,
}

pub fn read_disk_counters() -> Vec<DiskCounters> {
    fs::read_to_string("/proc/diskstats")
        .map(|s| parse_disk_counters(&s))
        .unwrap_or_default()
}

pub fn parse_disk_counters(content: &str) -> Vec<DiskCounters> {
    content
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 13 || !is_physical_disk(f[2]) {
                return None;
            }
            Some(DiskCounters {
                name: f[2].to_owned(),
                read_bytes: f[5].parse::<u64>().ok()? * SECTOR_BYTES,
                write_bytes: f[9].parse::<u64>().ok()? * SECTOR_BYTES,
                io_ms: f[12].parse().ok()?,
            })
        })
        .collect()
}

fn is_physical_disk(name: &str) -> bool {
    let digits_after = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty())
    };
    if let Some(rest) = name.strip_prefix("nvme") {
        // nvme0n1 sí, nvme0n1p1 no.
        return rest.contains('n') && !rest.contains('p');
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return !rest.contains('p');
    }
    ["sd", "vd", "xvd", "hd"]
        .iter()
        .any(|p| digits_after(p) && name[p.len()..].chars().all(|c| c.is_ascii_lowercase()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSocket {
    pub protocol: &'static str,
    pub address: String,
    pub port: u16,
    pub loopback: bool,
    pub inode: u64,
}

/// Sockets TCP en LISTEN y UDP sin conectar, IPv4 e IPv6.
pub fn read_listening_sockets() -> Vec<RawSocket> {
    let sources: [(&str, &'static str, bool); 4] = [
        ("/proc/net/tcp", "tcp", false),
        ("/proc/net/tcp6", "tcp6", true),
        ("/proc/net/udp", "udp", false),
        ("/proc/net/udp6", "udp6", true),
    ];
    let mut out = Vec::new();
    for (path, proto, v6) in sources {
        if let Ok(content) = fs::read_to_string(path) {
            out.extend(parse_proc_net(&content, proto, v6));
        }
    }
    out
}

pub fn parse_proc_net(content: &str, protocol: &'static str, ipv6: bool) -> Vec<RawSocket> {
    const TCP_LISTEN: &str = "0A";
    const UDP_UNCONNECTED: &str = "07";
    let wanted = if protocol.starts_with("tcp") {
        TCP_LISTEN
    } else {
        UDP_UNCONNECTED
    };

    content
        .lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 || f[3] != wanted {
                return None;
            }
            let (addr_hex, port_hex) = f[1].split_once(':')?;
            let port = u16::from_str_radix(port_hex, 16).ok()?;
            let inode = f[9].parse::<u64>().ok()?;
            let (address, loopback) = if ipv6 {
                decode_ipv6(addr_hex)?
            } else {
                decode_ipv4(addr_hex)?
            };
            Some(RawSocket {
                protocol,
                address,
                port,
                loopback,
                inode,
            })
        })
        .collect()
}

fn decode_ipv4(hex: &str) -> Option<(String, bool)> {
    let raw = u32::from_str_radix(hex, 16).ok()?;
    let ip = Ipv4Addr::from(raw.to_le_bytes());
    Some((ip.to_string(), ip.is_loopback()))
}

fn decode_ipv6(hex: &str) -> Option<(String, bool)> {
    if hex.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for word in 0..4 {
        let raw = u32::from_str_radix(&hex[word * 8..word * 8 + 8], 16).ok()?;
        bytes[word * 4..word * 4 + 4].copy_from_slice(&raw.to_le_bytes());
    }
    let ip = Ipv6Addr::from(bytes);
    let loopback = ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback());
    Some((ip.to_string(), loopback))
}

/// Conexión TCP/UDP establecida (no en escucha).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawConnection {
    pub protocol: &'static str,
    pub local: String,
    pub local_port: u16,
    pub remote: String,
    pub remote_port: u16,
    pub state: &'static str,
    pub inode: u64,
}

fn tcp_state(code: &str) -> Option<&'static str> {
    Some(match code {
        "01" => "ESTABLISHED",
        "02" => "SYN_SENT",
        "03" => "SYN_RECV",
        "04" => "FIN_WAIT1",
        "05" => "FIN_WAIT2",
        "06" => "TIME_WAIT",
        "08" => "CLOSE_WAIT",
        "09" => "LAST_ACK",
        "0B" => "CLOSING",
        _ => return None,
    })
}

pub fn read_connections() -> Vec<RawConnection> {
    let sources: [(&str, &'static str, bool); 4] = [
        ("/proc/net/tcp", "tcp", false),
        ("/proc/net/tcp6", "tcp6", true),
        ("/proc/net/udp", "udp", false),
        ("/proc/net/udp6", "udp6", true),
    ];
    let mut out = Vec::new();
    for (path, proto, v6) in sources {
        if let Ok(content) = fs::read_to_string(path) {
            out.extend(parse_connections(&content, proto, v6));
        }
    }
    out
}

pub fn parse_connections(content: &str, protocol: &'static str, ipv6: bool) -> Vec<RawConnection> {
    let decode = |hex: &str| {
        if ipv6 {
            decode_ipv6(hex)
        } else {
            decode_ipv4(hex)
        }
    };
    content
        .lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 {
                return None;
            }
            let state = if protocol.starts_with("tcp") {
                tcp_state(f[3])?
            } else if f[3] == "01" {
                "ESTABLISHED"
            } else {
                return None;
            };
            let (la, lp) = f[1].split_once(':')?;
            let (ra, rp) = f[2].split_once(':')?;
            let remote_port = u16::from_str_radix(rp, 16).ok()?;
            if remote_port == 0 {
                return None;
            }
            Some(RawConnection {
                protocol,
                local: decode(la)?.0,
                local_port: u16::from_str_radix(lp, 16).ok()?,
                remote: decode(ra)?.0,
                remote_port,
                state,
                inode: f[9].parse().ok()?,
            })
        })
        .collect()
}

/// Hilos de un proceso (campo `num_threads` de `/proc/<pid>/stat`).
pub fn thread_count(pid: u32) -> Option<u32> {
    parse_thread_count(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

pub fn parse_thread_count(stat: &str) -> Option<u32> {
    // El nombre, entre paréntesis, puede llevar espacios y paréntesis: se cuenta
    // desde el último «)». `num_threads` es el campo 20 (el 18.º tras el nombre).
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(17)?.parse().ok()
}

/// Inodo de socket → (pid, nombre). Solo se resuelven los procesos cuyo
/// `/proc/<pid>/fd` es legible (los del usuario); el resto queda sin dueño.
pub fn socket_owners() -> HashMap<u64, (u32, String)> {
    let mut owners = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return owners;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(fds) = fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        let name = fs::read_to_string(entry.path().join("comm"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        for fd in fds.flatten() {
            let Ok(target) = fs::read_link(fd.path()) else {
                continue;
            };
            let target = target.to_string_lossy();
            if let Some(inode) = target
                .strip_prefix("socket:[")
                .and_then(|s| s.strip_suffix(']'))
                && let Ok(inode) = inode.parse()
            {
                owners.entry(inode).or_insert_with(|| (pid, name.clone()));
            }
        }
    }
    owners
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_from_stat() {
        let stat = "42 (a (b) c) S 1 42 42 0 -1 4194560 1 0 0 0 5 3 0 0 20 0 7 0 100 0 0";
        assert_eq!(parse_thread_count(stat), Some(7));
        assert_eq!(parse_thread_count("basura"), None);
    }

    #[test]
    fn diskstats_per_physical_disk() {
        let sample = "\
 259       0 nvme0n1 100 0 2000 0 50 0 4000 0 0 0 0
 259       1 nvme0n1p1 10 0 999 0 5 0 999 0 0 0 0
   8       0 sda 1 0 10 0 1 0 20 0 0 0 0
   8       1 sda1 1 0 99 0 1 0 99 0 0 0 0
   7       0 loop0 1 0 77 0 0 0 0 0 0 0 0
 253       0 dm-0 1 0 55 0 0 0 55 0 0 0 0";
        let per_disk = parse_disk_counters(sample);
        assert_eq!(
            per_disk.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["nvme0n1", "sda"]
        );
        assert_eq!(
            (per_disk[0].read_bytes, per_disk[0].write_bytes),
            (2000 * 512, 4000 * 512)
        );
    }

    #[test]
    fn proc_net_tcp_ipv4() {
        let sample = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0CEA 00000000:0000 0A 00000000:00000000 00:00000000 00000000   120        0 31337 1
   1: 00000000:1BA6 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 4242 1
   2: 0100007F:0CEA 0100007F:D431 01 00000000:00000000 00:00000000 00000000   120        0 999 1";
        let s = parse_proc_net(sample, "tcp", false);
        assert_eq!(s.len(), 2);
        assert_eq!(
            (s[0].address.as_str(), s[0].port, s[0].loopback, s[0].inode),
            ("127.0.0.1", 3306, true, 31337)
        );
        assert_eq!(
            (s[1].address.as_str(), s[1].port, s[1].loopback),
            ("0.0.0.0", 7078, false)
        );
    }

    #[test]
    fn established_connections() {
        let sample = "header
   0: 0100007F:0CEA 00000000:0000 0A 00000000:00000000 00:00000000 00000000   120        0 1 1
   1: 6401A8C0:D431 22D85D8E:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 77 1";
        let c = parse_connections(sample, "tcp", false);
        assert_eq!(c.len(), 1);
        assert_eq!(
            (
                c[0].local.as_str(),
                c[0].remote.as_str(),
                c[0].remote_port,
                c[0].state
            ),
            ("192.168.1.100", "142.93.216.34", 443, "ESTABLISHED")
        );
    }

    #[test]
    fn proc_net_tcp_ipv6() {
        let sample = "header
   0: 00000000000000000000000001000000:0016 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 555 1
   1: 00000000000000000000000000000000:1538 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 556 1";
        let s = parse_proc_net(sample, "tcp6", true);
        assert_eq!(
            (s[0].address.as_str(), s[0].port, s[0].loopback),
            ("::1", 22, true)
        );
        assert_eq!(
            (s[1].address.as_str(), s[1].port, s[1].loopback),
            ("::", 5432, false)
        );
    }
}
