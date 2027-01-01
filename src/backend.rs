//! A connection belongs to the request worker. Only reads are safe to replay.
use crate::{webos, Failure};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

pub(crate) trait Tv {
    fn read(&mut self, deadline: Instant) -> Result<u8, Failure>;
    fn set(&mut self, target: u8, deadline: Instant) -> Result<(), Failure>;
    fn model(&mut self, deadline: Instant) -> Result<String, Failure>;
    // The next call connects again. True when that is to another TV.
    fn disconnect(&mut self) -> bool {
        false
    }
    // False for a tool that connects again on every call.
    fn stays_open(&self) -> bool {
        true
    }
}

impl<W: webos::Wire> Tv for webos::Session<W> {
    fn read(&mut self, deadline: Instant) -> Result<u8, Failure> {
        self.read(deadline)
    }
    fn set(&mut self, target: u8, deadline: Instant) -> Result<(), Failure> {
        self.set(target, deadline)
    }
    fn model(&mut self, deadline: Instant) -> Result<String, Failure> {
        self.model(deadline)
    }
}

pub(crate) trait Connector {
    fn connect(&mut self, deadline: Instant) -> Result<Box<dyn Tv>, Failure>;
    // The saved details differ from the ones that were used to connect.
    fn changed(&self) -> bool {
        false
    }
    // Move to the TV chosen in the window. True when that is another one.
    fn switch(&mut self) -> bool {
        false
    }
}

pub(crate) struct Backend<D> {
    dial: D,
    session: Option<Box<dyn Tv>>,
    last_used: Instant,
}

fn limit(tv: &dyn Tv, deadline: Instant) -> Instant {
    if tv.stays_open() {
        deadline.min(Instant::now() + Duration::from_secs(3))
    } else {
        deadline
    }
}

impl<D: Connector> Backend<D> {
    pub(crate) fn new(dial: D) -> Self {
        Self {
            dial,
            session: None,
            last_used: Instant::now(),
        }
    }

    fn prepare(&mut self, deadline: Instant) -> Result<&mut dyn Tv, Failure> {
        let now = Instant::now();
        if now >= deadline {
            return Err(Failure::Timeout);
        }
        if self.dial.changed() {
            self.session = None;
        }
        if self.session.is_none() {
            let session = self
                .dial
                .connect(deadline.min(now + Duration::from_secs(6)))?;
            self.session = Some(session);
            self.last_used = Instant::now();
        }
        match &mut self.session {
            Some(session) => Ok(session.as_mut()),
            None => Err(Failure::Unavailable),
        }
    }

    fn attempt<T>(
        &mut self,
        deadline: Instant,
        op: &impl Fn(&mut dyn Tv, Instant) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let tv = self.prepare(deadline)?;
        let end = limit(tv, deadline);
        let result = op(tv, end);
        if result.is_ok() {
            self.last_used = Instant::now();
        } else {
            self.session = None;
        }
        result
    }

    fn query<T>(
        &mut self,
        deadline: Instant,
        op: impl Fn(&mut dyn Tv, Instant) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let reused = self.session.is_some() && !self.dial.changed();
        let first = self.attempt(deadline, &op);
        if first.is_ok() || !reused {
            return first;
        }
        // The open connection may have gone stale.
        self.attempt(deadline, &op)
    }
}

impl<D: Connector> Tv for Backend<D> {
    fn read(&mut self, deadline: Instant) -> Result<u8, Failure> {
        self.query(deadline, |tv, d| tv.read(d))
    }
    fn model(&mut self, deadline: Instant) -> Result<String, Failure> {
        self.query(deadline, |tv, d| tv.model(d))
    }
    fn disconnect(&mut self) -> bool {
        self.session = None;
        self.dial.switch()
    }
    fn set(&mut self, target: u8, deadline: Instant) -> Result<(), Failure> {
        if target > 100 {
            return Err(Failure::Range);
        }
        // A stale socket can accept a send locally. Check it before a write after idle.
        let idle = self.last_used.elapsed() >= Duration::from_secs(30);
        let tv = self.prepare(deadline)?;
        if idle && tv.stays_open() {
            let soon = deadline.min(Instant::now() + Duration::from_secs(2));
            if tv.read(soon).is_err() {
                self.session = None;
            }
        }
        let tv = self.prepare(deadline)?;
        if Instant::now() >= deadline {
            return Err(Failure::Timeout);
        }
        let end = limit(tv, deadline);
        match tv.set(target, end) {
            Ok(()) => {
                self.last_used = Instant::now();
                Ok(())
            }
            // The tool never ran.
            Err(e @ (Failure::Start | Failure::NoCompanion)) => Err(e),
            Err(_) => {
                // The change may already have taken effect. The caller reads it back
                // over a new connection, and never repeats an uncertain write. A
                // mismatch leaves Retry to the person.
                self.session = None;
                Ok(())
            }
        }
    }
}
