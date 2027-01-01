use super::*;
use std::sync::mpsc;
#[test]
fn all_us_keys_map_to_the_requested_levels() {
    for (slot, (vk, target)) in [
        (192, 0),
        (49, 10),
        (50, 20),
        (51, 30),
        (52, 40),
        (53, 50),
        (54, 60),
        (55, 70),
        (56, 80),
        (57, 90),
        (48, 100),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!((KEYS[slot], value(slot)), (vk, target));
    }
    assert_eq!(KEYS.len(), 11);
}

#[test]
fn accept_only_valid_readback() {
    for v in 0..=100 {
        assert_eq!(parse_level(&format!(" \"{v}\"\r\n")), Some(v));
        assert_eq!(parse_level(&v.to_string()), Some(v));
    }
    for bad in [
        "",
        "-5",
        "101",
        "\"25",
        "25.0",
        "null",
        "401",
        r#"{"Device1":{"info":"Cannot relay luna response."}}"#,
    ] {
        assert_eq!(parse_level(bad), None);
    }
}

#[cfg(unix)]
fn tool(exe: &std::path::Path) -> companion::Cli {
    companion::Cli {
        exe: exe.to_owned(),
        device: "Device1".into(),
    }
}

#[cfg(unix)]
#[test]
fn mock_cli_round_trip_and_mismatch() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!(
        "LGKeys-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("LGTVcli mock");
    fs::write(&exe,r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ "$1" = "-backlight" ] && [ "$#" -eq 3 ] && [ "$3" = Device1 ]; then
    echo "$2" >> writes
    echo "$2" > level
    echo '{"Device1":{"info":"Cannot relay luna response."}}'
elif [ "$#" -eq 6 ] && [ "$1" = "-ok" ] && [ "$2" = "backlight" ] && [ "$3" = "-get_system_settings" ] && [ "$4" = "picture" ] && [ "$5" = '["backlight"]' ] && [ "$6" = Device1 ]; then
    echo read >> reads
    printf '"%s"\r\n' "$(cat level)"
else
    exit 10
fi
"#).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.join("level"), "10").unwrap();
    let run = |requests: Vec<Request>| {
        let (tx, rx) = mpsc::channel();
        for r in requests {
            tx.send(r).unwrap();
        }
        drop(tx);
        let got = std::cell::Cell::new(None);
        worker(tool(&exe), rx, |event| {
            if let Event::Done(id, r) = event {
                got.set(Some((id, r)));
            }
        });
        got.get().unwrap()
    };
    assert_eq!(run(vec![Request::new(0, None)]), (0, Ok(10)));
    assert!(!dir.join("writes").exists());
    for v in (0..KEYS.len())
        .map(value)
        .chain([25, 75])
        .chain([37, 1, 99])
    {
        assert_eq!(run(vec![Request::new(1, Some(v))]), (1, Ok(v)));
    }
    assert_eq!(
        run(vec![Request::new(1, Some(101))]),
        (1, Err(Failure::Range))
    );
    fs::write(dir.join("writes"), "").unwrap();
    let mut burst: Vec<_> = (10..=37).map(|i| Request::new(i, Some(i as u8))).collect();
    burst.push(Request::new(38, None));
    assert_eq!(run(burst), (38, Ok(37)));
    assert_eq!(fs::read_to_string(dir.join("writes")).unwrap(), "37\n");

    // An obsolete verification gives way to the next target, including during backoff.
    fs::write(dir.join("reads"), "").unwrap();
    let (tx, rx) = mpsc::channel();
    let (out, events) = mpsc::channel();
    let cli = tool(&exe);
    let handle = thread::spawn(move || worker(cli, rx, |e| out.send(e).unwrap()));
    tx.send(Request::new(1, Some(40))).unwrap();
    assert!(matches!(events.recv().unwrap(), Event::Checking(1)));
    tx.send(Request::new(2, Some(50))).unwrap();
    assert!(matches!(events.recv().unwrap(), Event::Checking(2)));
    assert!(matches!(events.recv().unwrap(), Event::Done(2, Ok(50))));
    drop(tx);
    handle.join().unwrap();
    assert_eq!(fs::read_to_string(dir.join("reads")).unwrap(), "read\n");

    fs::write(dir.join("level"), "invalid").unwrap();
    assert_eq!(
        run(vec![Request::new(3, None)]),
        (3, Err(Failure::Readback))
    );
    let mut expired = Request::new(4, Some(100));
    expired.at -= BUDGET;
    assert_eq!(run(vec![expired]), (4, Err(Failure::Timeout)));
    assert_eq!(fs::read_to_string(dir.join("level")).unwrap(), "invalid");
    fs::write(&exe, "#!/bin/sh\nexec sleep 3\n").unwrap();
    let t = Instant::now();
    assert_eq!(
        backend::Tv::read(&mut tool(&exe), t + Duration::from_millis(80)),
        Err(Failure::Timeout)
    );
    assert!(t.elapsed() < Duration::from_secs(2));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn keep_last_confirmation_until_new_readback() {
    let mut panel = Panel::new();
    let first = panel.request(None);
    panel.finish(first.revision, Ok(10));
    panel.preview(37);
    assert_eq!(panel.level(), Some(37));
    assert_eq!(panel.confirmed, Some(10));
    let r = panel.request(Some(37));
    assert_eq!(panel.confirmed, Some(10));
    assert_eq!(panel.status, Status::Applying);
    panel.finish(r.revision, Err(Failure::Timeout));
    assert!(panel.status.retry());
    assert_eq!(panel.confirmed, Some(10));
    let retry = panel.request(panel.requested);
    assert_eq!(retry.target, Some(37));
    assert!(!panel.finish(r.revision, Ok(0)));
    panel.finish(retry.revision, Ok(37));
    assert_eq!(panel.confirmed, Some(37));
    assert_eq!(panel.requested, None);
    assert_eq!(panel.status, Status::Ready);
}

#[test]
fn mismatch_and_failed_read_do_not_erase_the_last_tv_level() {
    let mut p = Panel::new();
    let r = p.request(Some(25));
    p.finish(r.revision, Ok(30));
    assert_eq!((p.confirmed, p.requested), (Some(30), Some(25)));
    assert_eq!(p.status, Status::Mismatch);
    let read = p.request(None);
    p.finish(read.revision, Err(Failure::Unavailable));
    assert_eq!(p.confirmed, Some(30));
    assert_eq!(p.requested, None);
    p.preview(55);
    assert!(!p.finish(read.revision, Ok(100)));
    assert_eq!(p.level(), Some(55));
}

#[test]
fn model_label_filters_unexpected_output() {
    assert_eq!(parse_model("\"OLED55X1\"\n").as_deref(), Some("OLED55X1"));
    for bad in [
        "",
        "null",
        "0",
        "error",
        "{\"error\":401}",
        "bad\n1",
        "model!@1",
    ] {
        assert!(parse_model(bad).is_none());
    }
}

#[test]
fn title_uses_the_common_model_name() {
    for (full, short) in [
        ("OLED55G5WUA.DUSQDJR", "G5"),
        ("OLED65C3PUA", "C3"),
        ("OLED48CX6LB", "OLED48CX6LB"),
        ("OLED55", "OLED55"),
        ("55UK6300PUE", "55UK6300PUE"),
    ] {
        assert_eq!(short_model(full), short);
    }
}

#[test]
fn worker_coalesces_writes_and_waits_for_an_actual_match() {
    use std::collections::VecDeque;

    struct Script(VecDeque<Result<u8, Failure>>);
    impl backend::Tv for Script {
        fn set(&mut self, level: u8, _: Instant) -> Result<(), Failure> {
            assert_eq!(level, 60);
            Ok(())
        }
        fn read(&mut self, _: Instant) -> Result<u8, Failure> {
            self.0.pop_front().expect("unexpected extra read")
        }
        fn model(&mut self, _: Instant) -> Result<String, Failure> {
            panic!("disconnected worker should exit before model lookup")
        }
    }

    let run = |reads: Vec<Result<u8, Failure>>| {
        let (tx, rx) = mpsc::channel();
        tx.send(Request::new(1, Some(30))).unwrap();
        tx.send(Request::new(2, Some(60))).unwrap();
        // A disconnected sender skips real-time waits without skipping verification.
        drop(tx);
        let events = std::cell::RefCell::new(Vec::new());
        worker(Script(reads.into()), rx, |e| events.borrow_mut().push(e));
        let events = events.into_inner();
        let [Event::Checking(2), Event::Done(2, result)] = events.as_slice() else {
            panic!("expected only the latest request");
        };
        *result
    };
    assert_eq!(run(vec![Ok(30), Ok(60)]), Ok(60));
    assert_eq!(run(vec![Ok(30), Ok(40), Ok(50)]), Ok(50));
    assert_eq!(run(vec![Err(Failure::Timeout)]), Err(Failure::Timeout));
}

#[test]
fn status_text_is_plain_and_offers_retry_only_after_a_problem() {
    let mut p = Panel::new();
    assert_eq!((p.connection(), p.say()), ("Connecting…", String::new()));
    let r = p.request(None);
    p.finish(r.revision, Ok(40));
    assert_eq!((p.connection(), p.say()), ("Connected", String::new()));
    assert!(!p.status.retry());
    let r = p.request(Some(60));
    assert_eq!(p.say(), "");
    p.finish(r.revision, Ok(40));
    assert_eq!(p.say(), "Requested 60% · TV kept 40%");
    assert_eq!((p.shown(), p.level()), (Some(40), Some(60)));
    assert!(p.status.retry());
    let r = p.request(None);
    p.finish(r.revision, Err(Failure::Timeout));
    assert_eq!(
        (p.connection(), p.say()),
        ("Not responding", "TV not responding".into())
    );
    assert!(p.status.retry());
    assert_eq!(p.help(), None);
}

#[test]
fn missing_setup_says_so_and_what_would_help() {
    for (problem, text, help) in [
        (Failure::NoCompanion, "Check TV setup", Some(Help::Settings)),
        (Failure::Start, "Check TV setup", Some(Help::Settings)),
        (Failure::NotPaired, "Check TV setup", Some(Help::AddTv)),
        (
            Failure::TvGone,
            "TV gone. Choose another.",
            Some(Help::Settings),
        ),
        (Failure::PairAgain, "Pairing lost", Some(Help::Settings)),
        (
            Failure::Damaged,
            "Saved TVs are damaged",
            Some(Help::Settings),
        ),
    ] {
        let mut p = Panel::new();
        let r = p.request(None);
        p.finish(r.revision, Err(problem));
        assert_eq!((p.connection(), p.say()), ("Not set up", text.into()));
        assert_eq!(p.help(), help);
        assert!(p.status.retry());
        let r = p.request(None);
        p.finish(r.revision, Ok(40));
        assert_eq!((p.connection(), p.help()), ("Connected", None));
    }
}

#[test]
fn disconnect_ignores_late_replies_and_reconnect_starts_clean() {
    let mut p = Panel::new();
    let first = p.request(None);
    p.finish(first.revision, Ok(40));
    let late = p.request(Some(60));
    let r = p.disconnect();
    assert_eq!((r.link, r.target), (Link::Drop, None));
    assert!(!p.finish(late.revision, Ok(60)));
    assert_eq!(
        (p.connection(), p.shown(), p.say()),
        ("Disconnected", None, String::new())
    );
    assert!(!p.status.retry());
    let r = p.reconnect();
    assert_eq!((r.link, r.target), (Link::Renew, None));
    assert_eq!((p.connection(), p.shown()), ("Connecting…", None));
    p.finish(r.revision, Ok(60));
    assert_eq!((p.connection(), p.shown()), ("Connected", Some(60)));
}

#[test]
fn worker_drops_the_connection_and_stays_quiet_until_reconnected() {
    #[derive(Default)]
    struct Script(Vec<&'static str>);
    impl backend::Tv for &mut Script {
        fn set(&mut self, _: u8, _: Instant) -> Result<(), Failure> {
            self.0.push("set");
            Ok(())
        }
        fn read(&mut self, _: Instant) -> Result<u8, Failure> {
            self.0.push("read");
            Ok(20)
        }
        fn model(&mut self, _: Instant) -> Result<String, Failure> {
            self.0.push("model");
            Err(Failure::Readback)
        }
        fn disconnect(&mut self) -> bool {
            self.0.push("disconnect");
            false
        }
    }
    let run = |links: &[(Option<u8>, Link)]| {
        let (tx, rx) = mpsc::channel();
        for (i, &(target, link)) in links.iter().enumerate() {
            tx.send(Request {
                link,
                ..Request::new(i, target)
            })
            .unwrap();
        }
        drop(tx);
        let mut script = Script::default();
        let replies = std::cell::Cell::new(0);
        worker(&mut script, rx, |_| replies.set(replies.get() + 1));
        (script.0, replies.get())
    };
    // Disconnecting also throws away a change that was still waiting.
    assert_eq!(
        run(&[(Some(30), Link::Keep), (None, Link::Drop)]),
        (vec!["disconnect"], 0)
    );
    assert_eq!(
        run(&[(None, Link::Drop), (None, Link::Renew)]),
        (vec!["disconnect", "read"], 1)
    );
}

/// One TV that several PCs are connected to.
#[derive(Clone, Default)]
struct SharedTv(std::rc::Rc<std::cell::RefCell<Shared>>);
#[derive(Default)]
struct Shared {
    level: u8,
    writes: Vec<u8>,
    // Someone else's change, right after the next write.
    then: Option<u8>,
    // The TV accepts writes but does nothing.
    stuck: bool,
}

impl backend::Tv for SharedTv {
    fn read(&mut self, _: Instant) -> Result<u8, Failure> {
        Ok(self.0.borrow().level)
    }
    fn set(&mut self, target: u8, _: Instant) -> Result<(), Failure> {
        let mut tv = self.0.borrow_mut();
        tv.writes.push(target);
        if !tv.stuck {
            tv.level = target;
        }
        if let Some(other) = tv.then.take() {
            tv.level = other;
        }
        Ok(())
    }
    fn model(&mut self, _: Instant) -> Result<String, Failure> {
        Err(Failure::Readback)
    }
}

// One PC's window and worker handling one request.
fn serve(tv: &SharedTv, panel: &mut Panel, request: Request) -> bool {
    let (tx, rx) = mpsc::channel();
    tx.send(request).unwrap();
    drop(tx);
    let last = std::cell::Cell::new(None);
    worker(tv.clone(), rx, |event| {
        if let Event::Done(id, result) = event {
            last.set(Some((id, result)));
        }
    });
    let (id, result) = last.take().unwrap();
    panel.finish(id, result)
}

fn two_pcs(level: u8) -> (SharedTv, Panel, Panel) {
    let tv = SharedTv::default();
    tv.0.borrow_mut().level = level;
    let (mut a, mut b) = (Panel::new(), Panel::new());
    for panel in [&mut a, &mut b] {
        let r = panel.request(None);
        assert!(serve(&tv, panel, r));
        assert_eq!(panel.shown(), Some(level));
    }
    (tv, a, b)
}

fn look(tv: &SharedTv, panel: &mut Panel) {
    let r = panel.watch().expect("ready to look");
    // Only one at a time.
    assert!(panel.watch().is_none());
    assert!(serve(tv, panel, r));
}

#[test]
fn two_pcs_taking_turns_both_show_what_the_tv_has() {
    let (tv, mut a, mut b) = two_pcs(40);
    for (turn, level) in [10, 90, 30, 70].into_iter().enumerate() {
        let (one, other) = if turn % 2 == 0 {
            (&mut a, &mut b)
        } else {
            (&mut b, &mut a)
        };
        let r = one.request(Some(level));
        assert!(serve(&tv, one, r));
        look(&tv, other);
        for panel in [&*one, &*other] {
            assert_eq!((panel.status, panel.shown()), (Status::Ready, Some(level)));
        }
    }
    // Looking never writes.
    assert_eq!(tv.0.borrow().writes, [10, 90, 30, 70]);
}

#[test]
fn two_pcs_at_once_settle_on_the_last_change() {
    let (tv, mut a, mut b) = two_pcs(40);
    // B's change lands between A's change and A's check.
    tv.0.borrow_mut().then = Some(80);
    let r = a.request(Some(20));
    assert!(serve(&tv, &mut a, r));
    look(&tv, &mut b);
    for panel in [&mut a, &mut b] {
        assert_eq!((panel.status, panel.shown()), (Status::Ready, Some(80)));
        assert_eq!((panel.requested, panel.say()), (None, String::new()));
        look(&tv, panel);
    }
    assert_eq!(tv.0.borrow().writes, [20]);
}

#[test]
fn a_tv_that_keeps_its_old_level_is_still_a_problem() {
    let (tv, mut a, _) = two_pcs(40);
    tv.0.borrow_mut().stuck = true;
    let r = a.request(Some(20));
    assert!(serve(&tv, &mut a, r));
    assert_eq!((a.status, a.shown()), (Status::Mismatch, Some(40)));
    // Retry is the person's choice, and looking must not take it away.
    assert!(a.watch().is_none());
    assert_eq!(tv.0.borrow().writes, [20]);
}

#[test]
fn a_change_elsewhere_does_not_interrupt_a_drag() {
    let (tv, mut a, _) = two_pcs(40);
    let late = a.watch().unwrap();
    tv.0.borrow_mut().level = 90;
    a.preview(55);
    assert!(a.watch().is_none());
    assert!(!serve(&tv, &mut a, late));
    assert_eq!((a.status, a.level()), (Status::Preview, Some(55)));
    assert!(tv.0.borrow().writes.is_empty());
    let r = a.request(Some(55));
    assert!(a.watch().is_none());
    assert!(serve(&tv, &mut a, r));
    assert_eq!((a.status, a.shown()), (Status::Ready, Some(55)));
    look(&tv, &mut a);
    assert_eq!(tv.0.borrow().writes, [55]);
}

#[test]
fn quick_taps_add_up_from_what_the_tv_reports() {
    let mut p = Panel::new();
    // Nothing has been asked yet, so there is nothing to wait for.
    assert_eq!(p.step(10), Step::Read);
    let r = p.request(None);
    for _ in 0..4 {
        assert_eq!(p.step(10), Step::Wait);
    }
    assert!(p.finish(r.revision, Ok(10)));
    assert_eq!((p.status, p.level()), (Status::Preview, Some(50)));
    for _ in 0..2 {
        assert_eq!(p.step(10), Step::Hold);
    }
    assert_eq!(p.request(p.level()).target, Some(70));
}

#[test]
fn taps_stop_at_the_ends_and_are_dropped_on_failure() {
    let mut p = Panel::new();
    let r = p.request(None);
    p.step(-10);
    p.finish(r.revision, Ok(5));
    assert_eq!(p.level(), Some(0));
    p.step(-10);
    p.step(10);
    assert_eq!(p.level(), Some(10));

    let r = p.request(None);
    p.step(10);
    p.finish(r.revision, Err(Failure::Timeout));
    assert_eq!(p.step(10), Step::Read);
    let r = p.request(None);
    p.finish(r.revision, Ok(20));
    assert_eq!((p.status, p.shown()), (Status::Ready, Some(20)));
}
