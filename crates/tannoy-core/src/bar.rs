//! The waybar line: artist and title, cut at a word boundary, with a class
//! for the bar's CSS. While do not disturb hides titles, only a glyph.
//!
//! The classes are the state (`playing`, `paused`, `hidden`, `stopped`,
//! `offline`) and `with-art` while the image module beside it shows a cover:
//! waybar cannot style a group by what its modules show, so the text module
//! is a whole pill on its own and gives up its left end to the cover.
//!
//! With `bar.progress` a track of known length also has `progress` and
//! `progress-N`, N the percentage played in steps of [`PROGRESS_STEP`]:
//! waybar has no progress bar for a custom module, so its CSS draws one
//! (`packaging/examples/waybar-progress.css`).
//!
//! With `bar.cover` the text starts with the cover's path in waybar's own
//! icon notation (`\0icon\1f<path>\n`, with literal backslashes), so one
//! custom module shows both and its CSS can style them as one.

use crate::config::Config;
use crate::model::{Player, Snapshot, Status};
use crate::protocol::BarLine;
use crate::text::{ellipsize, escape};

/// Percent between two `progress-N` classes. The bar redraws at each.
pub const PROGRESS_STEP: u64 = 2;

/// Seconds between two progress redraws at least, however short the track.
const PROGRESS_MIN_WAIT: f64 = 1.0;

/// The active player, its position now and its length, while the bar draws
/// the progress.
fn progressing<'a>(snap: &'a Snapshot, cfg: &Config, now: f64) -> Option<(&'a Player, u64, u64)> {
    if !cfg.bar.progress() || snap.hidden {
        return None;
    }
    let p = snap.active_player()?;
    if p.status == Status::Stopped || p.track.is_empty() {
        return None;
    }
    let length = p.track.length.filter(|l| *l > 0)?;
    Some((p, p.position_now(now), length))
}

/// The step a position is in: 0, 2, ... 100.
fn progress_step(position: u64, length: u64) -> u64 {
    position.saturating_mul(100) / length / PROGRESS_STEP * PROGRESS_STEP
}

/// Seconds until the bar line changes by playing on alone, or `None` while
/// it does not: paused, hidden, at the end, no length, or `bar.progress` off.
pub fn next_progress(snap: &Snapshot, cfg: &Config, now: f64) -> Option<f64> {
    let (p, position, length) = progressing(snap, cfg, now)?;
    let next = progress_step(position, length) + PROGRESS_STEP;
    if p.status != Status::Playing || next > 100 {
        return None;
    }
    let rate = if p.rate > 0.0 { p.rate } else { 1.0 };
    let left = (length as f64 * next as f64 / 100.0 - position as f64) / 1e6 / rate;
    // A little late, so the step has been reached when it is worked out.
    Some((left + 0.02).clamp(PROGRESS_MIN_WAIT, 3600.0))
}

/// `artist · title`, or whichever of the two exists.
pub fn label(artist: &str, title: &str, sep: &str) -> String {
    match (artist.trim(), title.trim()) {
        ("", t) => t.to_string(),
        (a, "") => a.to_string(),
        (a, t) => format!("{a}{sep}{t}"),
    }
}

/// What opens an icon in a waybar text.
const ICON: &str = r"\0icon\1f";

/// The cover for the front of a bar text, or the blank one. A path that
/// would need escaping (it is inside markup) counts as none.
fn cover(art: Option<&str>) -> String {
    let path = art
        .filter(|p| p.starts_with('/') && !p.contains(['&', '<', '>', '\\', '\n', '\r']))
        .map(String::from)
        .unwrap_or_else(|| crate::paths::blank_cover().display().to_string());
    format!(r"{ICON}{path}\n")
}

/// A track's text as markup. Waybar looks for icons in it, and a web page
/// writes it: it must not name a file of its own.
fn markup(text: &str) -> String {
    escape(text).replace(r"\0icon", "\\0\u{200b}icon")
}

fn empty(class: &str, tooltip: &str) -> BarLine {
    BarLine {
        text: String::new(),
        class: vec![class.into()],
        alt: class.into(),
        tooltip: tooltip.into(),
    }
}

pub fn line(snap: &Snapshot, cfg: &Config) -> BarLine {
    line_with(snap, cfg, art_path(snap, cfg).as_deref(), snap.now)
}

/// The bar line, given the cover that shows (the daemon
/// works that out once per refresh, with its icon cache), at `now`.
pub fn line_with(snap: &Snapshot, cfg: &Config, art: Option<&str>, now: f64) -> BarLine {
    let Some(p) = snap.active_player() else {
        return empty("stopped", "Nothing is playing");
    };
    if p.status == Status::Stopped || p.track.is_empty() {
        return empty("stopped", "Nothing is playing");
    }
    if snap.hidden {
        let mut text = cfg.bar.icon_hidden.clone();
        if !cfg.dnd.text.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&escape(&cfg.dnd.text));
        }
        if cfg.bar.cover() && !text.is_empty() {
            text.insert_str(0, &cover(None));
        }
        return BarLine {
            text,
            class: vec!["hidden".into()],
            alt: "hidden".into(),
            tooltip: format!(
                "Hidden while {}\n{} is {}",
                snap.hidden_reason(cfg),
                escape(&p.name),
                p.status.as_str()
            ),
        };
    }
    let t = &p.track;
    let artist = t.artist();
    let body = ellipsize(
        &label(&artist, &t.title, &cfg.bar.separator),
        cfg.bar.max_chars,
    );
    let icon = match p.status {
        Status::Playing => &cfg.bar.icon_playing,
        _ => &cfg.bar.icon_paused,
    };
    let mut text = String::new();
    if cfg.bar.cover() {
        text.push_str(&cover(art));
    }
    if !icon.is_empty() {
        text.push_str(icon);
        text.push(' ');
    }
    text.push_str(&markup(&body));

    let mut tip = vec![];
    if !t.title.is_empty() {
        tip.push(t.title.clone());
    }
    if !artist.is_empty() {
        tip.push(artist);
    }
    if !t.album.is_empty() {
        tip.push(t.album.clone());
    }
    let state = if p.status == Status::Paused {
        " (paused)"
    } else {
        ""
    };
    tip.push(format!("{}{state}", p.name));
    let class = p.status.as_str();
    let mut classes = vec![class.to_string()];
    if art.is_some() {
        classes.push("with-art".into());
    }
    if let Some((_, position, length)) = progressing(snap, cfg, now) {
        classes.push("progress".into());
        classes.push(format!("progress-{}", progress_step(position, length)));
    }
    BarLine {
        text,
        class: classes,
        alt: class.into(),
        tooltip: escape(&tip.join("\n")),
    }
}

/// What the bar shows while the daemon cannot be reached: nothing.
pub fn offline() -> BarLine {
    empty("offline", "Tannoy daemon is not running")
}

/// What `tannoy art` prints: the cached cover, a fallback, or nothing
/// (waybar hides an image module whose path does not exist). Never a cover
/// while do not disturb hides titles.
pub fn art_path(snap: &Snapshot, cfg: &Config) -> Option<String> {
    art_path_with(snap, cfg, player_icon)
}

/// The player's app icon from the icon theme. A search on disk, so the
/// daemon caches it per player.
pub fn player_icon(p: &crate::model::Player) -> Option<String> {
    let names = crate::art::icon_names(p.desktop_entry.as_deref(), &p.key, &p.name);
    crate::art::player_icon(&names).map(|p| p.display().to_string())
}

/// [`art_path`] with the player icon (`art.fallback = "player"`) looked up
/// by `icon`.
pub fn art_path_with(
    snap: &Snapshot,
    cfg: &Config,
    icon: impl FnOnce(&crate::model::Player) -> Option<String>,
) -> Option<String> {
    if !cfg.art.enabled || snap.hidden {
        return None;
    }
    let p = snap.active_player()?;
    if p.status == Status::Stopped || p.track.is_empty() {
        return None;
    }
    if let Some(a) = &snap.art {
        return Some(a.clone());
    }
    match cfg.art.fallback.as_str() {
        "" | "none" => None,
        "player" => icon(p),
        path => {
            let p = crate::paths::expand(path);
            p.exists().then(|| p.display().to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpris::{apply_player, apply_root, props_from_busctl};

    fn chrome() -> Snapshot {
        let mut p = Player::new("org.mpris.MediaPlayer2.chromium.instance910");
        apply_player(
            &mut p,
            &props_from_busctl(include_str!("../fixtures/chrome-player.json")),
            10.0,
        );
        apply_root(
            &mut p,
            &props_from_busctl(include_str!("../fixtures/chrome-root.json")),
        );
        Snapshot {
            active: Some(p.bus.clone()),
            players: vec![p],
            art: Some("/c/art/abc.png".into()),
            ..Default::default()
        }
    }

    #[test]
    fn paused_podcast() {
        let l = line(&chrome(), &Config::default());
        assert_eq!(l.text, "StarTalk · Why We Haven\u{2019}t Reached\u{2026}");
        assert_eq!(l.class, vec!["paused", "with-art"]);
        assert_eq!(
            l.tooltip,
            "Why We Haven\u{2019}t Reached Superintelligence, with David Krakauer\nStarTalk\nChrome (paused)"
        );
    }

    #[test]
    fn icons_and_markup() {
        let mut s = chrome();
        s.players[0].status = Status::Playing;
        s.players[0].track.title = "Tom & Jerry".into();
        let mut cfg = Config::default();
        cfg.bar.icon_playing = "\u{f04b}".into();
        let l = line(&s, &cfg);
        assert_eq!(l.text, "\u{f04b} StarTalk · Tom &amp; Jerry");
        assert_eq!(l.class[0], "playing");
    }

    #[test]
    fn do_not_disturb_hides_title_and_art() {
        let mut s = chrome();
        s.dnd = true;
        s.hidden = true;
        let cfg = Config::default();
        let l = line(&s, &cfg);
        assert_eq!(l.text, cfg.bar.icon_hidden);
        assert_eq!(l.class, vec!["hidden"]);
        assert!(!l.tooltip.contains("StarTalk"));
        assert!(!l.tooltip.contains("Superintelligence"));
        assert_eq!(art_path(&s, &cfg), None);
        assert!(l.tooltip.starts_with("Hidden while do not disturb is on"));
    }

    #[test]
    fn a_screen_share_hides_like_do_not_disturb() {
        let mut s = chrome();
        s.sharing = true;
        s.hidden = true;
        let cfg = Config::default();
        let l = line(&s, &cfg);
        assert_eq!(l.class, vec!["hidden"]);
        assert!(l.tooltip.starts_with("Hidden while the screen is shared"));
        assert!(!l.tooltip.contains("StarTalk"));
        assert_eq!(art_path(&s, &cfg), None);
    }

    #[test]
    fn nothing_playing_hides_the_module() {
        let l = line(&Snapshot::default(), &Config::default());
        assert_eq!(l.text, "");
        assert_eq!(l.class, vec!["stopped"]);
        let mut s = chrome();
        s.art = None;
        assert_eq!(line(&s, &Config::default()).class, vec!["paused"]);
        s.players[0].status = Status::Stopped;
        assert_eq!(line(&s, &Config::default()).text, "");
        assert_eq!(art_path(&s, &Config::default()), None);
    }

    #[test]
    fn art_and_fallbacks() {
        let s = chrome();
        let mut cfg = Config::default();
        assert_eq!(art_path(&s, &cfg).as_deref(), Some("/c/art/abc.png"));
        let mut s = s;
        s.art = None;
        assert_eq!(art_path(&s, &cfg), None);
        cfg.art.fallback = "/nonexistent.png".into();
        assert_eq!(art_path(&s, &cfg), None);
        cfg.art.enabled = false;
        s.art = Some("/c/art/abc.png".into());
        assert_eq!(art_path(&s, &cfg), None);
    }

    /// Chrome playing a 200 second track, 50 seconds in at second 10.
    fn playing_with_progress() -> (Snapshot, Config) {
        let mut s = chrome();
        let p = &mut s.players[0];
        p.status = Status::Playing;
        p.track.length = Some(200_000_000);
        p.position = 50_000_000;
        p.position_at = 10.0;
        let mut cfg = Config::default();
        cfg.bar.progress = Some(true);
        (s, cfg)
    }

    #[test]
    fn progress_is_a_class_per_step() {
        let (mut s, mut cfg) = playing_with_progress();
        let at = |s: &Snapshot, cfg: &Config, now| line_with(s, cfg, None, now).class;
        assert_eq!(at(&s, &cfg, 10.0), ["playing", "progress", "progress-24"]);
        assert_eq!(at(&s, &cfg, 12.1), ["playing", "progress", "progress-26"]);
        assert_eq!(at(&s, &cfg, 999.0), ["playing", "progress", "progress-100"]);
        s.players[0].status = Status::Paused;
        assert_eq!(at(&s, &cfg, 999.0), ["paused", "progress", "progress-24"]);
        cfg.bar.progress = Some(false);
        assert_eq!(at(&s, &cfg, 10.0), ["paused"]);
    }

    #[test]
    fn no_progress_without_a_length_or_while_hidden() {
        let (mut s, cfg) = playing_with_progress();
        s.hidden = true;
        assert_eq!(line(&s, &cfg).class, ["hidden"]);
        assert_eq!(next_progress(&s, &cfg, 10.0), None);
        s.hidden = false;
        s.players[0].track.length = None;
        assert_eq!(line(&s, &cfg).class, ["playing", "with-art"]);
        assert_eq!(next_progress(&s, &cfg, 10.0), None);
    }

    #[test]
    fn the_next_step_is_waited_for_only_while_playing() {
        let (mut s, cfg) = playing_with_progress();
        // 25% at second 10; 26% is 2 seconds on, at any rate it plays.
        let wait = next_progress(&s, &cfg, 10.0).unwrap();
        assert!((wait - 2.02).abs() < 1e-6, "{wait}");
        let class = |now| line_with(&s, &cfg, None, now).class.pop().unwrap();
        assert_eq!(class(10.0 + wait), "progress-26");
        assert_eq!(next_progress(&s, &cfg, 999.0), None);
        assert_eq!(next_progress(&s, &Config::default(), 10.0), None);
        s.players[0].rate = 1e-300;
        assert_eq!(next_progress(&s, &cfg, 10.0), Some(3600.0));
        s.players[0].rate = 100.0;
        assert_eq!(next_progress(&s, &cfg, 10.0), Some(1.0));
        s.players[0].status = Status::Paused;
        assert_eq!(next_progress(&s, &cfg, 10.0), None);
    }

    #[test]
    fn the_sample_css_draws_every_step() {
        let css = include_str!("../../../packaging/examples/waybar-progress.css");
        for n in (0..=100).step_by(PROGRESS_STEP as usize) {
            let rule = format!(
                "#custom-tannoy.progress.progress-{n} {{ background-size: {n}% 2px, 100% 2px; }}"
            );
            assert!(css.contains(&rule), "no rule for {n}%");
        }
    }

    #[test]
    fn the_cover_goes_along_with_the_text() {
        let mut s = chrome();
        let mut cfg = Config::default();
        cfg.bar.cover = Some(true);
        let title = "StarTalk \u{b7} Why We Haven\u{2019}t Reached\u{2026}";
        let icon = |path: &str, text: &str| format!(r"\0icon\1f{path}\n{text}");
        assert_eq!(line(&s, &cfg).text, icon("/c/art/abc.png", title));
        assert_eq!(line(&s, &cfg).class, ["paused", "with-art"]);
        // None: a blank one, or the last would stay.
        let blank = crate::paths::blank_cover().display().to_string();
        s.art = None;
        assert_eq!(line(&s, &cfg).text, icon(&blank, title));
        assert_eq!(line(&s, &cfg).class, ["paused"]);
        // Never the cover while hidden.
        s.art = Some("/c/art/abc.png".into());
        s.hidden = true;
        assert_eq!(line(&s, &cfg).text, icon(&blank, &cfg.bar.icon_hidden));
        // An empty text still hides the module.
        cfg.bar.icon_hidden = String::new();
        assert_eq!(line(&s, &cfg).text, "");
        assert_eq!(line(&Snapshot::default(), &cfg).text, "");
    }

    #[test]
    fn a_path_waybar_would_misread_is_no_cover() {
        for p in ["art.png", "/a&b.png", r"/a\nb.png", "/a<b.png"] {
            assert_eq!(cover(Some(p)), cover(None), "{p}");
        }
    }

    #[test]
    fn a_title_cannot_name_an_icon() {
        let mut s = chrome();
        s.players[0].track.title = r"\0icon\1f/etc/x.png\nHi".into();
        let mut cfg = Config::default();
        assert!(!line(&s, &cfg).text.contains(ICON));
        cfg.bar.cover = Some(true);
        assert_eq!(line(&s, &cfg).text.matches(ICON).count(), 1);
    }

    #[test]
    fn labels() {
        assert_eq!(label("", "Title", " · "), "Title");
        assert_eq!(label("Artist", " ", " · "), "Artist");
    }
}
