//! Screen shares, from two sources that hide titles together ([`union`]):
//! [`Casts`], what PipeWire carries and Logbook records, on any compositor;
//! and [`Shares`], what the compositor says is copied, which also sees the
//! recorders that use neither.
//!
//! # Hyprland's event socket (`.socket2.sock`)
//!
//! Hyprland writes `screencast>>STATE,KIND` when a client's session copies
//! its first frame, and again with state 0 when the session ends **or copies
//! no frame for 500 ms**. A shared screen that stands still therefore looks
//! stopped until its next frame, and some recorders open a session per
//! frame, so a stop alone never means the share is over.
//!
//! [`Shares`] counts starts and stops, and after the last stop keeps the
//! titles hidden while it finds out:
//!
//! 1. it waits ([`FIRST_HOLD`], doubling each time the share turns out to be
//!    alive, up to [`MAX_HOLD`]);
//! 2. it asks the bar to redraw with nothing new to see ([`Shares::probing`]).
//!    Someone copying the bar's monitor copies that redraw, and Hyprland
//!    reports a start;
//! 3. only when no start follows within [`PROBE`] are the titles shown, so
//!    the frame that shows them is never the one that wakes the share.
//!
//! `screencastv2` adds the target's name, which for a window is its title
//! and can change between a start and its stop, so it is not used.

use bar_anchor::screencast::WatchUpdate;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Seconds after the last stop before the first probe.
pub const FIRST_HOLD: f64 = 0.5;
/// The longest wait between two probes of a share that stands still.
pub const MAX_HOLD: f64 = 30.0;
/// How long a probe waits for a copied frame.
pub const PROBE: f64 = 1.2;
/// A share taken over from a daemon that restarted, or from before the event
/// socket dropped, whose stop may have been missed. It counts as running
/// until a stop arrives, at most this long.
pub const UNSURE: f64 = 30.0 * 60.0;
/// The same, once a start arrives: most likely that share, which stood still.
pub const UNSURE_AFTER_START: f64 = 120.0;
/// How long a cast taken over from a daemon that restarted hides titles at
/// least: PipeWire and Logbook answer one after the other, and Logbook says
/// nothing when it has nothing to report.
pub const SETTLE: f64 = 2.0;

/// What one source of screen shares comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Seen {
    /// The screen is shared, or may still be: titles stay hidden.
    pub sharing: bool,
    /// It only may be, and a redraw of the bar would tell.
    pub probing: bool,
}

impl Seen {
    /// The source knows of a share, so there is nothing to find out.
    fn sure(self) -> bool {
        self.sharing && !self.probing
    }
}

/// Both sources together: either one hides titles, and the bar is only asked
/// to redraw while neither is sure. A source always ends with a probe of its
/// own, so one the other kept quiet is made up for.
pub fn union(compositor: Seen, casts: Seen) -> Seen {
    Seen {
        sharing: compositor.sharing || casts.sharing,
        probing: (compositor.probing || casts.probing) && !compositor.sure() && !casts.sure(),
    }
}

/// Whether screen-share detection is supported under the active compositor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    /// Hyprland's `.socket2.sock` reports screencast events.
    EventStream,
    /// The compositor answers point-in-time screencast queries (such as niri `Casts`).
    Polled,
    /// The active compositor does not expose screen shares.
    Unsupported(String),
    /// No supported compositor IPC answers right now (may start or restart later).
    Unknown,
}

/// Whether this session's compositor supports screen-share detection,
/// checked through `bar_anchor::wm::screencasting()`.
pub fn support() -> Support {
    support_for(bar_anchor::wm::screencasting())
}

fn support_for(status: bar_anchor::wm::Result<bar_anchor::wm::ScreencastStatus>) -> Support {
    use bar_anchor::wm::ScreencastStatus;
    match status {
        Ok(ScreencastStatus::EventStreamOnly { .. }) => Support::EventStream,
        Ok(ScreencastStatus::Active { .. } | ScreencastStatus::Inactive) => Support::Polled,
        Ok(ScreencastStatus::Unsupported { reason, .. }) => Support::Unsupported(reason),
        Err(_) => Support::Unknown,
    }
}

/// The Hyprland event sockets to try, best first, delegated to `bar-anchor`.
pub fn sockets() -> Vec<PathBuf> {
    if matches!(support(), Support::Unsupported(_) | Support::Polled) {
        return vec![];
    }
    bar_anchor::hypr::event_sockets()
}

/// Where Hyprland keeps a directory per running instance.
pub fn hypr_dir() -> Option<PathBuf> {
    bar_anchor::hypr::runtime_dir()
}

/// The instance an event socket belongs to (its directory's name).
pub fn instance(socket: &std::path::Path) -> String {
    bar_anchor::hypr::instance(socket).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    /// Nothing copies the screen.
    #[default]
    Clear,
    /// Waiting since the last stop.
    Hold(f64),
    /// Waiting for the probe's frame.
    Probe(f64),
}

/// The screen as PipeWire carries it and Logbook records it. Feed it every
/// update of `bar_anchor::screencast::watch`, and call [`Casts::tick`] when
/// [`Casts::deadline`] passes.
///
/// PipeWire not answering is not PipeWire saying no: a cast that ran when it
/// went away counts until it answers again.
///
/// After the last cast it probes the bar once, as [`Shares`] does: while the
/// cast ran nobody asked whether something else copies the screen too.
#[derive(Debug, Default)]
pub struct Casts {
    /// PipeWire carried the screen when it was last heard.
    pipewire: bool,
    last: WatchUpdate,
    phase: Phase,
}

impl Casts {
    /// What the next daemon is told (see [`Casts::resume`]) while titles
    /// hide.
    pub fn saved(&self) -> Option<&'static str> {
        self.seen()
            .sharing
            .then_some(if self.pipewire { "pipewire" } else { "logbook" })
    }

    /// A cast was running when the last daemon stopped. Only one that
    /// PipeWire carried waits for PipeWire to answer.
    pub fn resume(saved: &str, now: f64) -> Casts {
        Casts {
            pipewire: saved != "logbook",
            phase: Phase::Hold(now + SETTLE),
            ..Casts::default()
        }
    }

    fn active(&self) -> bool {
        self.pipewire || self.last.logbook_active
    }

    pub fn seen(&self) -> Seen {
        Seen {
            sharing: self.active() || self.phase != Phase::Clear,
            probing: !self.active() && matches!(self.phase, Phase::Probe(_)),
        }
    }

    /// Why PipeWire is not being watched, or `None` while it is.
    pub fn trouble(&self) -> Option<&str> {
        match &self.last.error {
            _ if self.last.pw_connected => None,
            Some(why) => Some(why),
            None => Some("PipeWire has not answered yet"),
        }
    }

    /// When to call [`Casts::tick`].
    pub fn deadline(&self) -> Option<f64> {
        match self.phase {
            Phase::Hold(t) | Phase::Probe(t) => Some(t),
            Phase::Clear => None,
        }
    }

    /// Something changed.
    pub fn apply(&mut self, update: WatchUpdate, now: f64) {
        let was = self.active();
        if update.pw_connected {
            self.pipewire = update.pw_active;
        }
        self.last = update;
        match (self.phase, was, self.active()) {
            (Phase::Probe(_), _, true) => self.phase = Phase::Clear,
            (Phase::Clear, true, false) => self.phase = Phase::Probe(now + PROBE),
            _ => {}
        }
    }

    /// The watch itself ended, and will say nothing more.
    pub fn lost(&mut self, why: &str) {
        self.last.pw_connected = false;
        self.last.error = Some(why.into());
    }

    /// Time passed.
    pub fn tick(&mut self, now: f64) {
        match self.phase {
            Phase::Hold(t) if now >= t => {
                self.phase = if self.active() {
                    Phase::Clear
                } else {
                    Phase::Probe(now + PROBE)
                };
            }
            Phase::Probe(t) if now >= t => self.phase = Phase::Clear,
            _ => {}
        }
    }
}

/// The shares running now. Feed it every event line, and call
/// [`Shares::tick`] when [`Shares::deadline`] passes.
#[derive(Debug)]
pub struct Shares {
    /// Starts minus stops, by kind (`monitor`, `window`, ...).
    running: BTreeMap<String, u32>,
    /// A share taken over from earlier counts until this time.
    unsure: Option<f64>,
    phase: Phase,
    hold: f64,
}

impl Default for Shares {
    fn default() -> Self {
        Shares {
            running: BTreeMap::new(),
            unsure: None,
            phase: Phase::Clear,
            hold: FIRST_HOLD,
        }
    }
}

impl Shares {
    /// A share was running when the last reader of this socket stopped
    /// (a restart, a dropped connection).
    pub fn resume(now: f64) -> Shares {
        Shares {
            unsure: Some(now + UNSURE),
            ..Shares::default()
        }
    }

    /// The screen is shared, or may still be: titles stay hidden.
    pub fn sharing(&self) -> bool {
        self.busy() || self.phase != Phase::Clear
    }

    /// The bar should redraw now, with no title, to see whether someone
    /// copies it.
    pub fn probing(&self) -> bool {
        matches!(self.phase, Phase::Probe(_))
    }

    pub fn seen(&self) -> Seen {
        Seen {
            sharing: self.sharing(),
            probing: self.probing(),
        }
    }

    fn busy(&self) -> bool {
        self.unsure.is_some() || self.running.values().any(|n| *n > 0)
    }

    /// When to call [`Shares::tick`].
    pub fn deadline(&self) -> Option<f64> {
        match self.phase {
            Phase::Hold(t) | Phase::Probe(t) => Some(t),
            Phase::Clear => self.unsure,
        }
    }

    /// Time passed.
    pub fn tick(&mut self, now: f64) {
        if self.unsure.is_some_and(|t| now >= t) {
            self.unsure = None;
            self.stopped(now);
        }
        match self.phase {
            Phase::Hold(t) if now >= t => self.phase = Phase::Probe(now + PROBE),
            Phase::Probe(t) if now >= t => {
                self.phase = Phase::Clear;
                self.hold = FIRST_HOLD;
            }
            _ => {}
        }
    }

    fn stopped(&mut self, now: f64) {
        if !self.busy() {
            self.phase = Phase::Hold(now + self.hold);
        }
    }

    /// Applies one line from the event socket.
    pub fn apply(&mut self, line: &str, now: f64) {
        let Some(ev) = bar_anchor::hypr::parse_screencast_event(line) else {
            return;
        };
        match ev {
            bar_anchor::wm::ScreencastEvent::Started { kind } => {
                *self.running.entry(kind).or_default() += 1;
                if self.probing() {
                    // Still there, only still: look less often.
                    self.hold = (self.hold * 2.0).min(MAX_HOLD);
                }
                self.phase = Phase::Clear;
                self.unsure = self.unsure.map(|t| t.min(now + UNSURE_AFTER_START));
            }
            bar_anchor::wm::ScreencastEvent::Stopped { kind } => {
                let known = self.running.get_mut(&kind).filter(|n| **n > 0);
                match known {
                    Some(n) => *n -= 1,
                    // The stop of a share that started before this reader.
                    None => self.unsure = None,
                }
                // Also for a share nobody saw start: it may only stand still.
                if self.phase == Phase::Clear {
                    self.stopped(now);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `time line` pairs and returns when the title showed or hid.
    fn run(events: &[(f64, &str)], until: f64) -> Vec<(f64, bool)> {
        let mut s = Shares::default();
        let mut out: Vec<(f64, bool)> = vec![];
        let mut note = |s: &Shares, t: f64| {
            if out.last().is_some_and(|l| l.1) != s.sharing() {
                out.push((t, s.sharing()));
            }
        };
        let mut events = events.iter().peekable();
        loop {
            let next = events.peek().map(|e| e.0).unwrap_or(until);
            match s.deadline().filter(|d| *d < next) {
                Some(d) => {
                    s.tick(d);
                    note(&s, d);
                }
                None => match events.next() {
                    Some((t, l)) => {
                        s.apply(l, *t);
                        note(&s, *t);
                    }
                    None => return out,
                },
            }
        }
    }

    const HIDDEN: f64 = FIRST_HOLD + PROBE;

    #[test]
    fn recorded_recording() {
        // wf-recorder for 3 seconds on two monitors under Hyprland 0.55:
        // one share, hidden from the first start until the probe after the
        // last stop finds nobody.
        let lines: Vec<(f64, &str)> = include_str!("../fixtures/hyprland-screencast.txt")
            .lines()
            .map(|l| (if l.contains(">>0") { 3.0 } else { 0.0 }, l))
            .collect();
        assert_eq!(run(&lines, 60.0), vec![(0.0, true), (3.0 + HIDDEN, false)]);
    }

    #[test]
    fn a_share_that_stands_still_stays_hidden() {
        // Hyprland 0.57: the stop comes 500 ms after the last frame, and
        // the probe's redraw is the next frame.
        let mut s = Shares::default();
        s.apply("screencast>>1,monitor", 0.0);
        let mut now = 0.5;
        let mut waits = vec![];
        for _ in 0..10 {
            s.apply("screencast>>0,monitor", now);
            assert!(s.sharing(), "hidden while it waits");
            let probe = s.deadline().unwrap();
            waits.push(((probe - now) * 1000.0).round() / 1000.0);
            s.tick(probe);
            assert!(s.probing() && s.sharing(), "hidden while it looks");
            s.apply("screencast>>1,monitor", probe + 0.05);
            assert!(s.sharing() && !s.probing());
            now = probe + 0.55;
        }
        assert_eq!(&waits[..3], &[0.5, 1.0, 2.0]);
        assert_eq!(*waits.last().unwrap(), MAX_HOLD);
        // It really ends: nobody copies the probe, and the next share
        // starts over with the short wait.
        s.apply("screencast>>0,monitor", now);
        s.tick(s.deadline().unwrap());
        s.tick(s.deadline().unwrap());
        assert!(!s.sharing());
        s.apply("screencast>>1,monitor", now + 100.0);
        s.apply("screencast>>0,monitor", now + 100.0);
        assert_eq!(s.deadline(), Some(now + 100.0 + FIRST_HOLD));
    }

    #[test]
    fn a_session_per_frame_never_shows_the_title() {
        // wf-recorder under 0.57 starts and stops for every frame.
        let mut ev = vec![];
        for i in 0..200 {
            let t = i as f64 * 0.02;
            ev.push((t, "screencast>>1,region"));
            ev.push((t + 0.005, "screencast>>0,region"));
        }
        let got = run(&ev, 60.0);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[1].0 > 4.0);
    }

    #[test]
    fn one_stop_does_not_end_another_share() {
        // Two clients on one monitor send the same lines.
        let got = run(
            &[
                (0.0, "screencast>>1,monitor"),
                (0.1, "screencast>>1,monitor"),
                (2.0, "screencast>>0,monitor"),
                (9.0, "screencast>>0,monitor"),
            ],
            60.0,
        );
        assert_eq!(got, vec![(0.0, true), (9.0 + HIDDEN, false)]);
    }

    #[test]
    fn a_window_whose_title_changes_still_ends() {
        let got = run(
            &[
                (0.0, "screencast>>1,window"),
                (0.0, "screencastv2>>1,window,Inbox"),
                (5.0, "screencast>>0,window"),
                (5.0, "screencastv2>>0,window,Inbox (1)"),
            ],
            60.0,
        );
        assert_eq!(got, vec![(0.0, true), (5.0 + HIDDEN, false)]);
    }

    #[test]
    fn a_share_taken_over_lasts_until_its_stop() {
        let mut s = Shares::resume(100.0);
        assert!(s.sharing() && !s.probing());
        s.apply("screencast>>1,window", 101.0);
        s.apply("screencast>>0,window", 102.0);
        assert_eq!(
            s.deadline(),
            Some(101.0 + UNSURE_AFTER_START),
            "still unsure"
        );
        s.apply("screencast>>0,monitor", 110.0);
        s.tick(s.deadline().unwrap());
        s.tick(s.deadline().unwrap());
        assert!(!s.sharing());
        // Its stop never comes: it ends on its own, with a probe.
        let mut s = Shares::resume(0.0);
        s.tick(UNSURE);
        assert!(s.sharing());
        s.tick(s.deadline().unwrap());
        s.tick(s.deadline().unwrap());
        assert!(!s.sharing());
    }

    #[test]
    fn a_stop_nobody_saw_start_is_looked_into() {
        let mut s = Shares::default();
        s.apply("screencast>>0,monitor", 1.0);
        assert!(s.sharing());
    }

    /// PipeWire answers, with or without a cast.
    fn pipewire(active: bool) -> WatchUpdate {
        WatchUpdate {
            pw_connected: true,
            pw_active: active,
            ..WatchUpdate::default()
        }
    }

    const QUIET: Seen = Seen {
        sharing: false,
        probing: false,
    };
    const HIDES: Seen = Seen {
        sharing: true,
        probing: false,
    };
    const PROBES: Seen = Seen {
        sharing: true,
        probing: true,
    };

    #[test]
    fn a_cast_hides_until_the_probe_after_it() {
        let recording = WatchUpdate {
            logbook_active: true,
            ..pipewire(false)
        };
        for cast in [pipewire(true), recording] {
            let mut c = Casts::default();
            c.apply(pipewire(false), 0.0);
            assert_eq!((c.seen(), c.deadline()), (QUIET, None));
            c.apply(cast.clone(), 1.0);
            // For as long as it runs, with nothing to wake up for.
            assert_eq!((c.seen(), c.deadline()), (HIDES, None));
            c.apply(pipewire(false), 60.0);
            assert_eq!((c.seen(), c.deadline()), (PROBES, Some(60.0 + PROBE)));
            // Another one starts before the probe is over.
            c.apply(cast, 60.5);
            assert_eq!((c.seen(), c.deadline()), (HIDES, None));
            c.apply(pipewire(false), 70.0);
            c.tick(70.0 + PROBE);
            assert_eq!((c.seen(), c.deadline()), (QUIET, None));
        }
    }

    #[test]
    fn losing_pipewire_ends_no_cast() {
        let gone = |logbook_active| WatchUpdate {
            error: Some("PipeWire went away".into()),
            logbook_active,
            ..WatchUpdate::default()
        };
        let mut c = Casts::default();
        assert!(c.trouble().is_some(), "not healthy before it answered");
        c.apply(pipewire(true), 0.0);
        assert_eq!(c.trouble(), None);
        c.apply(gone(false), 1.0);
        assert_eq!(c.seen(), HIDES);
        assert_eq!(c.trouble(), Some("PipeWire went away"));
        c.apply(pipewire(false), 2.0);
        assert_eq!((c.seen(), c.trouble()), (PROBES, None));
        // Logbook is heard without PipeWire.
        let mut c = Casts::default();
        c.apply(gone(true), 0.0);
        assert_eq!(c.seen(), HIDES);
        c.apply(gone(false), 1.0);
        assert_eq!(c.seen(), PROBES);
        // The watch ended for good, with PipeWire up.
        let mut c = Casts::default();
        c.apply(pipewire(false), 0.0);
        c.lost("the watch ended");
        assert_eq!(c.trouble(), Some("the watch ended"));
    }

    #[test]
    fn a_cast_taken_over_waits_for_both_answers() {
        // PipeWire answers first and has nothing; Logbook is what records.
        let mut c = Casts::resume("pipewire", 0.0);
        c.apply(pipewire(false), 0.1);
        assert_eq!(c.seen(), HIDES);
        c.apply(
            WatchUpdate {
                logbook_active: true,
                ..pipewire(false)
            },
            0.2,
        );
        c.tick(SETTLE);
        assert_eq!((c.seen(), c.deadline()), (HIDES, None));
        assert_eq!(c.saved(), Some("logbook"));
        // It ended while no daemon ran.
        let mut c = Casts::resume("pipewire", 0.0);
        c.apply(pipewire(false), 0.1);
        c.tick(SETTLE);
        assert_eq!(c.seen(), PROBES);
        c.tick(SETTLE + PROBE);
        assert_eq!((c.seen(), c.saved()), (QUIET, None));
        // PipeWire does not answer: still in doubt.
        let mut c = Casts::resume("pipewire", 0.0);
        c.tick(SETTLE);
        assert_eq!((c.seen(), c.deadline()), (HIDES, None));
        assert_eq!(c.saved(), Some("pipewire"));
        // But what Logbook alone recorded does not wait for PipeWire.
        let mut c = Casts::resume("logbook", 0.0);
        assert_eq!(c.seen(), HIDES);
        c.tick(SETTLE);
        c.tick(SETTLE + PROBE);
        assert_eq!(c.seen(), QUIET);
    }

    #[test]
    fn either_source_hides_and_a_sure_one_needs_no_probe() {
        for (compositor, casts, want) in [
            (QUIET, QUIET, QUIET),
            (HIDES, QUIET, HIDES),
            (QUIET, HIDES, HIDES),
            (PROBES, QUIET, PROBES),
            (QUIET, PROBES, PROBES),
            (PROBES, PROBES, PROBES),
            (PROBES, HIDES, HIDES),
            (HIDES, PROBES, HIDES),
        ] {
            assert_eq!(union(compositor, casts), want, "{compositor:?} {casts:?}");
        }
    }

    #[test]
    fn a_still_recorder_beside_a_cast_is_found_when_the_cast_ends() {
        // A recorder PipeWire knows nothing of stands still under a cast, so
        // its probe is never drawn.
        let (mut shares, mut casts) = (Shares::default(), Casts::default());
        casts.apply(pipewire(true), 0.0);
        shares.apply("screencast>>1,monitor", 1.0);
        shares.apply("screencast>>0,monitor", 1.5);
        while let Some(t) = shares.deadline() {
            assert_eq!(union(shares.seen(), casts.seen()), HIDES);
            shares.tick(t);
        }
        // The cast's own probe is what it copies.
        casts.apply(pipewire(false), 60.0);
        assert_eq!(union(shares.seen(), casts.seen()), PROBES);
        shares.apply("screencast>>1,monitor", 60.1);
        casts.tick(60.0 + PROBE);
        assert_eq!(union(shares.seen(), casts.seen()), HIDES);
    }

    #[test]
    fn other_lines() {
        assert_eq!(
            run(
                &[
                    (0.0, "workspace>>2"),
                    (0.0, "activewindow>>kitty,~"),
                    (0.0, "screencastv2>>1,monitor,DP-2"),
                    (0.0, "screencast>>x"),
                    (0.0, "screencast"),
                ],
                9.0
            ),
            vec![]
        );
    }

    #[test]
    fn instances() {
        assert_eq!(
            instance(std::path::Path::new(
                "/run/user/1000/hypr/abc_1/.socket2.sock"
            )),
            "abc_1"
        );
    }

    #[test]
    fn support_distinguishes_hyprland_other_compositors_and_unknown() {
        use bar_anchor::wm::{Compositor, Error, ScreencastStatus};
        assert_eq!(
            support_for(Ok(ScreencastStatus::EventStreamOnly {
                compositor: Compositor::Hyprland,
            })),
            Support::EventStream
        );
        assert_eq!(
            support_for(Ok(ScreencastStatus::Active { count: 1 })),
            Support::Polled
        );
        assert_eq!(support_for(Ok(ScreencastStatus::Inactive)), Support::Polled);
        let reason = "sway IPC does not report screen shares".to_string();
        assert_eq!(
            support_for(Ok(ScreencastStatus::Unsupported {
                compositor: Compositor::Sway,
                reason: reason.clone(),
            })),
            Support::Unsupported(reason)
        );
        assert_eq!(support_for(Err(Error::NoCompositor)), Support::Unknown);
    }
}
