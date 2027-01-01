//! A connection belongs to the request worker. Only reads are safe to replay.
use crate::{parse_model, read, run_cli, webos, Action, Failure};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

pub(crate) trait Tv {
    fn read(&mut self, deadline: Instant) -> Result<u8, Failure>;
    fn set(&mut self, target: u8, deadline: Instant) -> Result<(), Failure>;
    fn model(&mut self, deadline: Instant) -> Result<String, Failure>;
    // The next call connects again.
    fn disconnect(&mut self) {}
}

pub(crate) struct Cli<'a>(pub &'a Path);

impl Tv for Cli<'_> {
    fn read(&mut self, deadline: Instant) -> Result<u8, Failure> {
        read(self.0, deadline)
    }
    fn set(&mut self, target: u8, deadline: Instant) -> Result<(), Failure> {
        run_cli(self.0, Action::Set(target), deadline).map(drop)
    }
    fn model(&mut self, deadline: Instant) -> Result<String, Failure> {
        parse_model(&run_cli(self.0, Action::Model, deadline)?).ok_or(Failure::Readback)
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
    type Session: Tv;
    // None allows CLI fallback. An identity conflict must stop both routes.
    fn connect(&mut self, deadline: Instant) -> Result<Option<Self::Session>, Failure>;
    // Called even during cooldown and after an in-flight socket failure.
    fn before_cli(&mut self, _deadline: Instant) -> Result<(), Failure> {
        Ok(())
    }
    fn changed(&self) -> bool {
        false
    }
}

pub(crate) struct Backend<D: Connector, C> {
    dial: D,
    direct: Option<D::Session>,
    cli: C,
    retry_at: Instant,
    last_used: Instant,
}

impl<D: Connector, C: Tv> Backend<D, C> {
    pub(crate) fn new(dial: D, cli: C) -> Self {
        let now = Instant::now();
        Self {
            dial,
            direct: None,
            cli,
            retry_at: now,
            last_used: now,
        }
    }

    fn fallback(&mut self) {
        self.direct = None;
        self.retry_at = Instant::now() + Duration::from_secs(15);
    }

    fn prepare(&mut self, deadline: Instant) -> Result<(), Failure> {
        let now = Instant::now();
        if now >= deadline {
            return Err(Failure::Timeout);
        }
        if self.dial.changed() {
            self.direct = None;
            self.retry_at = now;
        }
        if self.direct.is_none() && now >= self.retry_at {
            self.direct = self
                .dial
                .connect(deadline.min(now + Duration::from_secs(5)))?;
            if self.direct.is_none() {
                self.fallback();
            }
            self.last_used = Instant::now();
        }
        Ok(())
    }

    fn query<T>(
        &mut self,
        deadline: Instant,
        op: impl Fn(&mut dyn Tv, Instant) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.prepare(deadline)?;
        if let Some(session) = &mut self.direct {
            let limit = deadline.min(Instant::now() + Duration::from_secs(3));
            if let Ok(value) = op(session, limit) {
                self.last_used = Instant::now();
                return Ok(value);
            }
            self.fallback();
        }
        self.dial.before_cli(deadline)?;
        op(&mut self.cli, deadline)
    }
}

impl<D: Connector, C: Tv> Tv for Backend<D, C> {
    fn read(&mut self, deadline: Instant) -> Result<u8, Failure> {
        self.query(deadline, |tv, d| tv.read(d))
    }
    fn model(&mut self, deadline: Instant) -> Result<String, Failure> {
        self.query(deadline, |tv, d| tv.model(d))
    }
    fn disconnect(&mut self) {
        self.direct = None;
        self.retry_at = Instant::now();
    }
    fn set(&mut self, target: u8, deadline: Instant) -> Result<(), Failure> {
        if target > 100 {
            return Err(Failure::Range);
        }
        self.prepare(deadline)?;
        // A stale socket can accept a send locally. Check it before a write after idle.
        if self.last_used.elapsed() >= Duration::from_secs(30) {
            if let Some(session) = &mut self.direct {
                if session
                    .read(deadline.min(Instant::now() + Duration::from_secs(2)))
                    .is_err()
                {
                    self.fallback();
                }
            }
        }
        let Some(session) = &mut self.direct else {
            self.dial.before_cli(deadline)?;
            return self.cli.set(target, deadline);
        };
        if Instant::now() >= deadline {
            return Err(Failure::Timeout);
        }
        let result = session.set(
            target,
            deadline.min(Instant::now() + Duration::from_secs(3)),
        );
        if result.is_err() {
            // The alert may already have taken effect. Enter verification via CLI,
            // never repeat an uncertain write. A mismatch leaves Retry to the user.
            self.fallback();
        } else {
            self.last_used = Instant::now();
        }
        Ok(())
    }
}
