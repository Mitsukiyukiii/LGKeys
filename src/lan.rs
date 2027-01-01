//! TV lookup on the local IPv4 networks. SSDP can warm the neighbor
//! cache, but only a fresh ARP lookup can confirm a candidate.
use crate::{
    recovery::{webos_reply, Lan, Seen},
    tvs::Mac,
    Failure,
};
use std::{
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    os::windows::io::AsRawSocket,
    ptr::{null, null_mut},
    sync::{mpsc::Sender, Mutex},
    thread,
    time::{Duration, Instant},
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

// Connected, and Ethernet or Wi-Fi.
unsafe fn usable(index: u32) -> bool {
    let mut adapter = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    GetIfEntry2(&mut adapter) == 0
        && adapter.OperStatus == IfOperStatusUp
        && matches!(adapter.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
}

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

    // Every connected Ethernet or Wi-Fi network, whichever one the TV is on.
    fn all() -> Vec<Self> {
        let mut table = null_mut();
        let mut links = Vec::new();
        // SAFETY: IP Helper allocates a contiguous table of NumEntries rows. Only
        // copied values escape, and the allocation is released once.
        unsafe {
            if GetUnicastIpAddressTable(AF_INET, &mut table) != 0 || table.is_null() {
                return links;
            }
            let rows = std::slice::from_raw_parts(
                (&raw const (*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>(),
                (*table).NumEntries as usize,
            );
            for row in rows {
                let (index, prefix) = (row.InterfaceIndex, row.OnLinkPrefixLength);
                let Some(source) = ipv4(&row.Address) else {
                    continue;
                };
                if source.is_private() && (8..=30).contains(&prefix) && usable(index) {
                    links.push(Self {
                        index,
                        source,
                        mask: u32::MAX << (32 - prefix),
                    });
                }
            }
            FreeMibTable(table.cast());
        }
        links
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
            if !usable(index) {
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

// Multicast is unacknowledged on Wi-Fi, so ask twice. The TV may still have our
// address cached and never send an ARP request itself. Treat only the packet
// source as a hint, never a URL.
fn discover(link: &Link, deadline: Instant, reply: &Sender<Seen>) -> Option<()> {
    const SSDP: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 1900);
    const SEARCH: &[u8] = b"M-SEARCH * HTTP/1.1\r\n\
        HOST: 239.255.255.250:1900\r\n\
        MAN: \"ssdp:discover\"\r\n\
        MX: 1\r\n\
        ST: urn:lge-com:service:webos-second-screen:1\r\n\r\n";
    let socket = UdpSocket::bind((link.source, 0)).ok()?;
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
    if rc != 0 {
        return None;
    }
    socket.set_multicast_ttl_v4(1).ok()?;
    socket.send_to(SEARCH, SSDP).ok()?;
    let mut again = Some(Instant::now() + Duration::from_millis(400));
    let mut hints = Vec::new();
    let mut buf = [0; 2048];
    for _ in 0..32 {
        let now = Instant::now();
        if again.is_some_and(|at| now >= at) {
            again = None;
            let _ = socket.send_to(SEARCH, SSDP);
        }
        let wait = again.unwrap_or(deadline).min(deadline);
        // A zero timeout is an error, and Windows rounds down to milliseconds.
        let wait = wait
            .saturating_duration_since(now)
            .max(Duration::from_millis(1));
        if now >= deadline {
            break;
        }
        socket.set_read_timeout(Some(wait)).ok()?;
        let (len, ip) = match socket.recv_from(&mut buf) {
            Ok((len, SocketAddr::V4(peer))) => (len, *peer.ip()),
            Err(e) if !matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => break,
            _ => continue,
        };
        if !link.contains(ip) || hints.contains(&ip) || Link::for_peer(ip).is_none() {
            continue;
        }
        if let Some(name) = webos_reply(&buf[..len]) {
            hints.push(ip);
            // The caller stops listening once it has verified an address.
            reply.send(Seen::Hint(ip, name)).ok()?;
        }
    }
    Some(())
}

// A resolve can outlive its caller. Share one that is still running instead of
// starting another, and bound how many a run of dead leases can occupy.
type Waiting = Vec<(Ipv4Addr, Vec<Sender<Seen>>)>;
static ACTIVE: Mutex<Waiting> = Mutex::new(Vec::new());

fn finish(ip: Ipv4Addr, mac: Option<Mac>) {
    let Ok(mut active) = ACTIVE.lock() else {
        return;
    };
    if let Some(i) = active.iter().position(|(a, _)| *a == ip) {
        for waiter in active.swap_remove(i).1 {
            let _ = waiter.send(Seen::Mac(ip, mac));
        }
    }
}

impl Lan for Windows {
    fn search(&self, deadline: Instant, reply: &Sender<Seen>) {
        let tx = reply.clone();
        let started = thread::Builder::new().spawn(move || {
            let links = Link::all();
            thread::scope(|scope| {
                for link in &links {
                    let tx = tx.clone();
                    let _ = thread::Builder::new()
                        .spawn_scoped(scope, move || discover(link, deadline, &tx));
                }
            });
            let _ = tx.send(Seen::Searched);
        });
        if started.is_err() {
            let _ = reply.send(Seen::Searched);
        }
    }

    fn candidates(&self, macs: &[Mac], deadline: Instant) -> Result<Vec<Ipv4Addr>, Failure> {
        if Instant::now() >= deadline {
            return Err(Failure::Timeout);
        }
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
            if row.PhysicalAddressLength != 6
                || ![NlnsReachable, NlnsStale, NlnsDelay, NlnsProbe].contains(&row.State)
                || !macs.iter().any(|mac| mac[..] == row.PhysicalAddress[..6])
            {
                continue;
            }
            // Only an address on a connected network can be checked.
            ips.extend(ipv4(&row.Address).filter(|ip| Link::for_peer(*ip).is_some()));
        }
        // SAFETY: all borrows of this successful GetIpNetTable2 result ended.
        unsafe { FreeMibTable(table.cast()) };
        Ok(ips)
    }

    fn probe(&self, ip: Ipv4Addr, reply: &Sender<Seen>) {
        let unknown = || {
            let _ = reply.send(Seen::Mac(ip, None));
        };
        let Some(link) = Link::for_peer(ip) else {
            return unknown();
        };
        {
            let Ok(mut active) = ACTIVE.lock() else {
                return unknown();
            };
            if let Some((_, waiters)) = active.iter_mut().find(|(a, _)| *a == ip) {
                waiters.push(reply.clone());
                return;
            }
            if active.len() >= 8 {
                return unknown();
            }
            active.push((ip, vec![reply.clone()]));
        }
        let started = thread::Builder::new().spawn(move || {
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
            finish(ip, mac);
        });
        if started.is_err() {
            finish(ip, None);
        }
    }
}
