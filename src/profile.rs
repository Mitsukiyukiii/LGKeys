// Opt-in, one drag, memory only. No coordinates, device identifiers, or log files.
use std::time::Duration;

#[derive(Default)]
pub struct Capture {
    pub armed: bool,
    active: Option<Drag>,
}

#[derive(Default)]
struct Drag {
    start: Option<std::time::Instant>,
    last_move: Option<Duration>,
    gaps: Vec<Duration>,
    paints: Vec<Duration>,
    handlers: Vec<Duration>,
}

fn stats(values: &mut [Duration]) -> String {
    if values.is_empty() {
        return "no samples".into();
    }
    values.sort_unstable();
    let percentile = |p: usize| values[(p * values.len()).div_ceil(100) - 1].as_secs_f64() * 1000.;
    format!(
        "{} samples    median {:.2}    p95 {:.2}    max {:.2} ms",
        values.len(),
        percentile(50),
        percentile(95),
        percentile(100)
    )
}

impl Capture {
    pub fn begin(&mut self) {
        if self.armed {
            self.active = Some(Drag {
                start: Some(std::time::Instant::now()),
                ..Drag::default()
            });
            self.armed = false;
        }
    }
    pub fn active(&self) -> bool {
        self.active.is_some()
    }
    pub fn moved(&mut self) {
        if let Some(d) = self.active.as_mut() {
            let now = d.start.unwrap().elapsed();
            if let Some(prev) = d.last_move.replace(now) {
                d.gaps.push(now - prev);
            }
        }
    }
    pub fn sample(&mut self, paint: bool, elapsed: Duration) {
        if let Some(d) = self.active.as_mut() {
            d.handlers.push(elapsed);
            if paint {
                d.paints.push(elapsed);
            }
        }
    }
    pub fn end(&mut self) -> Option<String> {
        let mut d = self.active.take()?;
        let elapsed = d.start.unwrap().elapsed().as_secs_f64();
        Some(format!("LGKeys {}    ·    {:.2} s drag\n\nWindow move intervals\n{}\n\nWindow procedure time (nested calls can overlap)\n{}\n\nPanel paint time\n{}\n\nThese are app timings. Pauses in movement count as gaps. Display frames and remote transport are not measured.\n\nPress Ctrl+C to copy this report.",env!("CARGO_PKG_VERSION"),elapsed,stats(&mut d.gaps),stats(&mut d.handlers),stats(&mut d.paints)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opt_in_and_single_use() {
        let mut capture = Capture::default();
        capture.begin();
        assert!(!capture.active());
        capture.armed = true;
        capture.begin();
        capture.moved();
        capture.moved();
        capture.sample(true, Duration::from_micros(1250));
        let report = capture.end().unwrap();
        assert!(report.contains("1.25"));
        capture.begin();
        assert!(!capture.active());
        assert!(capture.end().is_none());
    }
}
