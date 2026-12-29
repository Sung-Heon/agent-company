use super::*;
use std::io::{Error, ErrorKind};

const XSO_TCPCB: u32 = 0x020;

fn push_padded(buf: &mut Vec<u8>, rec: &[u8]) {
    buf.extend_from_slice(rec);
    let padded = roundup64(rec.len()).unwrap();
    buf.resize(buf.len() + (padded - rec.len()), 0);
}

fn xinpgen(len: u32) -> Vec<u8> {
    let mut rec = vec![0u8; len as usize];
    rec[0..4].copy_from_slice(&len.to_ne_bytes());
    rec
}

fn inpcb_rec(ptr: u64, local: SocketAddr, foreign: SocketAddr, vflag: u8) -> Vec<u8> {
    let (SocketAddr::V4(local), SocketAddr::V4(foreign)) = (local, foreign) else {
        panic!("expected IPv4");
    };
    let mut rec = vec![0u8; 104];
    rec[0..4].copy_from_slice(&104u32.to_ne_bytes());
    rec[4..8].copy_from_slice(&XSO_INPCB.to_ne_bytes());
    rec[8..16].copy_from_slice(&ptr.to_ne_bytes());
    rec[16..18].copy_from_slice(&foreign.port().to_be_bytes());
    rec[18..20].copy_from_slice(&local.port().to_be_bytes());
    rec[44] = vflag;
    rec[60..64].copy_from_slice(&foreign.ip().octets());
    rec[76..80].copy_from_slice(&local.ip().octets());
    rec
}

fn socket_rec(xso_so: u64, xso_pcb: u64, uid: u32, last_pid: i32, e_pid: i32) -> Vec<u8> {
    let mut rec = vec![0u8; 104];
    rec[0..4].copy_from_slice(&104u32.to_ne_bytes());
    rec[4..8].copy_from_slice(&XSO_SOCKET.to_ne_bytes());
    rec[8..16].copy_from_slice(&xso_so.to_ne_bytes());
    rec[28..36].copy_from_slice(&xso_pcb.to_ne_bytes());
    rec[36..40].copy_from_slice(&IPPROTO_TCP.to_ne_bytes());
    rec[40..44].copy_from_slice(&AF_INET.to_ne_bytes());
    rec[64..68].copy_from_slice(&uid.to_ne_bytes());
    rec[68..72].copy_from_slice(&last_pid.to_ne_bytes());
    rec[72..76].copy_from_slice(&e_pid.to_ne_bytes());
    rec
}

fn tcpcb_rec(len: u32) -> Vec<u8> {
    let mut rec = vec![0u8; len as usize];
    rec[0..4].copy_from_slice(&len.to_ne_bytes());
    rec[4..8].copy_from_slice(&XSO_TCPCB.to_ne_bytes());
    rec
}

fn at(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

#[test]
fn pcblist_parses_204_byte_xtcpcb_n_with_roundup64_padding() {
    let mut buf = Vec::new();
    push_padded(&mut buf, &xinpgen(24));
    push_padded(&mut buf, &inpcb_rec(0x1000, at(50000), at(4817), INP_IPV4));
    push_padded(&mut buf, &socket_rec(0x2000, 0x1000, 501, 111, 0));
    push_padded(&mut buf, &tcpcb_rec(204));
    push_padded(&mut buf, &inpcb_rec(0x3000, at(50001), at(4817), INP_IPV4));
    push_padded(&mut buf, &socket_rec(0x4000, 0x3000, 0, 222, 333));
    push_padded(&mut buf, &tcpcb_rec(204));
    buf.extend_from_slice(&xinpgen(24));

    assert_eq!(
        pcblist_owner(&buf, at(50000), at(4817)),
        Lookup::Owner(501, 111)
    );
    assert_eq!(
        pcblist_owner(&buf, at(50001), at(4817)),
        Lookup::Owner(0, 333)
    );
    assert_eq!(pcblist_owner(&buf, at(50002), at(4817)), Lookup::Unmatched);
}

#[test]
fn valid_masked_table_with_zero_matches_falls_back_to_404_instead_of_503() {
    let mut buf = Vec::new();
    push_padded(&mut buf, &xinpgen(24));
    push_padded(&mut buf, &inpcb_rec(0x1000, at(50000), at(4817), INP_IPV4));
    push_padded(&mut buf, &socket_rec(0x2000, 0x1000, 501, 111, 0));
    buf.extend_from_slice(&xinpgen(24));

    assert_eq!(
        proxy_with(Ok(buf), at(50999), at(4817), 0, |_| {
            panic!("path lookup must not run for unmatched socket")
        }),
        (true, false)
    );
}

#[test]
fn malformed_truncated_ambiguous_or_failed_sysctl_returns_untold_503() {
    let mut truncated = Vec::new();
    push_padded(&mut truncated, &xinpgen(24));
    push_padded(
        &mut truncated,
        &inpcb_rec(0x1000, at(50000), at(4817), INP_IPV4),
    );
    push_padded(&mut truncated, &socket_rec(0x2000, 0x1000, 0, 111, 0));
    assert_eq!(
        pcblist_owner(&truncated, at(50000), at(4817)),
        Lookup::Malformed
    );
    assert_eq!(
        proxy_with(Ok(truncated), at(50000), at(4817), 0, |_| None),
        (false, false)
    );

    let mut ambiguous = Vec::new();
    push_padded(&mut ambiguous, &xinpgen(24));
    push_padded(
        &mut ambiguous,
        &inpcb_rec(0x1000, at(50000), at(4817), INP_IPV4),
    );
    push_padded(&mut ambiguous, &socket_rec(0x2000, 0x1000, 0, 111, 0));
    push_padded(
        &mut ambiguous,
        &inpcb_rec(0x3000, at(50000), at(4817), INP_IPV4),
    );
    push_padded(&mut ambiguous, &socket_rec(0x4000, 0x3000, 0, 222, 0));
    ambiguous.extend_from_slice(&xinpgen(24));
    assert_eq!(
        pcblist_owner(&ambiguous, at(50000), at(4817)),
        Lookup::Ambiguous
    );
    assert_eq!(
        proxy_with(Ok(ambiguous), at(50000), at(4817), 0, |_| Some(
            APP_STORE_EXTENSION.into()
        )),
        (false, false)
    );

    assert_eq!(
        proxy_with(
            Err(Error::from(ErrorKind::PermissionDenied)),
            at(50000),
            at(4817),
            0,
            |_| None
        ),
        (false, false)
    );
}

#[test]
fn tailscale_proxy_path_verifies_known_binaries_and_rejects_local_imposters() {
    let macsys = "/Library/SystemExtensions/11111111-2222-3333-4444-555555555555/io.tailscale.ipn.macsys.network-extension.systemextension/Contents/MacOS/io.tailscale.ipn.macsys.network-extension";
    assert!(is_tailscale_proxy_path(macsys, 0));
    assert!(is_tailscale_proxy_path(APP_STORE_EXTENSION, 501));
    assert!(is_tailscale_proxy_path("/opt/homebrew/sbin/tailscaled", 0));
    assert!(is_tailscale_proxy_path("/usr/local/bin/tailscaled", 0));

    assert!(!is_tailscale_proxy_path(
        "/opt/homebrew/sbin/tailscaled",
        501
    ));
    assert!(!is_tailscale_proxy_path("/tmp/../opt/tailscaled", 0));
    assert!(!is_tailscale_proxy_path("/usr/bin/curl", 0));
    assert!(!is_tailscale_proxy_path("/usr/bin/curl", 501));
    assert!(!is_tailscale_proxy_path(
        "/Library/SystemExtensions/../evil/io.tailscale.ipn.macsys.network-extension.systemextension/Contents/MacOS/io.tailscale.ipn.macsys.network-extension",
        0
    ));

    let mut buf = Vec::new();
    push_padded(&mut buf, &xinpgen(24));
    push_padded(&mut buf, &inpcb_rec(0x1000, at(50000), at(4817), INP_IPV4));
    push_padded(&mut buf, &socket_rec(0x2000, 0x1000, 0, 42, 0));
    buf.extend_from_slice(&xinpgen(24));

    assert_eq!(
        proxy_with(Ok(buf.clone()), at(50000), at(4817), 0, |pid| {
            assert_eq!(pid, 42);
            Some(macsys.into())
        }),
        (true, true)
    );
    assert_eq!(
        proxy_with(Ok(buf.clone()), at(50000), at(4817), 0, |_| {
            Some("/usr/bin/curl".into())
        }),
        (true, false)
    );
    assert_eq!(
        proxy_with(Ok(buf.clone()), at(50000), at(4817), 501, |_| {
            panic!("wrong uid must be rejected before path lookup")
        }),
        (true, false)
    );
    assert_eq!(
        proxy_with(Ok(buf), at(50000), at(4817), 0, |_| None),
        (false, false)
    );
    let v6: SocketAddr = "[::1]:50000".parse().unwrap();
    assert_eq!(
        proxy_with(Ok(Vec::new()), v6, at(4817), 0, |_| None),
        (true, false)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn live_macos_pcblist_attributes_our_socket_and_refuses_non_tailscale_binary() {
    use std::net::{TcpListener, TcpStream};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server_addr = listener.local_addr().unwrap();
    let client = TcpStream::connect(server_addr).unwrap();
    let (_accepted, peer_addr) = listener.accept().unwrap();

    let raw = sysctl_pcblist_n().unwrap();
    let my_uid = rustix::process::getuid().as_raw();
    let my_pid = std::process::id() as i32;
    assert_eq!(
        pcblist_owner(&raw, peer_addr, server_addr),
        Lookup::Owner(my_uid, my_pid)
    );
    assert!(proc_pidpath(my_pid).is_some());
    assert_eq!(proxy(peer_addr, server_addr, my_uid), (true, false));
    drop(client);
}
