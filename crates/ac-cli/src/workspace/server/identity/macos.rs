use std::{
    collections::BTreeSet,
    io,
    net::{Ipv4Addr, SocketAddr},
};

const XSO_SOCKET: u32 = 0x001;
const XSO_INPCB: u32 = 0x010;
const INP_IPV4: u8 = 0x1;
const INP_IPV6: u8 = 0x2;
const IPPROTO_TCP: i32 = 6;
const AF_INET: i32 = 2;
const XINPGEN_MIN_LEN: usize = 24;
const XINPCB_MIN_LEN: usize = 80;
const XSOCKET_MIN_LEN: usize = 76;
const MACSYS_PREFIX: &str = "/Library/SystemExtensions/";
const MACSYS_SUFFIX: &str = "/io.tailscale.ipn.macsys.network-extension.systemextension/Contents/MacOS/io.tailscale.ipn.macsys.network-extension";
const APP_STORE_EXTENSION: &str =
    "/Applications/Tailscale.app/Contents/PlugIns/IPNExtension.appex/Contents/MacOS/IPNExtension";

#[derive(Clone, Copy)]
struct Inpcb {
    ptr: u64,
    local_ip: Ipv4Addr,
    local_port: u16,
    foreign_ip: Ipv4Addr,
    foreign_port: u16,
}

#[derive(Debug, PartialEq, Eq)]
enum Lookup {
    Owner(u32, i32),
    Unmatched,
    Ambiguous,
    Malformed,
}

#[cfg(target_os = "macos")]
pub(super) fn proxy(peer: SocketAddr, server: SocketAddr, uid: u32) -> (bool, bool) {
    if peer.is_ipv6() {
        return (true, false);
    }
    proxy_with(sysctl_pcblist_n(), peer, server, uid, proc_pidpath)
}

fn proxy_with(
    data: io::Result<Vec<u8>>,
    peer: SocketAddr,
    server: SocketAddr,
    uid: u32,
    path_of: impl FnOnce(i32) -> Option<String>,
) -> (bool, bool) {
    if peer.is_ipv6() {
        return (true, false);
    }
    let Ok(bytes) = data else {
        return (false, false);
    };
    match pcblist_owner(&bytes, peer, server) {
        Lookup::Malformed | Lookup::Ambiguous => (false, false),
        Lookup::Unmatched => (true, false),
        Lookup::Owner(found_uid, pid) => {
            if found_uid != uid {
                return (true, false);
            }
            let Some(path) = path_of(pid) else {
                return (false, false);
            };
            (true, is_tailscale_proxy_path(&path, found_uid))
        }
    }
}

fn roundup64(len: usize) -> Option<usize> {
    len.checked_add(7).map(|n| n & !7)
}

fn read_u32(slice: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(
        slice.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_i32(slice: &[u8], offset: usize) -> Option<i32> {
    Some(i32::from_ne_bytes(
        slice.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_u64(slice: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_ne_bytes(
        slice.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

fn read_u16_be(slice: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        slice.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_ipv4(slice: &[u8], offset: usize) -> Option<Ipv4Addr> {
    let octets: [u8; 4] = slice.get(offset..offset + 4)?.try_into().ok()?;
    Some(Ipv4Addr::from(octets))
}

fn parse_inpcb(rec: &[u8]) -> Option<Inpcb> {
    if rec.len() < XINPCB_MIN_LEN {
        return None;
    }
    let vflag = *rec.get(44)?;
    if (vflag & INP_IPV4) == 0 || (vflag & INP_IPV6) != 0 {
        return None;
    }
    let ptr = read_u64(rec, 8)?;
    if ptr == 0 {
        return None;
    }
    Some(Inpcb {
        ptr,
        foreign_port: read_u16_be(rec, 16)?,
        local_port: read_u16_be(rec, 18)?,
        foreign_ip: read_ipv4(rec, 60)?,
        local_ip: read_ipv4(rec, 76)?,
    })
}

fn pcblist_owner(data: &[u8], client: SocketAddr, server: SocketAddr) -> Lookup {
    let (SocketAddr::V4(client), SocketAddr::V4(server)) = (client, server) else {
        return Lookup::Unmatched;
    };
    let Some(xig_len) = read_u32(data, 0).and_then(|v| usize::try_from(v).ok()) else {
        return Lookup::Malformed;
    };
    if xig_len < XINPGEN_MIN_LEN || xig_len > data.len() {
        return Lookup::Malformed;
    }
    let Some(mut offset) = roundup64(xig_len) else {
        return Lookup::Malformed;
    };
    let mut pending: Option<Inpcb> = None;
    let mut matches: BTreeSet<(u64, u32, i32)> = BTreeSet::new();
    let mut saw_trailer = false;

    while offset + 8 <= data.len() {
        let Some(xlen) = read_u32(data, offset).and_then(|v| usize::try_from(v).ok()) else {
            return Lookup::Malformed;
        };
        let Some(xkind) = read_u32(data, offset + 4) else {
            return Lookup::Malformed;
        };
        let Some(end) = offset.checked_add(xlen) else {
            return Lookup::Malformed;
        };
        if xlen < 8 || end > data.len() {
            return Lookup::Malformed;
        }
        let Some(step) = roundup64(xlen) else {
            return Lookup::Malformed;
        };
        if xlen == xig_len && (end == data.len() || offset.checked_add(step) == Some(data.len())) {
            saw_trailer = true;
            break;
        }
        let rec = &data[offset..end];
        if xkind == XSO_INPCB {
            pending = parse_inpcb(rec);
        } else if xkind == XSO_SOCKET
            && let Some(inpcb) = pending.take()
            && rec.len() >= XSOCKET_MIN_LEN
            && let (Some(xso_so), Some(xso_pcb), Some(protocol), Some(family)) = (
                read_u64(rec, 8),
                read_u64(rec, 28),
                read_i32(rec, 36),
                read_i32(rec, 40),
            )
            && xso_so != 0
            && xso_pcb == inpcb.ptr
            && protocol == IPPROTO_TCP
            && family == AF_INET
            && inpcb.local_ip == *client.ip()
            && inpcb.local_port == client.port()
            && inpcb.foreign_ip == *server.ip()
            && inpcb.foreign_port == server.port()
            && let (Some(so_uid), Some(last_pid), Some(e_pid)) =
                (read_u32(rec, 64), read_i32(rec, 68), read_i32(rec, 72))
        {
            let pid = if e_pid != 0 { e_pid } else { last_pid };
            matches.insert((xso_so, so_uid, pid));
        }
        let Some(next) = offset.checked_add(step) else {
            return Lookup::Malformed;
        };
        offset = next;
    }

    if !saw_trailer {
        return Lookup::Malformed;
    }
    let mut iter = matches.into_iter();
    match (iter.next(), iter.next()) {
        (None, _) => Lookup::Unmatched,
        (Some((_, uid, pid)), None) => Lookup::Owner(uid, pid),
        (Some(_), Some(_)) => Lookup::Ambiguous,
    }
}

fn is_macsys_extension(path: &str) -> bool {
    let Some(rest) = path.strip_prefix(MACSYS_PREFIX) else {
        return false;
    };
    let Some(uuid) = rest.strip_suffix(MACSYS_SUFFIX) else {
        return false;
    };
    !uuid.is_empty() && uuid != "." && uuid != ".." && !uuid.contains('/')
}

fn is_root_tailscaled(path: &str, uid: u32) -> bool {
    uid == 0
        && path.starts_with('/')
        && !path.split('/').any(|part| part == "..")
        && path
            .rsplit_once('/')
            .is_some_and(|(_, name)| name == "tailscaled")
}

fn is_tailscale_proxy_path(path: &str, uid: u32) -> bool {
    path == APP_STORE_EXTENSION || is_macsys_extension(path) || is_root_tailscaled(path, uid)
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn sysctl_pcblist_n() -> io::Result<Vec<u8>> {
    const NAME: &[u8] = b"net.inet.tcp.pcblist_n\0";
    for _ in 0..4 {
        let mut size: libc::size_t = 0;
        let rc = unsafe {
            libc::sysctlbyname(
                NAME.as_ptr().cast(),
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        let capacity = size.saturating_add(size / 4).saturating_add(65_536);
        let mut buf = vec![0u8; capacity];
        let mut written = capacity;
        let rc = unsafe {
            libc::sysctlbyname(
                NAME.as_ptr().cast(),
                buf.as_mut_ptr().cast(),
                &mut written,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc == 0 {
            buf.truncate(written);
            return Ok(buf);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::ENOMEM) {
            return Err(err);
        }
    }
    Err(io::Error::from_raw_os_error(libc::ENOMEM))
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn proc_pidpath(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    let len = usize::try_from(n).ok()?.min(buf.len());
    std::str::from_utf8(&buf[..len]).ok().map(str::to_owned)
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
