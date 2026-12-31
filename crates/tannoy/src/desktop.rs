//! The Linux desktop around the bar: do not disturb from swaync, Telegraph,
//! dunst or mako (from their signals), screen shares from PipeWire, Logbook and
//! the compositor, and the signal that makes waybar's image module read the cover again.
//! Tannoy reads these and changes nothing outside itself.

use crate::daemon::{self, Shared};
use crate::dbus;
use anyhow::{Result, anyhow};
use bar_anchor::screencast::WatchUpdate;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;
use tannoy_core::screencast::{self, Casts, Seen, Shares};
use tannoy_core::state::Model;
use tannoy_core::{dnd, paths};
use zbus::message::Type as MsgType;
use zbus::{Connection, MatchRule, Message, OwnedVariant};

/// Do not disturb as the desktop has it now, for the daemon's first
/// snapshot: a notification daemon that does not answer counts as on until
/// it does. [`watch_bus`] reads it again once it listens for changes.
pub fn dnd_at_start(conn: &Connection, mako_mode: &str) -> bool {
    match dbus::read_dnd(conn, mako_mode) {
        Ok(found) => found.is_some_and(|(_, on)| on),
        Err(dbus::NoAnswer) => true,
    }
}

/// Starts the merged session-bus watcher (MPRIS and do not disturb) and the
/// two screen share watchers.
pub fn watch(d: &Shared, conn: &Connection, resumed: Resumed) {
    // Stored before any thread that may call `daemon::retire` starts, so
    // there is always a handle for it to end. The callback only hands over
    // and never takes the daemon's lock: `retire` holds that while it waits
    // for the watch to end.
    let (tx, rx) = mpsc::channel();
    let watch = bar_anchor::screencast::watch(move |u| {
        let _ = tx.send(u);
    });
    d.lock().casts = Some(watch);
    keep(d, conn, "session bus", watch_bus);
    let Resumed { hyprland, casts } = resumed;
    {
        let d = d.clone();
        std::thread::spawn(move || watch_casts(d, rx, casts));
    }
    let d = d.clone();
    std::thread::spawn(move || watch_screencast(d, hyprland));
}

/// Keeps a watcher alive: if its stream ends, it starts again. If the bus
/// itself is gone (the session ended), the daemon exits instead of retrying
/// forever; the next session's bar starts a new one.
pub fn keep(
    d: &Shared,
    conn: &Connection,
    name: &'static str,
    f: fn(Shared, Connection) -> Result<()>,
) {
    let d = d.clone();
    let conn = conn.clone();
    std::thread::spawn(move || {
        loop {
            if let Err(e) = f(d.clone(), conn.clone()) {
                eprintln!("tannoy: {name} watcher: {e:#}");
            }
            if !dbus::bus_alive(&conn) {
                eprintln!("tannoy: the session bus is gone");
                daemon::retire(&mut d.lock());
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

/// A bus name that is not a player gained or lost its owner: a
/// notification daemon may have started or stopped.
pub fn name_changed(d: &Shared, conn: &Connection, name: &str, owned: bool) {
    if name != dbus::SWAYNC && name != dnd::NOTIFICATIONS {
        return;
    }
    let d = d.clone();
    let conn = conn.clone();
    std::thread::spawn(move || {
        if owned {
            std::thread::sleep(Duration::from_millis(300));
        }
        reread_dnd(&d, &conn);
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BusSignal {
    Name,
    Properties,
    Seeked,
    Swaync,
    Notifier,
}

fn name_rule(name: &'static str) -> Result<MatchRule<'static>> {
    Ok(MatchRule::builder()
        .msg_type(MsgType::Signal)
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .path("/org/freedesktop/DBus")
        .arg(0, name)
        .build()?)
}

fn notifier_rule(path: &str) -> Result<MatchRule<'static>> {
    crate::mpris::rule("org.freedesktop.DBus.Properties", "PropertiesChanged", path)
}

fn bus_rules() -> Result<Vec<(BusSignal, MatchRule<'static>, usize)>> {
    let (mpris_names, mpris_props, mpris_seeked) = crate::mpris::signal_rules()?;
    let swaync_names = name_rule(dbus::SWAYNC)?;
    let notif_names = name_rule(dnd::NOTIFICATIONS)?;
    let swaync = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .interface(dbus::SWAYNC)
        .path(dbus::SWAYNC_PATH)
        .build()?;
    let dunst = notifier_rule(dnd::DUNST_PATH)?;
    let mako = notifier_rule(dnd::MAKO_PATH)?;
    Ok(vec![
        (BusSignal::Name, mpris_names, 256),
        (BusSignal::Name, swaync_names, 64),
        (BusSignal::Name, notif_names, 64),
        (BusSignal::Properties, mpris_props, 256),
        (BusSignal::Seeked, mpris_seeked, 64),
        (BusSignal::Swaync, swaync, 64),
        (BusSignal::Notifier, dunst, 64),
        (BusSignal::Notifier, mako, 64),
    ])
}

/// Multiplexes MPRIS and notification daemon signals on one thread.
fn watch_bus(d: Shared, conn: Connection) -> Result<()> {
    let signals = dbus::signal_mux(&conn, bus_rules()?)?;
    // Do not disturb may have changed, or its daemon started, before anyone
    // listened.
    {
        let (d, conn) = (d.clone(), conn.clone());
        std::thread::spawn(move || reread_dnd(&d, &conn));
    }
    for (kind, msg) in signals {
        let Ok(msg) = msg else { continue };
        match kind {
            BusSignal::Name => crate::mpris::handle_name(&d, &conn, &msg),
            BusSignal::Properties => crate::mpris::handle_properties(&d, &conn, &msg),
            BusSignal::Seeked => crate::mpris::handle_seeked(&d, &msg),
            BusSignal::Swaync => handle_swaync(&d, &msg),
            BusSignal::Notifier => handle_notifier(&d, &conn, &msg),
        }
    }
    Err(anyhow!("the session bus closed"))
}

/// swaync's do not disturb, from its Subscribe signals.
fn handle_swaync(d: &Shared, msg: &Message) {
    let header = msg.header();
    let member = header.member().map(|m| m.to_string()).unwrap_or_default();
    // SubscribeV2 is (count, dnd, cc_open, inhibited); Subscribe drops
    // the last.
    let args = match member.as_str() {
        "SubscribeV2" => msg
            .body()
            .deserialize::<(u32, bool, bool, bool)>()
            .ok()
            .map(|(n, d, c, i)| vec![n.into(), d.into(), c.into(), i.into()]),
        "Subscribe" => msg
            .body()
            .deserialize::<(u32, bool, bool)>()
            .ok()
            .map(|(n, d, c)| vec![n.into(), d.into(), c.into()]),
        _ => None,
    };
    let dnd = args.and_then(|a| tannoy_core::swaync::dnd_from_signal(&member, &a));
    if let Some(dnd) = dnd {
        set_dnd(d, dnd);
    }
}

/// Telegraph's do not disturb, dunst's pause or mako's modes, from
/// PropertiesChanged (Telegraph and dunst share one path). mako sends only
/// the name of what changed, so its modes are read again on a helper thread,
/// never while this stream waits.
fn handle_notifier(d: &Shared, conn: &Connection, msg: &Message) {
    let Ok((iface, changed, invalidated)) =
        msg.body()
            .deserialize::<(String, HashMap<String, OwnedVariant>, Vec<String>)>()
    else {
        return;
    };
    let props = dbus::props(&changed);
    if let Some(on) = dnd::telegraph_dnd(&iface, &props) {
        set_dnd(d, on);
    } else if let Some(paused) = dnd::dunst_paused(&iface, &props) {
        set_dnd(d, paused);
    } else if dnd::mako_modes_changed(&iface, &props, &invalidated) {
        let d = d.clone();
        let conn = conn.clone();
        std::thread::spawn(move || {
            reread_dnd(&d, &conn);
        });
    }
}

/// A notification daemon said so itself.
fn set_dnd(d: &Shared, dnd: bool) {
    let mut st = d.lock();
    st.m.dnd_said += 1;
    if st.m.set_dnd(dnd) {
        daemon::refresh(d, &mut st);
    }
}

/// Reads do not disturb from whichever notification daemon runs. One that
/// does not answer leaves it as it was, and is asked again a few times. Call
/// it on a helper thread. An answer older than what the daemon has said
/// since is dropped.
pub fn reread_dnd(d: &Shared, conn: &Connection) {
    for wait in [0, 2, 10, 30] {
        std::thread::sleep(Duration::from_secs(wait));
        let (mode, said) = {
            let st = d.lock();
            (st.m.cfg.dnd.mako_mode.clone(), st.m.dnd_said)
        };
        if let Ok(found) = dbus::read_dnd(conn, &mode) {
            let mut st = d.lock();
            let on = found.is_some_and(|(_, on)| on);
            if st.m.dnd_said == said && st.m.set_dnd(on) {
                daemon::refresh(d, &mut st);
            }
            return;
        }
    }
    eprintln!("tannoy: the notification daemon does not answer; do not disturb stays as it was");
}

/// The shares the last daemon saw, when they were still running. Kept in the
/// runtime directory, so a restart or an upgrade in the middle of a share does
/// not show titles in it.
pub struct Resumed {
    /// Which Hyprland reported one.
    hyprland: Option<String>,
    casts: Casts,
}

pub fn shares_at_start(m: &mut Model) -> Resumed {
    let saved = std::fs::read_to_string(paths::share_file())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    // Only if that Hyprland is still there.
    let alive = saved.filter(|i| {
        screencast::sockets()
            .iter()
            .any(|s| screencast::instance(s) == *i && UnixStream::connect(s).is_ok())
    });
    // niri says at once whether that is still so.
    let niri = std::fs::read_to_string(paths::share_file()).is_ok_and(|s| s.trim() == NIRI)
        && bar_anchor::wm::niri_like_socket().is_some();
    m.set_compositor(Seen {
        sharing: alive.is_some() || niri,
        probing: false,
    });
    let casts = match std::fs::read_to_string(paths::cast_file()) {
        Ok(saved) => Casts::resume(saved.trim(), tannoy_core::now()),
        Err(_) => Casts::default(),
    };
    m.set_casts(casts.seen());
    m.set_pipewire(casts.trouble());
    Resumed {
        hyprland: alive,
        casts,
    }
}

/// What the share file says for a cast niri runs, where Hyprland has the
/// name of its instance.
const NIRI: &str = "niri";

/// Remembers (or forgets) that a share runs, for the next daemon.
fn save_share(instance: Option<&str>) {
    let file = paths::share_file();
    let _ = match instance {
        Some(i) => std::fs::write(file, format!("{i}\n")),
        None => std::fs::remove_file(file),
    };
}

/// The same for a cast.
fn save_cast(saved: Option<&str>) {
    let file = paths::cast_file();
    let _ = match saved {
        Some(by) => std::fs::write(file, format!("{by}\n")),
        None => std::fs::remove_file(file),
    };
}

/// Shares and recordings as PipeWire and Logbook have them, on any
/// compositor. PipeWire going away is logged and shown, never taken for an
/// idle screen; the watch connects again on its own.
fn watch_casts(d: Shared, rx: Receiver<WatchUpdate>, mut casts: Casts) {
    loop {
        let got = match casts.deadline() {
            Some(t) => rx.recv_timeout(Duration::from_secs_f64(
                (t - tannoy_core::now()).clamp(0.001, 60.0),
            )),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let (saved, trouble) = (casts.saved(), casts.trouble().map(String::from));
        let now = tannoy_core::now();
        let ended = matches!(got, Err(RecvTimeoutError::Disconnected));
        match got {
            Ok(update) => casts.apply(update, now),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => casts.lost("the PipeWire watch ended"),
        }
        casts.tick(now);
        // On the way out this waits for good: `retire` has the lock, and an
        // ended watch is no news then.
        let mut st = d.lock();
        match casts.trouble() {
            Some(why) if trouble.as_deref() != Some(why) => {
                eprintln!("tannoy: not watching PipeWire for screen shares: {why}");
            }
            None if trouble.is_some() => eprintln!("tannoy: watching PipeWire for screen shares"),
            _ => {}
        }
        if casts.saved() != saved {
            save_cast(casts.saved());
        }
        let changed = st.m.set_casts(casts.seen()) | st.m.set_pipewire(casts.trouble());
        if changed {
            daemon::refresh(&d, &mut st);
        }
        if ended {
            return;
        }
    }
}

/// Tells the model what the compositor's shares came to: titles hide while
/// one runs, as they do for do not disturb.
fn apply_shares(d: &Shared, shares: &Shares, instance: &str) {
    let mut st = d.lock();
    if st.m.compositor.sharing != shares.sharing() {
        save_share(shares.sharing().then_some(instance));
    }
    if st.m.set_compositor(shares.seen()) {
        daemon::refresh(d, &mut st);
    }
}

fn set_share_state(d: &Shared, watch: bool, unsupported: Option<String>) {
    let mut st = d.lock();
    let changed = st.m.set_share_watch(watch) | st.m.set_share_unsupported(unsupported);
    if changed {
        daemon::refresh(d, &mut st);
    }
}

/// The compositor reports no shares; what PipeWire and Logbook see still
/// hides titles.
fn set_unsupported(d: &Shared, reason: String) {
    eprintln!(
        "tannoy: the compositor does not report screen shares ({reason}); titles only hide for those PipeWire or Logbook sees"
    );
    set_share_state(d, false, Some(format!("unsupported: {reason}")));
}

/// What niri says of its casts.
fn set_niri(d: &Shared, sharing: bool) {
    let mut st = d.lock();
    if st.m.compositor.sharing != sharing {
        save_share(sharing.then_some(NIRI));
    }
    let seen = Seen {
        sharing,
        probing: false,
    };
    let changed =
        st.m.set_compositor(seen) | st.m.set_share_watch(true) | st.m.set_share_unsupported(None);
    if changed {
        daemon::refresh(d, &mut st);
    }
}

/// How long to leave a compositor that does not answer alone.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(10);

/// Follows niri's event stream, which says when a cast starts and stops (and,
/// first, which ones run). A niri that goes quiet has not said that nothing
/// is cast, so what it last said stands until it, or another compositor,
/// answers. Returns when niri is not the one to ask any more.
fn watch_niri(d: &Shared) {
    let mut wait = FIRST_RETRY;
    loop {
        if let Ok(mut events) = bar_anchor::wm::CastEvents::open() {
            while let Ok(on) = events.next_active() {
                wait = FIRST_RETRY;
                set_niri(d, on);
            }
        }
        set_share_state(d, false, Some("unknown: niri does not answer".into()));
        std::thread::sleep(wait);
        wait = (wait * 2).min(MAX_RETRY);
        let gone = match screencast::support() {
            screencast::Support::Polled => false,
            screencast::Support::Unknown => bar_anchor::wm::niri_like_socket().is_none(),
            screencast::Support::EventStream | screencast::Support::Unsupported(_) => true,
        };
        if gone {
            return forget_share(d);
        }
    }
}

/// The compositor that reported shares is gone, and they with it.
fn forget_share(d: &Shared) {
    apply_shares(d, &Shares::default(), "");
}

/// Screen shares as the active compositor reports them: niri's event stream
/// or Hyprland's event socket. With no Hyprland this sleeps until one starts;
/// when one goes away it looks for the next, since the daemon outlives it. On
/// unsupported compositors, screen-share detection is marked unsupported
/// explicitly instead of silently reporting not sharing.
fn watch_screencast(d: Shared, resumed: Option<String>) {
    let open = || {
        screencast::sockets()
            .into_iter()
            .find_map(|p| Some((screencast::instance(&p), UnixStream::connect(&p).ok()?)))
    };
    let mut running = resumed;
    let mut warned_unknown = false;
    let mut wait = FIRST_RETRY;
    loop {
        match screencast::support() {
            screencast::Support::Unsupported(reason) => {
                forget_share(&d);
                return set_unsupported(&d, reason);
            }
            screencast::Support::Polled => {
                watch_niri(&d);
                continue;
            }
            // niri is there and does not answer yet: a busy login.
            screencast::Support::Unknown if bar_anchor::wm::niri_like_socket().is_some() => {
                set_share_state(&d, false, Some("unknown: niri does not answer".into()));
                std::thread::sleep(wait);
                wait = (wait * 2).min(MAX_RETRY);
                continue;
            }
            screencast::Support::EventStream | screencast::Support::Unknown => {}
        }
        if let Some((instance, stream)) = open() {
            warned_unknown = false;
            // Cut off from the same Hyprland in the middle of a share: its
            // end may have been missed. Another one starts with none.
            let shares = if running.as_deref() == Some(&instance) {
                Shares::resume(tannoy_core::now())
            } else {
                Shares::default()
            };
            apply_shares(&d, &shares, &instance);
            set_share_state(&d, true, None);
            let shares = read_shares(&d, stream, shares, &instance);
            running = shares.sharing().then_some(instance);
            set_share_state(
                &d,
                false,
                Some("unknown: disconnected from Hyprland".into()),
            );
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        // Hyprland is gone, and the share with it.
        if running.take().is_some() {
            forget_share(&d);
        }
        set_share_state(
            &d,
            false,
            Some("unknown: no Hyprland compositor detected".into()),
        );
        if !warned_unknown {
            eprintln!(
                "tannoy: no Hyprland event socket found; until Hyprland answers, titles only hide for the screen shares PipeWire or Logbook sees"
            );
            warned_unknown = true;
        }
        let Some(dir) = screencast::hypr_dir() else {
            return;
        };
        if !crate::watch::wait_for_child(&dir, || open().is_some()) {
            return;
        }
        // A new one makes its directory a moment before its socket.
        for _ in 0..20 {
            if open().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// True when a raw Hyprland event line is a `screencast>>` event (as opposed
/// to `screencastv2>>`, `activewindow>>`, etc.).
fn is_screencast_line(line: &[u8]) -> bool {
    line.starts_with(b"screencast>>")
}

/// Reads one event socket until it ends. Lines are bytes: Hyprland cuts long
/// ones (window titles) at 1024 bytes, in the middle of a character or not.
fn read_shares(d: &Shared, stream: UnixStream, shares: Shares, instance: &str) -> Shares {
    let mut reader = BufReader::new(stream);
    read_shares_with(
        &mut reader,
        |r, wait| r.get_ref().set_read_timeout(wait).is_ok(),
        tannoy_core::now,
        shares,
        |s| apply_shares(d, s, instance),
    )
}

fn read_shares_with<R: BufRead>(
    reader: &mut R,
    mut set_timeout: impl FnMut(&R, Option<Duration>) -> bool,
    mut now: impl FnMut() -> f64,
    mut shares: Shares,
    mut apply: impl FnMut(&Shares),
) -> Shares {
    let mut line = vec![];
    let mut last_timeout: Option<Duration> = None;
    let mut last_state = (shares.sharing(), shares.probing());
    loop {
        let wait = shares
            .deadline()
            .map(|t| Duration::from_secs_f64((t - now()).clamp(0.001, 60.0)));
        if wait.is_some() || last_timeout.is_some() {
            if !set_timeout(reader, wait) {
                return shares;
            }
            last_timeout = wait;
        }
        // What was read of a line before the timeout stays in `line`.
        let mut dirty = false;
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return shares,
            Ok(_) => {
                if is_screencast_line(&line) {
                    shares.apply(&String::from_utf8_lossy(&line), now());
                    dirty = true;
                }
                line.clear();
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return shares,
        }
        if let Some(deadline) = shares.deadline() {
            let t = now();
            if t >= deadline {
                shares.tick(t);
                dirty = true;
            }
        }
        if dirty {
            let state = (shares.sharing(), shares.probing());
            if state != last_state {
                last_state = state;
                apply(&shares);
            }
        }
    }
}

/// Sends `SIGRTMIN+n` to every waybar of this user that handles it, so
/// its image module runs `tannoy art` again.
pub fn signal_waybar(n: u8) {
    if n == 0 {
        return;
    }
    let sig = libc::SIGRTMIN() + n as i32;
    let uid = unsafe { libc::getuid() };
    for (pid, status) in tannoy_core::proc::find(std::path::Path::new("/proc"), "waybar", uid) {
        if tannoy_core::proc::catches(&status, sig) {
            unsafe {
                libc::kill(pid, sig);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn name_owner_rules_are_filtered_and_merged() {
        let rules = bus_rules().unwrap();
        let names: Vec<_> = rules
            .iter()
            .filter(|(k, _, _)| *k == BusSignal::Name)
            .map(|(_, r, _)| r)
            .collect();
        assert_eq!(names.len(), 3);
        assert!(
            names
                .iter()
                .all(|r| r.arg0ns().is_some() || !r.args().is_empty()),
            "every NameOwnerChanged rule must be filtered"
        );
        assert!(
            names
                .iter()
                .any(|r| r.arg0ns().map(|s| s.as_str()) == Some("org.mpris.MediaPlayer2"))
        );
        assert!(names.iter().any(|r| {
            r.args()
                .iter()
                .any(|(i, v)| *i == 0 && v.as_str() == dbus::SWAYNC)
        }));
        assert!(names.iter().any(|r| {
            r.args()
                .iter()
                .any(|(i, v)| *i == 0 && v.as_str() == dnd::NOTIFICATIONS)
        }));
    }

    #[test]
    fn read_shares_skips_unrelated_lines() {
        let mut input =
            b"workspace>>2\nactivewindow>>kitty,~\nscreencastv2>>1,monitor,DP-1\n".to_vec();
        input.extend_from_slice(b"windowtitlev2>>1,\xe3\x81\n");
        let mut timeouts = 0;
        let mut clocks = 0;
        let mut applies = 0;
        let shares = read_shares_with(
            &mut Cursor::new(input),
            |_, _| {
                timeouts += 1;
                true
            },
            || {
                clocks += 1;
                1.0
            },
            Shares::default(),
            |_| applies += 1,
        );
        assert!(!shares.sharing());
        assert_eq!((timeouts, clocks, applies), (0, 0, 0));
    }

    #[test]
    fn read_shares_tracks_transitions_and_resets_timeout() {
        let data = b"screencast>>1,monitor\nscreencast>>1,monitor\nscreencast>>0,monitor\nscreencast>>0,monitor\n";
        let mut timeouts = vec![];
        let mut states = vec![];
        let t = 10.0;
        let shares = read_shares_with(
            &mut Cursor::new(&data[..]),
            |_, w| {
                timeouts.push(w);
                true
            },
            || t,
            Shares::default(),
            |s| states.push((s.sharing(), s.probing())),
        );
        assert!(shares.sharing());
        assert_eq!(states, vec![(true, false)]);
        assert_eq!(timeouts.len(), 1);
        assert!(timeouts[0].is_some());

        // Ending a share through hold and probe clears the read timeout back to None.
        let clock = std::rc::Rc::new(std::cell::Cell::new(10.0));
        let mut timeouts = vec![];
        let mut states = vec![];
        struct HoldThenProbe {
            step: usize,
            clock: std::rc::Rc<std::cell::Cell<f64>>,
        }
        impl BufRead for HoldThenProbe {
            fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
                Ok(b"")
            }
            fn consume(&mut self, _amt: usize) {}
            fn read_until(&mut self, _byte: u8, buf: &mut Vec<u8>) -> std::io::Result<usize> {
                self.step += 1;
                match self.step {
                    1 => {
                        let line = b"screencast>>0,monitor\n";
                        buf.extend_from_slice(line);
                        Ok(line.len())
                    }
                    2 => {
                        self.clock.set(10.0 + screencast::FIRST_HOLD);
                        Err(std::io::Error::from(ErrorKind::TimedOut))
                    }
                    3 => {
                        self.clock
                            .set(10.0 + screencast::FIRST_HOLD + screencast::PROBE);
                        Err(std::io::Error::from(ErrorKind::TimedOut))
                    }
                    _ => Ok(0),
                }
            }
        }
        impl std::io::Read for HoldThenProbe {
            fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
                Ok(0)
            }
        }
        let mut reader = HoldThenProbe {
            step: 0,
            clock: clock.clone(),
        };
        let shares = read_shares_with(
            &mut reader,
            |_, w| {
                timeouts.push(w);
                true
            },
            || clock.get(),
            Shares::default(),
            |s| states.push((s.sharing(), s.probing())),
        );
        assert!(!shares.sharing());
        assert_eq!(states, vec![(true, false), (true, true), (false, false)]);
        assert_eq!(timeouts.last().copied(), Some(None));
    }
}
