use super::*;
use std::{cell::RefCell, rc::Rc};

#[derive(Debug, PartialEq)]
enum Call {
    Connect,
    Read,
    Set(u8),
    Model,
}
use Call::*;

#[derive(Default)]
struct State {
    calls: Vec<Call>,
    level: u8,
    // Fails this many reads, then works again.
    bad_reads: usize,
    set_error: Option<Failure>,
    offline: bool,
    changed: bool,
    tool: bool,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<State>>);

impl Tv for Fake {
    fn read(&mut self, _: Instant) -> Result<u8, Failure> {
        let mut state = self.0.borrow_mut();
        state.calls.push(Read);
        if state.bad_reads > 0 {
            state.bad_reads -= 1;
            return Err(Failure::Timeout);
        }
        Ok(state.level)
    }
    fn set(&mut self, target: u8, _: Instant) -> Result<(), Failure> {
        let mut state = self.0.borrow_mut();
        state.calls.push(Set(target));
        state.level = target;
        state.set_error.map_or(Ok(()), Err)
    }
    fn model(&mut self, _: Instant) -> Result<String, Failure> {
        self.0.borrow_mut().calls.push(Model);
        Ok("OLED42X1".into())
    }
    fn stays_open(&self) -> bool {
        !self.0.borrow().tool
    }
}

impl Connector for Fake {
    fn connect(&mut self, _: Instant) -> Result<Box<dyn Tv>, Failure> {
        let mut state = self.0.borrow_mut();
        state.calls.push(Connect);
        if state.offline {
            return Err(Failure::Unavailable);
        }
        drop(state);
        Ok(Box::new(self.clone()))
    }
    fn changed(&self) -> bool {
        self.0.borrow().changed
    }
}

fn fixture() -> (Backend<Fake>, Fake, Instant) {
    let fake = Fake::default();
    let end = Instant::now() + Duration::from_secs(8);
    (Backend::new(fake.clone()), fake, end)
}

fn calls(fake: &Fake) -> Vec<Call> {
    std::mem::take(&mut fake.0.borrow_mut().calls)
}

#[test]
fn one_session_serves_reads_writes_and_model() {
    let (mut b, fake, end) = fixture();
    assert_eq!(b.read(end), Ok(0));
    assert_eq!(b.set(100, end), Ok(()));
    assert_eq!(b.model(end).unwrap(), "OLED42X1");
    assert_eq!(b.read(end), Ok(100));
    assert_eq!(calls(&fake), [Connect, Read, Set(100), Model, Read]);
}

#[test]
fn a_tv_that_is_off_gets_no_write_and_each_request_tries_again() {
    let (mut b, fake, end) = fixture();
    fake.0.borrow_mut().offline = true;
    assert_eq!(b.set(25, end), Err(Failure::Unavailable));
    assert_eq!(b.read(end), Err(Failure::Unavailable));
    assert_eq!(calls(&fake), [Connect, Connect]);
    fake.0.borrow_mut().offline = false;
    assert_eq!(b.read(end), Ok(0));
    assert_eq!(calls(&fake), [Connect, Read]);
}

#[test]
fn uncertain_write_is_read_back_over_a_new_connection_without_resending() {
    for error in [Failure::Timeout, Failure::Readback, Failure::Unavailable] {
        let (mut b, fake, end) = fixture();
        fake.0.borrow_mut().set_error = Some(error);
        assert_eq!(b.set(37, end), Ok(()));
        assert_eq!(b.read(end), Ok(37));
        assert_eq!(calls(&fake), [Connect, Set(37), Connect, Read]);
    }
}

#[test]
fn a_tool_that_never_ran_is_reported() {
    for error in [Failure::Start, Failure::NoCompanion] {
        let (mut b, fake, end) = fixture();
        fake.0.borrow_mut().tool = true;
        fake.0.borrow_mut().set_error = Some(error);
        assert_eq!(b.set(37, end), Err(error));
        assert_eq!(calls(&fake), [Connect, Set(37)]);
    }
}

#[test]
fn a_failed_read_connects_again_once() {
    let (mut b, fake, end) = fixture();
    b.read(end).unwrap();
    fake.0.borrow_mut().bad_reads = 1;
    assert_eq!(b.read(end), Ok(0));
    assert_eq!(calls(&fake), [Connect, Read, Read, Connect, Read]);
    fake.0.borrow_mut().bad_reads = 9;
    assert_eq!(b.read(end), Err(Failure::Timeout));
    assert_eq!(calls(&fake), [Read, Connect, Read]);
    // A new connection that fails at once is not worth another.
    assert_eq!(b.read(end), Err(Failure::Timeout));
    assert_eq!(calls(&fake), [Connect, Read]);
}

#[test]
fn changed_details_drop_the_open_connection() {
    let (mut b, fake, end) = fixture();
    assert_eq!(b.read(end), Ok(0));
    fake.0.borrow_mut().changed = true;
    fake.0.borrow_mut().offline = true;
    assert_eq!(b.set(25, end), Err(Failure::Unavailable));
    assert_eq!(b.read(end), Err(Failure::Unavailable));
    assert_eq!(calls(&fake), [Connect, Read, Connect, Connect]);
}

#[test]
fn invalid_and_expired_requests_never_connect() {
    let (mut b, fake, end) = fixture();
    assert_eq!(b.set(101, end), Err(Failure::Range));
    assert_eq!(b.set(0, Instant::now()), Err(Failure::Timeout));
    assert_eq!(b.read(Instant::now()), Err(Failure::Timeout));
    assert_eq!(calls(&fake), []);
}

#[test]
fn idle_socket_is_checked_before_a_write() {
    for (bad_reads, tool, expected) in [
        (0, false, vec![Connect, Model, Read, Set(50)]),
        (1, false, vec![Connect, Model, Read, Connect, Set(50)]),
        (0, true, vec![Connect, Model, Set(50)]),
    ] {
        let (mut b, fake, end) = fixture();
        fake.0.borrow_mut().tool = tool;
        b.model(end).unwrap();
        fake.0.borrow_mut().bad_reads = bad_reads;
        b.last_used = Instant::now() - Duration::from_secs(31);
        assert_eq!(b.set(50, end), Ok(()));
        assert_eq!(calls(&fake), expected);
    }
}
