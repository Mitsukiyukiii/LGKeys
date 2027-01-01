//! WinHTTP owns TLS, the WebSocket upgrade, frame validation and ping replies.
//! All TV I/O is performed off the window thread.
use crate::{
    companion::{Pairing, Source},
    lan::Windows,
    recovery::{self, Direct},
    webos::{Session, Wire},
    Failure,
};
use std::{
    ffi::c_void,
    net::{SocketAddr, TcpStream},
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
    },
};

pub(crate) type Dialer = recovery::Dialer<Windows, WebOs>;

impl Dialer {
    pub(crate) fn new(source: Source) -> Self {
        Self::with(source, Windows, WebOs { certificate: None })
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
        backend::{Connector, Tv},
        companion::Cli,
    };
    use std::time::Duration;

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    fn live() -> (Dialer, Cli) {
        let source = Source::standard().expect("Companion folder unavailable");
        let cli = source.cli();
        let mut connector = Dialer::new(source);
        connector.read_only = true;
        (connector, cli)
    }

    #[test]
    #[ignore = "requires a paired, powered-on Device1 on this LAN"]
    fn direct_read_only() {
        let (mut connector, _) = live();
        let mut session = connector
            .connect(deadline())
            .expect("device identity conflict")
            .expect("direct session unavailable");
        session.read(deadline()).expect("initial read");
        session.model(deadline()).expect("model lookup");
        session.read(deadline()).expect("repeat read");
        assert!(!connector.changed());
    }

    // Returns what the TV reports once it matches, or its last answer.
    fn settle(tv: &mut dyn Tv, want: u8) -> u8 {
        let mut level = tv.read(deadline()).expect("readback");
        for _ in 0..8 {
            if level == want {
                break;
            }
            thread::sleep(Duration::from_millis(250));
            level = tv.read(deadline()).expect("readback");
        }
        level
    }

    #[test]
    #[ignore = "changes the OLED brightness of a paired, powered-on Device1, then restores it"]
    fn brightness_round_trip() {
        let (mut connector, mut cli) = live();
        let mut tv = connector
            .connect(deadline())
            .expect("device identity conflict")
            .expect("direct session unavailable");
        let original = tv.read(deadline()).expect("initial read");
        println!("original {original}");
        // Something else may be using the TV, so start only from a steady level.
        for _ in 0..3 {
            thread::sleep(Duration::from_secs(2));
            assert_eq!(tv.read(deadline()), Ok(original), "the level is moving");
        }
        let step = |by: u8| if original <= 90 { original + by } else { original - by };
        let mut last = original;
        for (target, by_cli) in [(step(3), false), (step(6), false), (step(1), true)] {
            let before = tv.read(deadline()).expect("read before a change");
            assert_eq!(before, last, "changed by something else, left alone");
            let sent = if by_cli {
                cli.set(target, deadline())
            } else {
                Tv::set(&mut tv, target, deadline())
            };
            let level = settle(&mut tv, target);
            let route = if by_cli { "LGTVcli" } else { "direct" };
            println!("set {target} by {route}: {sent:?}, TV reports {level}");
            if level != target {
                println!("stopping early");
                last = level;
                break;
            }
            last = target;
        }
        let before = tv.read(deadline()).expect("read before restoring");
        assert_eq!(before, last, "changed by something else, left alone");
        Tv::set(&mut tv, original, deadline()).expect("restore");
        let direct = settle(&mut tv, original);
        let fallback = cli.read(deadline());
        println!("restored: TV reports {direct} directly and {fallback:?} through LGTVcli");
        assert_eq!((direct, fallback), (original, Ok(original)));
        assert_ne!(last, original, "no change reached the TV");
    }
}
