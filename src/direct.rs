//! WinHTTP owns TLS, the WebSocket upgrade, frame validation and ping replies.
//! All TV I/O is performed off the window thread.
use crate::{
    add::{Dial, Stop},
    backend::Tv,
    lan::Windows,
    recovery::{self, Direct},
    tvs::{Pairing, Tvs},
    webos::{Session, Wire},
    Failure,
};
use std::{
    collections::HashMap,
    ffi::c_void,
    net::Ipv4Addr,}s or die 1;
s{impl Dialer {.*?(?=struct Handle)}{impl Dialer {
    pub(crate) fn new(tvs: Tvs) -> Self {
        Self::with(tvs, Windows, WebOs::default())
    }
}

/// Connects to a paired TV.
#[derive(Default)]
pub(crate) struct WebOs {
    // Each pairing keeps the certificate it was first seen with in this process, at
    // whatever address.
    certificates: HashMap<String, Vec<u8>>,
}

impl WebOs {
    fn check_pin(&mut self, key: &str, cert: Vec<u8>) -> Result<(), Failure> {
        match self.certificates.get(key) {
            Some(pin) if *pin != cert => Err(Failure::Unavailable),
            Some(_) => Ok(()),
            None => {
                self.certificates.insert(key.to_owned(), cert);
                Ok(())
            }
        }
    }
}

impl Direct for WebOs {
    fn open(&mut self, device: &Pairing, deadline: Instant) -> Result<Box<dyn Tv>, Failure> {
        let (handshake, cert) = Socket::handshake(device.ip, deadline)?;
        self.check_pin(&device.key, cert)?;
        let socket = Socket::upgrade(handshake)?;
        Ok(Box::new(Session::register(socket, &device.key, deadline)?))
    }
}

/// Connects to a TV that is not paired yet.
pub(crate) struct Unpaired;

impl Dial for Unpaired {
    fn dial(&self, ip: Ipv4Addr, deadline: Instant) -> Result<(Box<dyn Wire>, Stop), Failure> {
        let (handshake, _) = Socket::handshake(ip, deadline)?;
        let socket = Socket::upgrade(handshake)?;
        let timer = socket.timer.clone().ok_or(Failure::Unavailable)?;
        let stop = move || {
            let _ = timer.send(Timer::Stop);
        };
        Ok((Box::new(socket), Box::new(stop)))
    }
}

}s or die 2;
s{timer: Option<Sender<Option<Instant>>>}{timer: Option<Sender<Timer>>} or die 3;
s{struct Handshake {}{enum Timer {
    Until(Instant),
    Idle,
    // Close now, whatever is still waiting.
    Stop,
    // The socket is going away.
    End,
}

struct Handshake {} or die 4;
s{fn handshake(device: &Pairing, deadline: Instant)}{fn handshake(ip: Ipv4Addr, deadline: Instant)} or die 5;
s{let name: Vec<_> = device
.*?.collect();}{let name: Vec<_> = ip.to_string().encode_utf16().chain(Some(0)).collect();}s or die 6;
s{// Limited to the private IPv4 + MAC matched above.}{// Limited to a private IPv4 address whose MAC was just checked.} or die 7;
s{let (timer, rx) = mpsc::channel::<Option<Instant>>();}{let (timer, rx) = mpsc::channel();} or die 8;
s{                while let Ok(next) = rx.recv() {.*?
                }
            })}{                // SAFETY: Drop joins this thread before releasing ws.
                // WebSocketClose cancels a pending blocking receive.
                let close = || unsafe {
                    WinHttpWebSocketClose(address as _, 1000, null(), 0);
                };
                while let Ok(next) = rx.recv() {
                    let mut due = match next {
                        Timer::Until(due) => due,
                        Timer::Idle => continue,
                        Timer::Stop => return close(),
                        Timer::End => return,
                    };
                    loop {
                        match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                            Ok(Timer::Until(new)) => due = new,
                            Ok(Timer::Idle) => break,
                            Ok(Timer::Stop) | Err(RecvTimeoutError::Timeout) => return close(),
                            Ok(Timer::End) | Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            })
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
        timer.send(Timer::Until(deadline)).map_err(|_| Failure::Timeout)?;
        let result = f();
        if timer.send(Timer::Idle).is_err() || Instant::now() >= deadline {
            Err(Failure::Timeout)
        } else {
            result
        }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // Whoever could stop this connection may still hold a sender.
        if let Some(timer) = self.timer.take() {
            let _ = timer.send(Timer::End);
        }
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
mod tests;
