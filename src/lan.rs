//! Paired TV lookup on the local IPv4 link. SSDP can warm the neighbor
//! cache, but only a fresh ARP lookup can confirm a candidate.
use crate::{recovery::Lan, Failure};
use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    os::windows::io::AsRawSocket,
    ptr::{null, null_mut},
    sync::{mpsc, Mutex},
    thread,
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::ERROR_NOT_FOUND,
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Networking::WinSock::{
        setsockopt, NlnsDelay, NlnsProbe, NlnsReachable, NlnsStale, AF_INET, IPPROTO_IP,
        IP_MULTICAST_IF, SOCKADDR_IN, SOCKADDR_INET,
    },
};

pub(crate) struct Windows;

fn address(ip: Ipv4Addr) -> SOCKADDR_INET {
    let mut addr = SOCKADDR_IN {
        sin_family: AF_INET,
        ..Default::default()
    };
    addr.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());
    SOCKADDR_INET { Ipv4: addr }
}

fn ipv4(addr: &SOCKADDR_INET) -> Option<Ipv4Addr> {
    // SAFETY: the family is the common leading field of this Winsock union.
    unsafe {
        (addr.si_family == AF_INET)
            .then(|| Ipv4Addr::from(addr.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()))
    }
}

#[derive(PartialEq)]
struct Link {
    index: u32,
    source: Ipv4Addr,
    mask: u32,
}

impl Link {
    fn contains(&self, ip: Ipv4Addr) -> bool {
        let network = u32::from(self.source) & self.mask;
        let ip_bits = u32::from(ip);
        ip.is_private()
            && ip != self.source
            && ip_bits & self.mask == network
            && ip_bits != network
            && ip_bits != (network | !self.mask)
    }

    fn for_peer(ip: Ipv4Addr) -> Option<Self> {
        let mut index = 0;
        let mut route = MIB_IPFORWARD_ROW2::default();
        let mut src = SOCKADDR_INET::default();
        // SAFETY: IP Helper fills caller-owned rows synchronously. Select the
        // same best interface an unbound WinHTTP connection would use.
        unsafe {
            if !ip.is_private()
                || GetBestInterface(u32::from_ne_bytes(ip.octets()), &mut index) != 0
                || GetBestRoute2(null(), index, null(), &address(ip), 0, &mut route, &mut src) != 0
                || route.Loopback
                || ipv4(&route.NextHop)? != Ipv4Addr::UNSPECIFIED
            {
                return None;
            }
            let mut adapter = MIB_IF_ROW2 {
                InterfaceIndex: index,
                ..Default::default()
            };
            if GetIfEntry2(&mut adapter) != 0
                || adapter.OperStatus != IfOperStatusUp
                || !matches!(adapter.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
            {
                return None;
            }
        }
        let prefix = route.DestinationPrefix.PrefixLength;
        if !(8..=30).contains(&prefix) {
            return None;
        }
        let link = Self {
            index,
            source: ipv4(&src)?,
            mask: u32::MAX << (32 - prefix),
        };
        link.contains(ip).then_some(link)
    }
}

impl Lan for Windows {
    fn refresh(&self, saved: Ipv4Addr, deadline: Instant) -> Vec<Ipv4Addr> {
        const SSDP: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 1900);
        const SEARCH: &[u8] = b"M-SEARCH * HTTP/1.1\r\n\
            HOST: 239.255.255.250:1900\r\n\
            MAN: \"ssdp:discover\"\r\n\
            MX: 1\r\n\
            ST: urn:lge-com:service:webos-second-screen:1\r\n\r\n";
        let Some(link) = Link::for_peer(saved) else {
            return Vec::new();
        };
        let Ok(socket) = UdpSocket::bind((link.source, 0)) else {
            return Vec::new();
        };
        // SAFETY: the Winsock socket and four network-order source octets
        // remain live for the call. Pin multicast to the same LAN as unicast.
        let rc = unsafe {
            setsockopt(
                socket.as_raw_socket() as _,
                IPPROTO_IP,
                IP_MULTICAST_IF,
                link.source.octets().as_ptr(),
                4,
            )
        };
        if rc != 0
            || socket.set_multicast_ttl_v4(1).is_err()
            || Instant::now() >= deadline
            || socket.send_to(SEARCH, SSDP).is_err()
        {
            return Vec::new();
        }
        // The TV may still have our address cached and never send an ARP
        // request itself. Treat only the packet source as a hint, never a URL.
        let mut hints = Vec::new();
        let mut buf = [0; 2048];
        for _ in 0..16 {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() || socket.set_read_timeout(Some(remaining)).is_err() {
                break;
            }
            let Ok((len, SocketAddr::V4(peer))) = socket.recv_from(&mut buf) else {
                break;
            };
            let ip = *peer.ip();
            if link.contains(ip)
                && !hints.contains(&ip)
                && crate::recovery::webos_reply(&buf[..len])
                && Link::for_peer(ip).as_ref() == Some(&link)
            {
                hints.push(ip);
            }
        }
        hints
    }

    fn candidates(
        &self,
        saved: Ipv4Addr,
        macs: &[[u8; 6]],
        deadline: Instant,
    ) -> Result<Vec<Ipv4Addr>, Failure> {
        if Instant::now() >= deadline {
            return Err(Failure::Timeout);
        }
        let link = Link::for_peer(saved).ok_or(Failure::Unavailable)?;
        let mut table = null_mut();
        // SAFETY: IP Helper allocates a contiguous table of NumEntries rows.
        // Only copied IPv4 addresses escape; the allocation is released once.
        let rows = unsafe {
            match GetIpNetTable2(AF_INET, &mut table) {
                ERROR_NOT_FOUND => return Ok(Vec::new()),
                0 if !table.is_null() => std::slice::from_raw_parts(
                    (&raw const (*table).Table).cast::<MIB_IPNET_ROW2>(),
                    (*table).NumEntries as usize,
                ),
                _ => return Err(Failure::Unavailable),
            }
        };
        let mut ips = Vec::new();
        for row in rows {
            if row.InterfaceIndex != link.index
                || row.PhysicalAddressLength != 6
                || ![NlnsReachable, NlnsStale, NlnsDelay, NlnsProbe].contains(&row.State)
                || !macs.iter().any(|mac| mac[..] == row.PhysicalAddress[..6])
            {
                continue;
            }
            if let Some(ip) = ipv4(&row.Address) {
                if link.contains(ip) && Link::for_peer(ip).as_ref() == Some(&link) {
                    ips.push(ip);
                }
            }
        }
        // SAFETY: all borrows of this successful GetIpNetTable2 result ended.
        unsafe { FreeMibTable(table.cast()) };
        Ok(ips)
    }

    fn mac(&self, ip: Ipv4Addr, deadline: Instant) -> Result<Option<[u8; 6]>, Failure> {
        if Instant::now() >= deadline {
            return Err(Failure::Timeout);
        }
        let link = Link::for_peer(ip).ok_or(Failure::Unavailable)?;
        // A timed-out Windows call may still be running. Never occupy all
        // slots by retrying one dead lease during CLI verification.
        static ACTIVE: Mutex<Vec<Ipv4Addr>> = Mutex::new(Vec::new());
        struct Slot(Ipv4Addr);
        impl Drop for Slot {
            fn drop(&mut self) {
                if let Ok(mut active) = ACTIVE.lock() {
                    active.retain(|ip| *ip != self.0);
                }
            }
        }
        {
            let mut active = ACTIVE.lock().map_err(|_| Failure::Unavailable)?;
            if active.len() >= 4 || active.contains(&ip) {
                return Err(Failure::Timeout);
            }
            active.push(ip);
        }
        let slot = Slot(ip);
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .spawn(move || {
                let mut row = MIB_IPNET_ROW2 {
                    Address: address(ip),
                    InterfaceIndex: link.index,
                    ..Default::default()
                };
                // SAFETY: both rows live through the synchronous call. This
                // refreshes the given neighbor instead of trusting stale data.
                let rc = unsafe { ResolveIpNetEntry2(&mut row, &address(link.source)) };
                let mac = (rc == 0 && row.PhysicalAddressLength == 6)
                    .then(|| row.PhysicalAddress[..6].try_into().unwrap());
                drop(slot);
                let _ = tx.send(mac);
            })
            .map_err(|_| Failure::Unavailable)?;
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| Failure::Timeout)
    }
}
