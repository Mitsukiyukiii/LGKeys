//! WinHTTP owns TLS, the WebSocket upgrade, frame validation and ping replies.
//! All TV I/O is performed off the window thread.
use crate::{
    companion::Pairing,
    lan::Windows,
    recovery::{self, Direct},
    webos::{Session, Wire},
    Failure,
};
use std::{
    ffi::{c_void, OsString},
    net::{SocketAddr, TcpStream},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::Instant,
};
use windows_sys::{
    core::w,
    Win32::{
        Networking::WinHttp::*,
        Security::Cryptography::{CertFreeCertificateContext, CERT_CONTEXT},
        UI::Shell::{SHGetFolderPathW, CSIDL_COMMON_APPDATA},
    },
};

pub(crate) fn config_path() -> Option<PathBuf> {
    // Match LGTVcli's shared folder even when a launcher overrides ProgramData.
    let mut dir = [0u16; 260];
    // SAFETY: SHGetFolderPathW writes at most MAX_PATH UTF-16 code units.
    let result = unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_COMMON_APPDATA as i32,
            null_mut(),
            0,
            dir.as_mut_ptr(),
        )
    };
    let len = dir.iter().position(|c| *c == 0)?;
    if result != 0 || len == 0 {
        return None;
    }
    Some(
        PathBuf::from(OsString::from_wide(&dir[..len]))
            .join("LGTV Companion")
            .join("config.json"),
    )
}

pub(crate) type Companion = recovery::Companion<Windows, WebOs>;

impl Companion {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self::with(path, Windows, WebOs { certificate: None })
    }
}

pub(crate) struct WebOs {
    // Pin the paired TV's DER across all addresses for this process.
    certificate: Option<Vec<u8>>,
}

impl WebOs {
    fn check_pin(&self, cert: &[u8]) -> Result<(), Failure> {
        if self.certificate.as_ref().is_some_and(|pin| pin != cert) {
            return Err(Failure::Unavailable);
        }
        Ok(())
    }
}

impl Direct for WebOs {
    type Session = Session<Socket>;

    fn open(
        &mut self,
        device: &Pairing,
        deadline: Instant,
    ) -> Result<Option<Self::Session>, Failure> {
        let Ok((handshake, cert)) = Socket::handshake(device, deadline) else {
            return Ok(None);
        };
        self.check_pin(&cert)?;
        self.certificate = Some(cert);
        let Ok(socket) = Socket::upgrade(handshake) else {
            return Ok(None);
        };
        Ok(Session::register(socket, &device.key, deadline).ok())
    }

    fn check_peer(&self, device: &Pairing, deadline: Instant) -> Result<(), Failure> {
        // A CLI-only move still requires a fresh MAC and a live webOS port.
        // If we have seen its certificate, verify that too, without logging in.
        if self.certificate.is_some() {
            let (_handshake, cert) = Socket::handshake(device, deadline)?;
            return self.check_pin(&cert);
        }
        let timeout = deadline.saturating_duration_since(Instant::now());
        if timeout.is_zero() {
            return Err(Failure::Timeout);
        }
        TcpStream::connect_timeout(&SocketAddr::from((device.ip, 3001)), timeout)
            .map(drop)
            .map_err(|_| Failure::Unavailable)
    }
}

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: each successful WinHTTP handle is owned exactly once.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
impl Handle {
    fn new(ptr: *mut c_void) -> Result<Self, Failure> {
        if ptr.is_null() {
            Err(Failure::Unavailable)
        } else {
            Ok(Self(ptr))
        }
    }
    fn option(&self, option: u32, value: u32) -> Result<(), Failure> {
        // SAFETY: only DWORD-valued options are used here.
        check(unsafe { WinHttpSetOption(self.0, option, (&value as *const u32).cast(), 4) })
    }

    fn certificate(&self) -> Result<Vec<u8>, Failure> {
        let mut cert: *const CERT_CONTEXT = null();
        let mut size = std::mem::size_of_val(&cert) as u32;
        // SAFETY: WinHTTP duplicates the context for the caller. Copy its DER
        // while the context is live and release that reference before returning.
        unsafe {
            check(WinHttpQueryOption(
                self.0,
                WINHTTP_OPTION_SERVER_CERT_CONTEXT,
                (&mut cert as *mut *const CERT_CONTEXT).cast(),
                &mut size,
            ))?;
            let context = cert.as_ref().ok_or(Failure::Unavailable)?;
            let data = if context.pbCertEncoded.is_null() || context.cbCertEncoded == 0 {
                Err(Failure::Unavailable)
            } else {
                Ok(std::slice::from_raw_parts(
                    context.pbCertEncoded,
                    context.cbCertEncoded as usize,
                )
                .to_vec())
            };
            CertFreeCertificateContext(cert);
            data
        }
    }
}

fn check(success: i32) -> Result<(), Failure> {
    if success == 0 {
        Err(Failure::Unavailable)
    } else {
        Ok(())
    }
}

pub(crate) struct Socket {
    // Children must close before parents.
    ws: Handle,
    _connection: Handle,
    _session: Handle,
    timer: Option<Sender<Option<Instant>>>,
    watchdog: Option<JoinHandle<()>>,
}

struct Handshake {
    request: Handle,
    connection: Handle,
    session: Handle,
}

impl Socket {
    fn handshake(device: &Pairing, deadline: Instant) -> Result<(Handshake, Vec<u8>), Failure> {
        let name: Vec<_> = device
            .ip
            .to_string()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let timeout = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(1500) as i32;
        if timeout == 0 {
            return Err(Failure::Timeout);
        }
        // SAFETY: synchronous WinHTTP with live UTF-16 strings, no proxy,
        // redirects, request payload or callbacks. Each acquired handle is RAII.
        unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("LGKeys"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            ))?;
            check(WinHttpSetTimeouts(
                session.0, timeout, timeout, timeout, timeout,
            ))?;
            let connection = Handle::new(WinHttpConnect(session.0, name.as_ptr(), 3001, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                w!("/"),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            request.option(
                WINHTTP_OPTION_REDIRECT_POLICY,
                WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
            )?;
            request.option(WINHTTP_OPTION_CONNECT_RETRIES, 1)?;
            // Limited to the private IPv4 + MAC matched above. webOS uses a
            // local issuer and does not issue certificates for DHCP addresses.
            request.option(
                WINHTTP_OPTION_SECURITY_FLAGS,
                SECURITY_FLAG_IGNORE_UNKNOWN_CA | SECURITY_FLAG_IGNORE_CERT_CN_INVALID,
            )?;
            check(WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET,
                null(),
                0,
            ))?;
            check(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
            check(WinHttpReceiveResponse(request.0, null_mut()))?;
            let certificate = request.certificate()?;
            Ok((
                Handshake {
                    request,
                    connection,
                    session,
                },
                certificate,
            ))
        }
    }

    fn upgrade(handshake: Handshake) -> Result<Self, Failure> {
        let Handshake {
            request,
            connection,
            session,
        } = handshake;
        // SAFETY: the upgraded request and its parent handles remain live.
        let ws = Handle::new(unsafe { WinHttpWebSocketCompleteUpgrade(request.0, 0) })?;
        drop(request);
        ws.option(WINHTTP_OPTION_WEB_SOCKET_CLOSE_TIMEOUT, 250)?;
        let (timer, rx) = mpsc::channel::<Option<Instant>>();
        let address = ws.0 as usize;
        // WinHTTP request timeouts do not bound an upgraded socket's receive.
        // One sleeping watchdog per connection cancels a stuck receive.
        let watchdog = thread::Builder::new()
            .spawn(move || {
                while let Ok(next) = rx.recv() {
                    let Some(mut due) = next else {
                        continue;
                    };
                    loop {
                        match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                            Ok(Some(new)) => due = new,
                            Ok(None) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                            Err(RecvTimeoutError::Timeout) => {
                                // SAFETY: Drop joins this thread before releasing ws.
                                // WebSocketClose cancels a pending blocking receive.
                                unsafe {
                                    WinHttpWebSocketClose(address as _, 1000, null(), 0);
                                }
                                return;
                            }
                        }
                    }
                }
            })
            .map_err(|_| Failure::Unavailable)?;
        Ok(Self {
            ws,
            _connection: connection,
            _session: session,
            timer: Some(timer),
            watchdog: Some(watchdog),
        })
    }

    fn timed<T>(
        &self,
        deadline: Instant,
        f: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        if Instant::now() >= deadline {
            return Err(Failure::Timeout);
        }
        let timer = self.timer.as_ref().ok_or(Failure::Unavailable)?;
        timer.send(Some(deadline)).map_err(|_| Failure::Timeout)?;
        let result = f();
        if timer.send(None).is_err() || Instant::now() >= deadline {
            Err(Failure::Timeout)
        } else {
            result
        }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.timer.take();
        if let Some(watchdog) = self.watchdog.take() {
            let _ = watchdog.join();
        }
    }
}

impl Wire for Socket {
    fn send(&mut self, text: String, deadline: Instant) -> Result<(), Failure> {
        self.timed(deadline, || {
            // SAFETY: the UTF-8 message stays alive for this synchronous send.
            let rc = unsafe {
                WinHttpWebSocketSend(
                    self.ws.0,
                    WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
                    text.as_ptr().cast(),
                    text.len() as u32,
                )
            };
            if rc == 0 {
                Ok(())
            } else {
                Err(Failure::Unavailable)
            }
        })
    }
    fn receive(&mut self, deadline: Instant) -> Result<String, Failure> {
        self.timed(deadline, || {
            let mut data = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let (mut n, mut kind) = (0, 0);
                // SAFETY: all out pointers stay live through synchronous receive.
                let rc = unsafe {
                    WinHttpWebSocketReceive(
                        self.ws.0,
                        chunk.as_mut_ptr().cast(),
                        chunk.len() as u32,
                        &mut n,
                        &mut kind,
                    )
                };
                if rc != 0 {
                    return Err(Failure::Unavailable);
                }
                if data.len() + n as usize > 65536 {
                    return Err(Failure::Readback);
                }
                data.extend_from_slice(&chunk[..n as usize]);
                match kind {
                    WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE => {
                        return String::from_utf8(data).map_err(|_| Failure::Readback)
                    }
                    WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE => {}
                    _ => return Err(Failure::Unavailable),
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        backend::Connector,
        companion::{parse, Config},
        recovery::{Lan, Seen},
    };
    use std::{cell::Cell, net::Ipv4Addr, path::Path, rc::Rc, time::Duration};

    #[test]
    #[ignore = "requires a paired, powered-on Device1 on this LAN"]
    fn direct_read_only() {
        let mut connector = Companion::new(config_path().expect("Companion folder unavailable"));
        connector.read_only = true;
        let deadline = || Instant::now() + Duration::from_secs(5);
        let mut session = connector
            .connect(deadline())
            .expect("device identity conflict")
            .expect("direct session unavailable");
        session.read(deadline()).expect("initial read");
        session.model(deadline()).expect("model lookup");
        session.read(deadline()).expect("repeat read");
        assert!(!connector.changed());
    }

    // Reports when the search handed over an address, and which one.
    type Found = Rc<Cell<Option<(Instant, Ipv4Addr)>>>;
    struct Timed(WebOs, Found);
    impl Direct for Timed {
        type Session = Session<Socket>;
        fn open(
            &mut self,
            tv: &Pairing,
            deadline: Instant,
        ) -> Result<Option<Self::Session>, Failure> {
            self.1.set(Some((Instant::now(), tv.ip)));
            self.0.open(tv, deadline)
        }
        fn check_peer(&self, tv: &Pairing, deadline: Instant) -> Result<(), Failure> {
            self.0.check_peer(tv, deadline)
        }
    }

    // Can hide the neighbor table, so only the network search finds a move.
    struct Lookup {
        cached: bool,
    }
    impl Lan for Lookup {
        fn candidates(
            &self,
            saved: Ipv4Addr,
            macs: &[[u8; 6]],
            deadline: Instant,
        ) -> Result<Vec<Ipv4Addr>, Failure> {
            if self.cached {
                Windows.candidates(saved, macs, deadline)
            } else {
                Ok(Vec::new())
            }
        }
        fn probe(&self, ip: Ipv4Addr, reply: &Sender<Seen>) {
            Windows.probe(ip, reply);
        }
        fn search(&self, saved: Ipv4Addr, deadline: Instant, reply: &Sender<Seen>) {
            Windows.search(saved, deadline, reply);
        }
    }

    // Only reads from the TV. Each run starts from the same settings copy, and
    // a successful one corrects the address in that copy.
    fn recover(path: &Path, raw: &str, cached: bool) -> Result<(u128, u128), String> {
        std::fs::write(path, raw).map_err(|e| e.to_string())?;
        let found = Found::default();
        let direct = Timed(WebOs { certificate: None }, found.clone());
        let lan = Lookup { cached };
        let mut connector = recovery::Companion::with(path.to_owned(), lan, direct);
        let start = Instant::now();
        let session = connector.connect(start + Duration::from_secs(5));
        let total = start.elapsed().as_millis();
        let (at, ip) = found.get().ok_or("not found")?;
        let mut session = session
            .map_err(|e| format!("found, then {e:?}"))?
            .ok_or("found, but no direct session")?;
        session
            .read(Instant::now() + Duration::from_secs(3))
            .map_err(|e| format!("connected, but the read failed: {e:?}"))?;
        let saved = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        match parse(&saved) {
            Config::Paired(tv) if tv.ip == ip => Ok(((at - start).as_millis(), total)),
            _ => Err("connected, but the address was not saved".into()),
        }
    }

    #[test]
    #[ignore = "requires LGKEYS_TEST_CONFIG, a disposable Companion settings copy"]
    fn finds_the_tv_from_a_settings_copy() {
        let path = PathBuf::from(std::env::var_os("LGKEYS_TEST_CONFIG").expect("no copy"));
        let real = config_path().and_then(|p| p.canonicalize().ok());
        let copy = path.canonicalize().expect("no settings copy");
        assert!(Some(copy) != real, "never use the real file");
        let raw = std::fs::read_to_string(&path).expect("unreadable settings copy");
        let mut failed = 0;
        for cached in [true, false] {
            for _ in 0..5 {
                match recover(&path, &raw, cached) {
                    Ok((found, ready)) => {
                        println!("cached {cached}: found {found} ms, connected {ready} ms");
                    }
                    Err(why) => {
                        failed += 1;
                        println!("cached {cached}: FAILED, {why}");
                    }
                }
            }
        }
        assert_eq!(failed, 0);
    }
}
