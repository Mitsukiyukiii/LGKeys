use super::*;
use std::{cell::RefCell, rc::Rc};

#[derive(Debug, PartialEq)]
enum Call {
    Read,
    Set(u8),
    Model,
}
use Call::*;

#[derive(Clone, Default)]
struct Fake {
    calls: Rc<RefCell<Vec<Call>>>,
    level: u8,
    read_error: Option<Failure>,
    set_error: Option<Failure>,
}

impl Fake {
    fn expect(&self, calls: &[Call]) {
        assert_eq!(self.calls.borrow().as_slice(), calls);
    }
}

impl Tv for Fake {
    fn read(&mut self, _: Instant) -> Result<u8, Failure> {
        self.calls.borrow_mut().push(Read);
        self.read_error.map_or(Ok(self.level), Err)
    }

    fn set(&mut self, target: u8, _: Instant) -> Result<(), Failure> {
        self.calls.borrow_mut().push(Set(target));
        self.level = target;
        self.set_error.map_or(Ok(()), Err)
    }

    fn model(&mut self, _: Instant) -> Result<String, Failure> {
        self.calls.borrow_mut().push(Model);
        Ok("OLED42X1".into())
    }
}

#[derive(Default)]
struct Dial {
    tv: Fake,
    attempts: usize,
    offline: bool,
    conflict: bool,
}

impl Connector for Dial {
    type Session = Fake;
    fn connect(&mut self, _: Instant) -> Result<Option<Fake>, Failure> {
        self.attempts += 1;
        if self.conflict {
            return Err(Failure::Unavailable);
        }
        Ok((!self.offline).then(|| self.tv.clone()))
    }

    fn changed(&self) -> bool {
        self.conflict
    }
}

fn fixture() -> (Backend<Dial, Fake>, Instant) {
    (
        Backend::new(Dial::default(), Fake::default()),
        Instant::now() + Duration::from_secs(8),
    )
}

#[test]
fn one_session_serves_reads_writes_and_model() {
    let (mut b, end) = fixture();
    assert_eq!(b.read(end), Ok(0));
    assert_eq!(b.set(100, end), Ok(()));
    assert_eq!(b.model(end).unwrap(), "OLED42X1");
    assert_eq!(b.read(end), Ok(100));
    assert_eq!(b.dial.attempts, 1);
    b.dial.tv.expect(&[Read, Set(100), Model, Read]);
    b.cli.expect(&[]);
}

#[test]
fn unavailable_before_write_uses_cli_until_cooldown_ends() {
    let (mut b, end) = fixture();
    b.dial.offline = true;
    assert_eq!(b.set(25, end), Ok(()));
    b.dial.offline = false;
    assert_eq!(b.read(end), Ok(25));
    assert_eq!(b.dial.attempts, 1);
    b.retry_at = Instant::now();
    assert_eq!(b.read(end), Ok(0));
    assert_eq!(b.dial.attempts, 2);
    b.dial.tv.expect(&[Read]);
    b.cli.expect(&[Set(25), Read]);
}

#[test]
fn uncertain_write_is_verified_without_resending() {
    let (mut b, end) = fixture();
    b.dial.tv.set_error = Some(Failure::Timeout);
    b.cli.level = 37;
    assert_eq!(b.set(37, end), Ok(()));
    assert_eq!(b.read(end), Ok(37));
    b.dial.tv.expect(&[Set(37)]);
    b.cli.expect(&[Read]);
}

#[test]
fn failed_read_reports_the_fallback_error() {
    let (mut b, end) = fixture();
    b.dial.tv.read_error = Some(Failure::Timeout);
    b.cli.read_error = Some(Failure::Readback);
    assert_eq!(b.read(end), Err(Failure::Readback));
    b.dial.tv.expect(&[Read]);
    b.cli.expect(&[Read]);
}

#[test]
fn changed_identity_blocks_existing_session_and_cli() {
    let (mut b, end) = fixture();
    assert_eq!(b.read(end), Ok(0));
    b.dial.conflict = true;
    assert_eq!(b.set(25, end), Err(Failure::Unavailable));
    assert_eq!(b.read(end), Err(Failure::Unavailable));
    b.dial.tv.expect(&[Read]);
    b.cli.expect(&[]);
}

#[test]
fn invalid_and_expired_requests_never_connect() {
    let (mut b, end) = fixture();
    assert_eq!(b.set(101, end), Err(Failure::Range));
    assert_eq!(b.set(0, Instant::now()), Err(Failure::Timeout));
    assert_eq!(b.read(Instant::now()), Err(Failure::Timeout));
    assert_eq!(b.dial.attempts, 0);
    b.cli.expect(&[]);
}

#[test]
fn idle_socket_is_probed_before_choosing_the_write_route() {
    for stale in [false, true] {
        let (mut b, end) = fixture();
        b.dial.tv.read_error = stale.then_some(Failure::Unavailable);
        b.model(end).unwrap();
        b.last_used = Instant::now() - Duration::from_secs(31);
        assert_eq!(b.set(50, end), Ok(()));
        if stale {
            b.dial.tv.expect(&[Model, Read]);
            b.cli.expect(&[Set(50)]);
        } else {
            b.dial.tv.expect(&[Model, Read, Set(50)]);
            b.cli.expect(&[]);
        }
    }
}
