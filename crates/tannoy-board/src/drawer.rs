//! The drawer: the cover, the track, a scrub bar, the controls, the
//! players to pick from and the output device. While do not disturb or a
//! screen share hides titles it says which and keeps only the controls.

use crate::cover::{COVER_CACHE_CAP, COVER_SIZE, Cover, CoverCache, DecodedCover};
use bar_anchor::Anchor;
use bar_anchor::drawer::{Close, Drawer, Opening, Options, Presence, ToggleAction};
use bar_anchor::keys::{self, Nav, NavKeys};
use bar_anchor::link::Link;
use bar_anchor::widgets::{self, Footer, Header, Notice, Tone, label, wrapped};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tannoy_core::audio::Sink;
use tannoy_core::config::Config;
use tannoy_core::model::{Player, Snapshot, Status};
use tannoy_core::protocol::{Event, Request};
use tannoy_core::text::clock;

pub enum Msg {
    /// Another app's drawer opened: close this one.
    OtherDrawerOpened,
    /// The daemon's subscription: up again, an event, or gone (a crash, a
    /// restart).
    Link(Link<Event>),
    /// The config changed.
    ConfigChanged,
    /// The default output device, read off the main thread.
    Sink(Option<Sink>),
    /// A cover decoded and downscaled off the main thread.
    Cover {
        seq: u64,
        path: String,
        target: i32,
        decoded: Option<DecodedCover>,
    },
    /// A command the user gave failed ("Chrome has no next track").
    Error(String),
}

const PLAY: &str = "\u{f040a}";
const PAUSE: &str = "\u{f03e4}";
const PREV: &str = "\u{f04ae}";
const NEXT: &str = "\u{f04ad}";
const MUSIC: &str = "\u{f075a}";
// Shuffle and repeat are dim while off and take the accent while on.
const SHUFFLE: &str = "\u{f049d}";
const REPEAT: &str = "\u{f0456}";
const REPEAT_ONE: &str = "\u{f0458}";
const SPEAKER: &str = "\u{f04c3}";
const SPEAKER_BT: &str = "\u{f00af}";

/// Glyphs for the podcast skip buttons, by how far they jump.
fn skip_glyphs(secs: u32) -> (String, String) {
    match secs {
        5 => ("\u{f11f9}".into(), "\u{f11f8}".into()),
        10 => ("\u{f0d2a}".into(), "\u{f0d71}".into()),
        15 => ("\u{f1946}".into(), "\u{f193a}".into()),
        30 => ("\u{f0d96}".into(), "\u{f0d06}".into()),
        n => (format!("\u{f045f} {n}"), format!("{n} \u{f0211}")),
    }
}

/// Tannoy's own widgets, over bar-anchor's look.
const APP_CSS: &str = include_str!("style.css");

/// How long after a drag the scrub bar ignores the daemon's position, so
/// it does not jump back before the player catches up.
const SCRUB_HOLD: Duration = Duration::from_millis(1500);

fn glyph_button(text: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.set_focus_on_click(false);
    describe(&b, tip);
    b
}

/// The tooltip, and the name a screen reader reads instead of the glyph.
fn describe(w: &impl IsA<gtk::Widget>, tip: &str) {
    w.set_tooltip_text(Some(tip));
    w.upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(tip)]);
}

/// Sends a command the user gave, and reports its error back to the drawer
/// so a button that cannot work says why instead of doing nothing.
fn send_with(tx: &async_channel::Sender<Msg>, req: Request) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let error = match tannoy_core::protocol::request(&req) {
            Ok(r) => r.error,
            Err(e) => Some(format!("{e:#}")),
        };
        if let Some(e) = error {
            let _ = tx.send_blocking(Msg::Error(e));
        }
    });
}

/// How long a command's error stays in the notice line.
const ERROR_FOR: Duration = Duration::from_secs(4);

fn set_active(w: &impl IsA<gtk::Widget>, on: bool) {
    if on {
        w.add_css_class("active");
    } else {
        w.remove_css_class("active");
    }
}

/// The lamp's color for a state, the same as in the bar: playing is frost
/// (the suite's color for sound), hidden is a heads up, and paused is as dim
/// as nothing playing.
fn tone(state: &str) -> widgets::Status {
    match state {
        "playing" => widgets::Status::Frost,
        "hidden" => widgets::Status::Caution,
        _ => widgets::Status::Idle,
    }
}

/// Total wall-clock budget for a `read_sink` (`inspect` + `get-volume`) call.
const WPCTL_TIMEOUT: Duration = Duration::from_secs(2);
/// Prevents overlapping `wpctl` invocations from piling up if PipeWire hangs.
static SINK_BUSY: AtomicBool = AtomicBool::new(false);

struct BusyGuard(&'static AtomicBool);

impl BusyGuard {
    fn try_acquire(flag: &'static AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| BusyGuard(flag))
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Runs `cmd` with a hard timeout, bounded stdout capture and zombie reaping.
fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Option<String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        let _ = stdout.take(64 * 1024).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let wait = deadline
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(50));
                let bytes = rx.recv_timeout(wait).ok()?;
                return Some(String::from_utf8_lossy(&bytes).into_owned());
            }
            Ok(None) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(left.min(Duration::from_millis(25)));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Reads the default sink with wpctl. Runs on a helper thread.
fn read_sink() -> Option<Sink> {
    let deadline = Instant::now() + WPCTL_TIMEOUT;
    let run = |args: &[&str]| {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let mut cmd = Command::new("wpctl");
        cmd.args(args);
        run_with_timeout(cmd, left)
    };
    let mut sink = tannoy_core::audio::parse_inspect(&run(&["inspect", "@DEFAULT_AUDIO_SINK@"])?);
    if let Some((v, muted)) = run(&["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .as_deref()
        .and_then(tannoy_core::audio::parse_volume)
    {
        sink.volume = Some(v);
        sink.muted = muted;
    }
    (!sink.name.is_empty()).then_some(sink)
}

fn should_tick(open: bool, hidden: bool, status: Option<Status>) -> bool {
    open && !hidden && status == Some(Status::Playing)
}

/// What a button does.
type Action = Box<dyn Fn(&Rc<Board>)>;

pub struct Board {
    /// The window, its placement, the open motion and the click outside.
    drawer: Rc<Drawer>,
    #[cfg(test)]
    panel: gtk::Box,
    tx: async_channel::Sender<Msg>,
    snap: RefCell<Option<Snapshot>>,
    cfg: RefCell<Config>,

    header: Header,
    /// A command's error for a few seconds, over a config problem.
    notice: Notice,

    now: gtk::Stack,
    art_slot: gtk::Stack,
    art: Cover,
    art_path: RefCell<Option<String>>,
    art_target: Cell<i32>,
    cover_cache: RefCell<CoverCache<(String, i32), gdk::Texture>>,
    cover_gen: Cell<u64>,
    cover_loading: Cell<bool>,
    cover_pending: RefCell<Option<(u64, String, i32)>>,
    kind: gtk::Label,
    title: gtk::Label,
    artist: gtk::Label,
    album: gtk::Label,
    scale: gtk::Scale,
    pos: gtk::Label,
    len: gtk::Label,
    /// When the user last moved the scrub bar.
    scrubbed: Cell<Option<Instant>>,
    /// A seek waiting for the drag to settle.
    seek_to: Cell<Option<f64>>,
    seek_timer: RefCell<Option<glib::SourceId>>,
    /// 4 Hz position update timer, active only while open, visible and playing.
    tick_timer: RefCell<Option<glib::SourceId>>,
    /// Set while the scrub bar is updated from the daemon, so that update
    /// is not taken for a drag.
    updating: Cell<bool>,

    controls: gtk::Box,
    back: gtk::Button,
    prev: gtk::Button,
    play: gtk::Button,
    next: gtk::Button,
    fwd: gtk::Button,
    shuffle: gtk::Button,
    repeat: gtk::Button,

    players_label: gtk::Label,
    players_aside: gtk::Label,
    players: gtk::Box,
    players_sig: RefCell<String>,

    out_card: gtk::Box,
    out_icon: gtk::Label,
    out_name: gtk::Label,
    out_btn: gtk::Button,
    /// Why the hidden card shows: do not disturb or a screen share.
    hidden_why: gtk::Label,
}

impl Board {
    pub fn new(app: &gtk::Application, tx: async_channel::Sender<Msg>) -> Rc<Board> {
        let (cfg, _) = Config::load();

        // ---- header
        let header = Header::new("TANNOY");
        header.set_tone(widgets::Status::Idle, "idle");
        let notice = Notice::new();

        // ---- the track
        let art = Cover::new(COVER_SIZE, 8.0);
        art.add_css_class("art");
        let none = label(MUSIC, &["art-none"]);
        none.set_xalign(0.5);
        none.set_size_request(COVER_SIZE, COVER_SIZE);
        let art_slot = gtk::Stack::new();
        art_slot.add_named(&art, Some("art"));
        art_slot.add_named(&none, Some("none"));
        art_slot.set_visible_child_name("none");
        art_slot.set_valign(gtk::Align::Start);
        art_slot.set_hhomogeneous(true);
        art_slot.set_vhomogeneous(true);

        let kind = label("", &["kind"]);
        let title = wrapped("", &["title"], Some(3));
        title.set_max_width_chars(1);
        title.set_hexpand(true);
        title.set_halign(gtk::Align::Fill);
        let artist = label("", &["artist"]);
        artist.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let album = label("", &["album"]);
        album.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let info = gtk::Box::new(gtk::Orientation::Vertical, 3);
        info.set_hexpand(true);
        info.set_valign(gtk::Align::Center);
        info.append(&kind);
        info.append(&title);
        info.append(&artist);
        info.append(&album);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        top.append(&art_slot);
        top.append(&info);

        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        scale.set_draw_value(false);
        scale.add_css_class("scrub");
        scale.set_hexpand(true);
        scale.update_property(&[gtk::accessible::Property::Label("Position")]);
        let pos = label("0:00", &["time"]);
        let len = label("", &["time"]);
        len.set_hexpand(true);
        len.set_xalign(1.0);
        let times = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        times.append(&pos);
        times.append(&len);
        let track = gtk::Box::new(gtk::Orientation::Vertical, 4);
        track.add_css_class("track");
        track.append(&top);
        track.append(&scale);
        track.append(&times);

        // ---- hidden by do not disturb or a screen share
        let hidden = gtk::Box::new(gtk::Orientation::Vertical, 6);
        hidden.add_css_class("card");
        hidden.add_css_class("hidden");
        let hrow = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let hl = label("HIDDEN", &["section", "head"]);
        hl.set_hexpand(true);
        hrow.append(&hl);
        let hidden_why = label("DO NOT DISTURB IS ON", &["section"]);
        hrow.append(&hidden_why);
        hidden.append(&hrow);
        let htext = wrapped(
            "The title and cover stay off the bar while do not disturb is on or the screen is shared. The controls still work.",
            &[],
            None,
        );
        htext.set_max_width_chars(1);
        htext.set_hexpand(true);
        htext.set_halign(gtk::Align::Fill);
        hidden.append(&htext);

        // ---- nothing playing
        let empty = gtk::Box::new(gtk::Orientation::Vertical, 6);
        empty.add_css_class("card");
        let et = wrapped(
            "Nothing is playing. Spotify, a browser tab or any MPRIS player shows up here as soon as it starts.",
            &[],
            None,
        );
        et.set_max_width_chars(1);
        et.set_hexpand(true);
        et.set_halign(gtk::Align::Fill);
        empty.append(&et);

        let now = gtk::Stack::new();
        now.set_hhomogeneous(false);
        now.set_vhomogeneous(false);
        now.set_interpolate_size(true);
        now.set_transition_type(gtk::StackTransitionType::Crossfade);
        now.set_transition_duration(160);
        now.add_named(&track, Some("track"));
        now.add_named(&hidden, Some("hidden"));
        now.add_named(&empty, Some("empty"));

        // ---- controls
        let (b15, f15) = skip_glyphs(cfg.drawer.skip);
        let back = glyph_button(&b15, &format!("Back {} seconds", cfg.drawer.skip));
        back.add_css_class("skip");
        let prev = glyph_button(PREV, "Previous");
        let play = glyph_button(PLAY, "Play or pause");
        play.add_css_class("primary");
        let next = glyph_button(NEXT, "Next");
        let fwd = glyph_button(&f15, &format!("Forward {} seconds", cfg.drawer.skip));
        fwd.add_css_class("skip");
        // Shown only for players that have them.
        let shuffle = glyph_button(SHUFFLE, "Shuffle");
        shuffle.add_css_class("mode");
        let repeat = glyph_button(REPEAT, "Repeat");
        repeat.add_css_class("mode");
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        controls.add_css_class("controls");
        controls.set_halign(gtk::Align::Center);
        for b in [&shuffle, &back, &prev, &play, &next, &fwd, &repeat] {
            controls.append(b);
        }

        // ---- players
        let prow = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let players_label = label("PLAYERS", &["section"]);
        players_label.set_hexpand(true);
        let players_aside = label("", &["section"]);
        prow.append(&players_label);
        prow.append(&players_aside);
        let players = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        players.add_css_class("players");
        let pbox = gtk::Box::new(gtk::Orientation::Vertical, 6);
        pbox.append(&prow);
        pbox.append(&players);

        // ---- output
        let out_card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        out_card.add_css_class("card");
        out_card.append(&label("OUTPUT", &["section"]));
        let orow = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let out_icon = label(SPEAKER, &["output-icon"]);
        let out_name = label("", &[]);
        out_name.set_hexpand(true);
        out_name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let out_btn = gtk::Button::with_label("Change");
        out_btn.add_css_class("flat-chip");
        out_btn.set_focus_on_click(false);
        out_btn.set_valign(gtk::Align::Center);
        orow.append(&out_icon);
        orow.append(&out_name);
        orow.append(&out_btn);
        out_card.append(&orow);

        let foot = Footer::new();
        foot.set_hints(&[
            ("Space", "play/pause"),
            ("\u{2190}/\u{2192}", "seek"),
            ("Esc", "close"),
        ]);

        let panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
        panel.add_css_class("panel");
        panel.append(&header.root);
        panel.append(notice.widget());
        panel.append(&now);
        panel.append(&controls);
        panel.append(&pbox);
        panel.append(&out_card);
        panel.append(foot.widget());

        let drawer = Drawer::new(
            app,
            &panel,
            Options {
                width: cfg.drawer.width,
                max_height: cfg.drawer.max_height,
                gap: cfg.drawer.gap,
                ..Options::new("tannoy", "Tannoy")
            },
        );
        // The suite's look; the drawer no longer follows the bar's.
        bar_anchor::look::install(
            drawer.window(),
            "tannoy",
            APP_CSS,
            Some(tannoy_core::paths::style_file()),
        );
        bar_anchor::look::set_font(cfg.theme.font.as_deref());
        let d = Rc::new(Board {
            drawer,
            #[cfg(test)]
            panel,
            tx,
            snap: RefCell::new(None),
            cfg: RefCell::new(cfg),
            header,
            notice,
            now,
            art_slot,
            art,
            art_path: RefCell::new(None),
            art_target: Cell::new(0),
            cover_cache: RefCell::new(CoverCache::new(COVER_CACHE_CAP)),
            cover_gen: Cell::new(0),
            cover_loading: Cell::new(false),
            cover_pending: RefCell::new(None),
            kind,
            title,
            artist,
            album,
            scale,
            pos,
            len,
            scrubbed: Cell::new(None),
            seek_to: Cell::new(None),
            seek_timer: RefCell::new(None),
            tick_timer: RefCell::new(None),
            updating: Cell::new(false),
            controls,
            back,
            prev,
            play,
            next,
            fwd,
            shuffle,
            repeat,
            players_label,
            players_aside,
            players,
            players_sig: RefCell::new(String::new()),
            out_card,
            out_icon,
            out_name,
            out_btn,
            hidden_why,
        });
        d.connect();
        d
    }

    fn connect(self: &Rc<Self>) {
        {
            // A click on the cover brings the player forward. The drawer
            // closes first, since it holds the keyboard. A player that
            // cannot raise says so in the notice line instead.
            let click = gtk::GestureClick::new();
            let w = Rc::downgrade(self);
            click.connect_released(move |_, _, _, _| {
                let Some(d) = w.upgrade() else { return };
                let can = d.active().is_some_and(|p| p.can_raise);
                if can {
                    d.hide();
                }
                d.send(Request::Raise);
            });
            self.art_slot.add_controller(click);
        }
        // The daemon reads positions only while the drawer is open, so it
        // hears each open and close, and again after it comes back.
        self.drawer.set_presence(Presence::new(|open| {
            let _ = tannoy_core::protocol::request(&Request::BoardVisible { visible: open });
        }));
        // Stop the 4 Hz tick and drop pending cover decodes on close; release
        // the displayed texture and cache once the hide animation finishes.
        {
            let w = Rc::downgrade(self);
            self.drawer.on_close(move |_| {
                if let Some(d) = w.upgrade() {
                    d.stop_tick();
                    d.cover_gen.set(d.cover_gen.get().wrapping_add(1));
                    d.cover_pending.borrow_mut().take();
                    d.art_path.borrow_mut().take();
                    d.art_target.set(0);
                }
            });
        }
        {
            let w = Rc::downgrade(self);
            self.drawer.on_hidden(move || {
                if let Some(d) = w.upgrade()
                    && !d.drawer.is_open()
                {
                    d.clear_cover();
                }
            });
        }
        {
            let w = Rc::downgrade(self);
            self.art.connect_scale_factor_notify(move |_| {
                if let Some(d) = w.upgrade()
                    && d.drawer.is_open()
                {
                    d.render();
                }
            });
        }
        let skip = |d: &Rc<Board>, sign: f64| {
            let secs = d.cfg.borrow().drawer.skip as f64;
            d.send(Request::Seek {
                offset: sign * secs,
            });
        };
        let bind = |b: &gtk::Button, f: Action| {
            let w = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(d) = w.upgrade() {
                    f(&d);
                }
            });
        };
        bind(&self.back, Box::new(move |d| skip(d, -1.0)));
        bind(&self.fwd, Box::new(move |d| skip(d, 1.0)));
        bind(&self.prev, Box::new(|d| d.send(Request::Previous)));
        bind(&self.next, Box::new(|d| d.send(Request::Next)));
        bind(&self.play, Box::new(|d| d.send(Request::PlayPause)));
        bind(
            &self.shuffle,
            Box::new(|d| d.send(Request::Shuffle { on: None })),
        );
        bind(
            &self.repeat,
            Box::new(|d| d.send(Request::Loop { status: None })),
        );
        bind(&self.out_btn, Box::new(|d| d.change_output()));
        {
            let w = Rc::downgrade(self);
            self.scale.connect_change_value(move |_, _, value| {
                if let Some(d) = w.upgrade()
                    && !d.updating.get()
                {
                    d.scrub(value);
                }
                glib::Propagation::Proceed
            });
        }
        {
            // Before the focused widget: the scrub bar would take the arrows
            // and a button would take Space. Tab and Enter still reach them.
            let w = Rc::downgrade(self);
            keys::attach(self.drawer.window(), move |press| match w.upgrade() {
                Some(d) => d.key(press),
                None => glib::Propagation::Proceed,
            });
        }
    }

    /// What everything that must work on the way out (a SIGTERM) needs:
    /// the drawer, which gives the mouse binds back.
    pub fn drawer(&self) -> &Rc<Drawer> {
        &self.drawer
    }

    /// True when no deferred UI action prevents exiting while idle.
    pub fn can_idle_exit(&self) -> bool {
        self.seek_timer.borrow().is_none()
    }

    pub fn handle(self: &Rc<Self>, msg: Msg) {
        match msg {
            Msg::OtherDrawerOpened => {
                self.drawer.close(Close::OtherDrawer);
            }
            // A daemon that just came back thinks the drawer is closed.
            Msg::Link(Link::Up) => self.drawer.reconnected(),
            Msg::Link(Link::Down) => {
                // Nothing says what may be shown until the next snapshot.
                self.snap.borrow_mut().take();
                if self.drawer.is_open() {
                    self.render();
                }
            }
            Msg::Link(Link::Event(e)) => self.event(e),
            Msg::ConfigChanged => {
                let cfg = match Config::load() {
                    (cfg, None) => cfg,
                    // The notice says so; the last good one stays.
                    _ => self.cfg.borrow().clone(),
                };
                bar_anchor::look::set_font(cfg.theme.font.as_deref());
                self.drawer
                    .set_geometry(cfg.drawer.width, cfg.drawer.max_height, cfg.drawer.gap);
                let (b, f) = skip_glyphs(cfg.drawer.skip);
                self.back.set_label(&b);
                self.fwd.set_label(&f);
                *self.cfg.borrow_mut() = cfg;
                if self.drawer.is_open() {
                    self.render();
                }
            }
            Msg::Sink(sink) => self.render_sink(sink),
            Msg::Cover {
                seq,
                path,
                target,
                decoded,
            } => self.on_cover_decoded(seq, path, target, decoded),
            Msg::Error(e) => self.flash_error(e),
        }
    }

    fn event(self: &Rc<Self>, e: Event) {
        match e {
            Event::Snapshot { snapshot } => {
                *self.snap.borrow_mut() = Some(*snapshot);
                if self.drawer.is_open() {
                    self.render();
                }
            }
            Event::Show { anchor } => self.show(anchor),
            Event::Toggle { anchor } => match self.drawer.toggle(true) {
                ToggleAction::Hide => self.hide(),
                ToggleAction::Open | ToggleAction::Switch => self.show(anchor),
                ToggleAction::Ignore => {}
            },
            Event::Hide => self.hide(),
            // The daemon is restarting or was upgraded; it starts the new
            // drawer the next time one is asked for. Its mouse binds are
            // Hyprland's, not this process's: exit gives them back first, or
            // they would outlive it.
            Event::Quit => self.drawer.exit(0),
        }
    }

    fn send(&self, req: Request) {
        send_with(&self.tx, req);
    }

    /// Shows a command's error for a few seconds.
    fn flash_error(&self, text: String) {
        self.notice.flash(&text, Tone::Error, ERROR_FOR);
    }

    /// The notice line under a command's error: a broken config, else
    /// nothing.
    fn render_notice(&self) {
        let config = self
            .snap
            .borrow()
            .as_ref()
            .and_then(|s| s.config_error.clone())
            .map(|e| format!("Config problem, not applied: {e}"));
        self.notice
            .set_standing(config.as_deref().map(|e| (e, Tone::Error)));
    }

    /// Esc closes (bar-anchor's convention); the rest are Tannoy's own. The
    /// letters and Space act once per press, the arrows repeat while held.
    fn key(self: &Rc<Self>, press: keys::Press) -> glib::Propagation {
        if press.nav(NavKeys::default()) == Some(Nav::Close) {
            self.drawer.close(Close::Escape);
            return glib::Propagation::Stop;
        }
        match press.key {
            gdk::Key::space | gdk::Key::k => self.send(Request::PlayPause),
            gdk::Key::Left | gdk::Key::j => self.send(Request::Seek { offset: -5.0 }),
            gdk::Key::Right | gdk::Key::l => self.send(Request::Seek { offset: 5.0 }),
            gdk::Key::n => self.send(Request::Next),
            gdk::Key::p => self.send(Request::Previous),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn show(self: &Rc<Self>, anchor: Option<Anchor>) {
        if self.drawer.open(anchor, |_| self.render()) == Opening::Fresh {
            self.refresh_sink();
        }
    }

    fn hide(self: &Rc<Self>) {
        self.drawer.close(Close::Asked);
    }

    fn refresh_sink(&self) {
        let Some(guard) = BusyGuard::try_acquire(&SINK_BUSY) else {
            return;
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _guard = guard;
            let _ = tx.send_blocking(Msg::Sink(read_sink()));
        });
    }

    /// Runs the output command with the drawer closed (it usually opens a
    /// picker that needs the keyboard), then reads the device again.
    fn change_output(self: &Rc<Self>) {
        let Some(cmd) = self.cfg.borrow().runnable_output_command() else {
            return;
        };
        self.hide();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = Command::new("sh")
                .arg("-c")
                .arg(&cmd)
                .stdin(Stdio::null())
                .status();
            if let Some(_guard) = BusyGuard::try_acquire(&SINK_BUSY) {
                let _ = tx.send_blocking(Msg::Sink(read_sink()));
            }
        });
    }

    fn render_sink(&self, sink: Option<Sink>) {
        let has_cmd = self.cfg.borrow().runnable_output_command().is_some();
        self.out_btn.set_visible(has_cmd);
        match sink {
            Some(s) => {
                self.out_card.set_visible(true);
                self.out_icon
                    .set_label(if s.bluetooth { SPEAKER_BT } else { SPEAKER });
                let mut text = s.name.clone();
                if let Some(v) = s.volume {
                    text.push_str(&format!(" \u{b7} {:.0}%", v * 100.0));
                }
                if s.muted {
                    text.push_str(" \u{b7} muted");
                }
                self.out_name.set_label(&text);
            }
            None => self.out_card.set_visible(has_cmd),
        }
    }

    /// The user dragged or clicked the scrub bar: seek once it settles.
    fn scrub(self: &Rc<Self>, value: f64) {
        self.scrubbed.set(Some(Instant::now()));
        self.seek_to.set(Some(value));
        self.pos.set_label(&clock((value.max(0.0) * 1e6) as u64));
        if let Some(id) = self.seek_timer.borrow_mut().take() {
            id.remove();
        }
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(120), move || {
            let Some(d) = w.upgrade() else { return };
            d.seek_timer.borrow_mut().take();
            if let Some(v) = d.seek_to.take() {
                d.send(Request::SetPosition {
                    position: v.max(0.0),
                });
            }
        });
        *self.seek_timer.borrow_mut() = Some(id);
    }

    fn active(&self) -> Option<Player> {
        self.snap.borrow().as_ref()?.active_player().cloned()
    }

    /// Moves the scrub bar and the clock between the daemon's readings.
    fn tick(&self) {
        let Some(p) = self.active() else { return };
        if self
            .scrubbed
            .get()
            .is_some_and(|t| t.elapsed() < SCRUB_HOLD)
        {
            return;
        }
        let now = tannoy_core::now();
        let at = p.position_now(now);
        self.pos.set_label(&clock(at));
        if let Some(len) = p.track.length {
            self.updating.set(true);
            self.scale.set_range(0.0, (len as f64 / 1e6).max(1.0));
            self.scale.set_value(at as f64 / 1e6);
            self.updating.set(false);
        }
    }

    fn stop_tick(&self) {
        if let Some(src) = self.tick_timer.borrow_mut().take() {
            src.remove();
        }
    }

    fn sync_tick(self: &Rc<Self>) {
        let hidden = self.snap.borrow().as_ref().is_some_and(|s| s.hidden);
        let want = should_tick(
            self.drawer.is_open(),
            hidden,
            self.active().map(|p| p.status),
        );
        if want {
            let mut slot = self.tick_timer.borrow_mut();
            if slot.is_none() {
                let w = Rc::downgrade(self);
                *slot = Some(glib::timeout_add_local(
                    Duration::from_millis(250),
                    move || {
                        let Some(d) = w.upgrade() else {
                            return glib::ControlFlow::Break;
                        };
                        let hidden = d.snap.borrow().as_ref().is_some_and(|s| s.hidden);
                        if !should_tick(d.drawer.is_open(), hidden, d.active().map(|p| p.status)) {
                            d.tick_timer.borrow_mut().take();
                            return glib::ControlFlow::Break;
                        }
                        d.tick();
                        glib::ControlFlow::Continue
                    },
                ));
            }
        } else {
            self.stop_tick();
        }
    }

    fn render(self: &Rc<Self>) {
        let snap = self.snap.borrow();
        let Some(s) = snap.as_ref() else {
            self.header.set_sub("waiting for the daemon");
            self.show_page("empty");
            self.controls.set_visible(false);
            drop(snap);
            self.sync_tick();
            return;
        };
        let cfg = self.cfg.borrow();
        self.render_notice();

        let active = s
            .active_player()
            .filter(|p| p.status != Status::Stopped || !p.track.is_empty());
        let n = s.players.len();
        let count = match n {
            0 => "no players".to_string(),
            1 => "1 player".to_string(),
            n => format!("{n} players"),
        };
        self.header.set_sub(&match active {
            Some(p) => format!("{} \u{b7} {count}", p.name),
            None => count,
        });

        let state = match active {
            None => "idle",
            Some(_) if s.hidden => "hidden",
            Some(p) => match p.status {
                Status::Playing => "playing",
                Status::Paused => "paused",
                Status::Stopped => "idle",
            },
        };
        self.header.set_tone(
            tone(state),
            match state {
                "playing" => "playing",
                "paused" => "paused",
                "hidden" => "hidden",
                _ => "idle",
            },
        );

        match active {
            None => {
                self.show_page("empty");
                self.controls.set_visible(false);
            }
            Some(p) => {
                self.controls.set_visible(true);
                if s.hidden {
                    self.hidden_why
                        .set_label(&s.hidden_reason(&cfg).to_uppercase());
                    self.show_page("hidden");
                } else {
                    self.render_track(p, s);
                    self.show_page("track");
                }
                self.render_controls(p, &cfg);
            }
        }
        self.render_players(s);
        drop(cfg);
        drop(snap);
        self.tick();
        self.sync_tick();
    }

    fn clear_art_display(&self) {
        self.cover_gen.set(self.cover_gen.get().wrapping_add(1));
        self.cover_pending.borrow_mut().take();
        self.art.set_texture(None);
        self.art_path.borrow_mut().take();
        self.art_target.set(0);
        self.art_slot.set_visible_child_name("none");
    }

    fn clear_cover(&self) {
        self.clear_art_display();
        self.cover_cache.borrow_mut().clear();
    }

    fn request_cover(&self, seq: u64, path: String, target: i32) {
        if self.cover_loading.get() {
            *self.cover_pending.borrow_mut() = Some((seq, path, target));
            return;
        }
        self.cover_loading.set(true);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let decoded = crate::cover::decode_file(std::path::Path::new(&path), target);
            let _ = tx.send_blocking(Msg::Cover {
                seq,
                path,
                target,
                decoded,
            });
        });
    }

    fn on_cover_decoded(&self, seq: u64, path: String, target: i32, decoded: Option<DecodedCover>) {
        self.cover_loading.set(false);
        if let Some((next_seq, next_path, next_target)) = self.cover_pending.borrow_mut().take() {
            self.request_cover(next_seq, next_path, next_target);
        }
        if seq != self.cover_gen.get() || !self.drawer.is_open() {
            return;
        }
        if self.now.visible_child_name().as_deref() != Some("track") {
            return;
        }
        let matches = self
            .snap
            .borrow()
            .as_ref()
            .is_some_and(|s| !s.hidden && s.art.as_deref() == Some(path.as_str()));
        if !matches {
            return;
        }
        match decoded.map(DecodedCover::into_texture) {
            Some(tex) => {
                self.cover_cache
                    .borrow_mut()
                    .insert((path, target), tex.clone());
                self.art.set_texture(Some(tex));
                self.art_slot.set_visible_child_name("art");
            }
            None => {
                self.art.set_texture(None);
                self.art_slot.set_visible_child_name("none");
            }
        }
    }

    /// Shows one page of the now stack. Leaving the track for another page is
    /// instant and empties it: a title must not fade out into a share.
    fn show_page(&self, page: &str) {
        if page != "track" {
            for l in [&self.kind, &self.title, &self.artist, &self.album] {
                l.set_label("");
            }
            self.clear_cover();
            self.art_slot.set_tooltip_text(None);
        }
        self.now.set_visible_child_full(
            page,
            if page == "track" {
                gtk::StackTransitionType::Crossfade
            } else {
                gtk::StackTransitionType::None
            },
        );
    }

    fn render_track(&self, p: &Player, s: &Snapshot) {
        let t = &p.track;
        let player = p.name.to_uppercase();
        self.kind.set_label(&if t.is_podcast() {
            format!("PODCAST \u{b7} {player}")
        } else {
            player
        });
        self.title.set_label(if t.title.is_empty() {
            "Untitled"
        } else {
            &t.title
        });
        let artist = t.artist();
        self.artist.set_label(&artist);
        self.artist.set_visible(!artist.is_empty());
        self.album.set_label(&t.album);
        self.album.set_visible(!t.album.is_empty());
        self.len.set_label(&t.length.map(clock).unwrap_or_default());
        self.scale.set_sensitive(p.can_seek && t.length.is_some());
        self.art_slot
            .set_cursor_from_name(p.can_raise.then_some("pointer"));
        self.art_slot
            .set_tooltip_text(p.can_raise.then(|| format!("Show {}", p.name)).as_deref());

        let target = self.art.target_px();
        match s.art.as_deref() {
            None => {
                self.clear_art_display();
            }
            Some(path) => {
                if self.art_path.borrow().as_deref() == Some(path)
                    && self.art_target.get() == target
                {
                    return;
                }
                let key = (path.to_string(), target);
                let cached = self.cover_cache.borrow_mut().get(&key);
                if let Some(tex) = cached {
                    self.cover_gen.set(self.cover_gen.get().wrapping_add(1));
                    self.cover_pending.borrow_mut().take();
                    *self.art_path.borrow_mut() = Some(key.0);
                    self.art_target.set(target);
                    self.art.set_texture(Some(tex));
                    self.art_slot.set_visible_child_name("art");
                } else {
                    let seq = self.cover_gen.get().wrapping_add(1);
                    self.cover_gen.set(seq);
                    *self.art_path.borrow_mut() = Some(key.0.clone());
                    self.art_target.set(target);
                    self.art.set_texture(None);
                    self.art_slot.set_visible_child_name("none");
                    self.request_cover(seq, key.0, target);
                }
            }
        }
    }

    fn render_controls(&self, p: &Player, cfg: &Config) {
        let (glyph, tip) = if p.status == Status::Playing {
            (PAUSE, "Pause")
        } else {
            (PLAY, "Play")
        };
        self.play.set_label(glyph);
        describe(&self.play, tip);
        self.play.set_sensitive(p.can_control);
        self.prev.set_sensitive(p.can_go_previous);
        self.next.set_sensitive(p.can_go_next);
        let skips = match cfg.drawer.skips.as_str() {
            "always" => true,
            "never" => false,
            _ => p.track.is_podcast(),
        };
        for b in [&self.back, &self.fwd] {
            b.set_visible(skips);
            b.set_sensitive(p.can_seek);
        }
        self.shuffle.set_visible(p.shuffle.is_some());
        let on = p.shuffle == Some(true);
        let tip = if on {
            "Shuffle is on"
        } else {
            "Shuffle is off"
        };
        describe(&self.shuffle, tip);
        set_active(&self.shuffle, on);
        self.repeat.set_visible(p.loop_status.is_some());
        let (glyph, tip, on) = match p.loop_status.as_deref() {
            Some("Playlist") => (REPEAT, "Repeating the playlist", true),
            Some("Track") => (REPEAT_ONE, "Repeating this track", true),
            _ => (REPEAT, "Not repeating", false),
        };
        self.repeat.set_label(glyph);
        describe(&self.repeat, tip);
        set_active(&self.repeat, on);
    }

    fn render_players(&self, s: &Snapshot) {
        let sig = format!(
            "{:?}|{:?}|{}",
            s.active,
            s.picked,
            s.players
                .iter()
                .map(|p| format!("{}:{}:{}", p.bus, p.name, p.status.as_str()))
                .collect::<Vec<_>>()
                .join(",")
        );
        self.players_aside.set_label(match s.picked {
            Some(_) => "PICKED \u{b7} MEDIA KEYS FOLLOW IT",
            None => "MEDIA KEYS FOLLOW THE LATEST",
        });
        self.players_label.set_visible(!s.players.is_empty());
        self.players_aside.set_visible(!s.players.is_empty());
        if *self.players_sig.borrow() == sig {
            return;
        }
        *self.players_sig.borrow_mut() = sig;
        widgets::clear(&self.players);
        let chip = |text: &str, dot: Option<&str>, on: bool, req: Request, tip: &str| {
            let tx = self.tx.clone();
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            if let Some(state) = dot {
                row.append(&label("\u{25cf}", &["dot", "lamp", tone(state).class()]));
            }
            row.append(&label(text, &[]));
            let b = gtk::Button::new();
            b.set_child(Some(&row));
            b.set_focus_on_click(false);
            describe(&b, tip);
            if on {
                b.add_css_class("active");
            }
            b.connect_clicked(move |_| send_with(&tx, req.clone()));
            b
        };
        for p in &s.players {
            let on = s.active.as_deref() == Some(p.bus.as_str());
            let b = chip(
                &p.name,
                Some(p.status.as_str()),
                on,
                Request::Pick {
                    player: Some(tannoy_core::pick::pick_name(p, &s.players)),
                },
                &format!("Send the media keys to {}", p.name),
            );
            self.players.append(&b);
        }
        if s.picked.is_some() {
            let b = chip(
                "Auto",
                None,
                false,
                Request::Pick { player: None },
                "Follow whichever player started playing last",
            );
            self.players.append(&b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_only_runs_when_open_visible_and_playing() {
        assert!(should_tick(true, false, Some(Status::Playing)));
        assert!(!should_tick(true, true, Some(Status::Playing)));
        assert!(!should_tick(true, false, Some(Status::Paused)));
        assert!(!should_tick(true, false, Some(Status::Stopped)));
        assert!(!should_tick(true, false, None));
        assert!(!should_tick(false, false, Some(Status::Playing)));
    }

    #[test]
    fn busy_guard_blocks_overlap_and_releases_on_drop() {
        static TEST_BUSY: AtomicBool = AtomicBool::new(false);
        let g = BusyGuard::try_acquire(&TEST_BUSY).expect("first acquire");
        assert!(BusyGuard::try_acquire(&TEST_BUSY).is_none());
        drop(g);
        assert!(BusyGuard::try_acquire(&TEST_BUSY).is_some());
    }

    #[test]
    fn run_with_timeout_returns_output_and_kills_stuck_child() {
        let mut fast = Command::new("sh");
        fast.args(["-c", "printf hello"]);
        assert_eq!(
            run_with_timeout(fast, Duration::from_secs(2)).as_deref(),
            Some("hello")
        );

        let mut slow = Command::new("sh");
        slow.args(["-c", "sleep 5"]);
        let start = Instant::now();
        assert_eq!(run_with_timeout(slow, Duration::from_millis(150)), None);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "stuck child took too long: {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn stylesheet_has_no_hex_colors() {
        assert_eq!(
            bar_anchor::kit::has_hex_color(APP_CSS),
            None,
            "style.css must use only @ba_* tokens"
        );
    }

    #[test]
    #[ignore = "requires an isolated display (xvfb-run / broadway)"]
    fn drawer_audit_fits_width_and_font_floor() {
        if gtk::init().is_err() {
            return;
        }
        let app = gtk::Application::new(None::<&str>, gtk::gio::ApplicationFlags::NON_UNIQUE);
        let _ = app.register(None::<&gtk::gio::Cancellable>);
        let ctx = glib::MainContext::default();
        let pump = |ms: u64| {
            let done = std::rc::Rc::new(std::cell::Cell::new(false));
            let d = done.clone();
            glib::timeout_add_local_once(Duration::from_millis(ms), move || d.set(true));
            while !done.get() {
                ctx.iteration(true);
            }
        };
        let Some(display) = gdk::Display::default() else {
            return;
        };
        for (scale_name, scale, is_large) in [
            ("default", bar_anchor::config::Scale::Default, false),
            ("large", bar_anchor::config::Scale::Large, true),
        ] {
            let bcfg = bar_anchor::config::Config {
                scale,
                ..bar_anchor::config::Config::default()
            };
            let prov = gtk::CssProvider::new();
            if is_large {
                prov.load_from_string(&bar_anchor::look::base_css_for(&bcfg));
                gtk::style_context_add_provider_for_display(
                    &display,
                    &prov,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 5,
                );
            }
            let (tx, _rx) = async_channel::unbounded();
            let b = Board::new(&app, tx);
            if is_large {
                b.drawer.window().add_css_class("scale-large");
            }
            b.drawer.window().present();
            pump(40);
            let base_w = b.cfg.borrow().drawer.width;
            let cap = bcfg.effective_width(base_w).round() as i32;
            let floor = bar_anchor::kit::DEFAULT_FONT_FLOOR_PX * scale.factor();
            bar_anchor::kit::assert_width_fit(&b.panel, cap, scale_name);
            bar_anchor::kit::assert_font_floor(&b.panel, floor, scale_name);
            b.drawer.window().destroy();
            if is_large {
                gtk::style_context_remove_provider_for_display(&display, &prov);
            }
        }
    }
}
