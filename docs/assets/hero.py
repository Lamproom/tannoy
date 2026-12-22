#!/usr/bin/env python3
"""Writes docs/assets/hero.svg: the README's animated hero.

A 14 second loop on the suite's desk, the same Tuesday afternoon every
Lamproom hero shows, under the real waybar. A podcast plays in a Chrome tab
while Neovide has the focus; a click on the cover in the bar opens the
Tannoy drawer out of it. A click on the 15 second skip jumps ahead, a click
on pause stops it and dims the media pill. A click on the Spotify chip
picks Spotify: the song takes the drawer and the pill, the skips give way
to shuffle and repeat, and an Auto chip appears; play starts it. Do not
disturb comes on: Telegraph's bell crosses out, the pill keeps only
a music glyph and the drawer says the title is hidden while its controls
stay. Do not disturb goes off again, and a click outside closes the drawer.

The bar, the drawer's look and the desk come from dot-files' herokit
(docs/bar/herokit, beside this checkout; DOT_FILES=<dir> points elsewhere):
the bar is drawn from the real waybar config, the drawer's sizes and colors
from bar-anchor's look.css and palette.rs and from this repo's
crates/tannoy-board/src/style.css. The drawer below is built widget for
widget the way crates/tannoy-board/src/drawer.rs builds it, so the hero and
the drawer change together. dot-files' desktop tour runs the part above
the panel mark to show this drawer in its own hero.

Pure CSS animation inside the SVG, so GitHub plays it in an <img>. With
reduced motion it is a still of the open drawer playing the podcast.

    python3 docs/assets/hero.py
"""

import os
import sys
from dataclasses import dataclass, replace
from pathlib import Path

sys.dont_write_bytecode = True  # leave no __pycache__ in dot-files
if "herokit" not in sys.modules:  # dot-files' build.py has it loaded already
    sys.path[:0] = [p for p in [os.environ.get("HEROKIT") or os.path.expanduser("~/Sites/herokit"), os.path.join(os.environ.get("DOT_FILES", os.path.expanduser("~/Sites/dot-files")), "docs/bar")] if os.path.isdir(p)]
import herokit as kit  # noqa: E402
from herokit.ui import Widget, decorate  # noqa: E402

APP = Path(__file__).resolve().parents[2]

# ---------------------------------------------------------------- the covers
# Made up, and so are the tracks. The bar's media pill shows them too
# (dot-files' herokit takes them from cover_defs()).


def cover_pod():
    """Slow Signals: a lamp on a night line, its signal rippling out."""
    return ('<rect width="100" height="100" fill="url(#podsky)"/>'
            '<circle cx="74" cy="26" r="13" fill="#ebcb8b" opacity=".9"/><circle cx="79" cy="22" r="12" fill="#22324a"/>'
            + "".join(f'<path d="M{28 - r},{66} A{r},{r} 0 0 1 {28 + r},{66}" fill="none" stroke="#88c0d0" stroke-width="2.6" opacity="{o}"/>'
                      for r, o in [(10, .9), (19, .6), (28, .35), (37, .18)])
            + '<circle cx="28" cy="66" r="4.5" fill="#a3be8c"/>'
            '<rect y="78" width="100" height="22" fill="#121a24"/>'
            '<path d="M0,84 H100 M0,92 H100" stroke="#4c566a" stroke-width="1.6"/>'
            + "".join(f'<rect x="{x}" y="82" width="3" height="12" fill="#3b4252"/>' for x in range(4, 100, 12)))


def cover_song():
    """Paper Lanterns: three lanterns over a dusk lake."""
    lanterns = ""
    for x, y, s in [(26, 40, 1.0), (54, 28, 1.25), (78, 46, 0.85)]:
        lanterns += (f'<line x1="{x}" y1="0" x2="{x}" y2="{y - 9 * s:.1f}" stroke="#2e2235" stroke-width="1.2"/>'
                     f'<circle cx="{x}" cy="{y}" r="{18 * s:.1f}" fill="url(#glow)"/>'
                     f'<rect x="{x - 6 * s:.1f}" y="{y - 9 * s:.1f}" width="{12 * s:.1f}" height="{18 * s:.1f}" rx="{5 * s:.1f}" fill="#ebcb8b"/>'
                     f'<rect x="{x - 6 * s:.1f}" y="{y - 1 * s:.1f}" width="{12 * s:.1f}" height="{2 * s:.1f}" fill="#d08770" opacity=".7"/>')
    return ('<rect width="100" height="100" fill="url(#dusk)"/>' + lanterns
            + '<path d="M0,74 Q22,64 44,72 T100,68 V100 H0 Z" fill="#2e2235"/>'
            '<rect y="80" width="100" height="20" fill="#3b4252" opacity=".55"/>'
            '<path d="M18,86 h16 M48,90 h12 M70,85 h18" stroke="#ebcb8b" stroke-width="1.4" opacity=".55"/>')


def cover_defs():
    """The <defs> the covers need: `<use href="#pod">` and `#song`."""
    return ('<linearGradient id="podsky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#22324a"/><stop offset="1" stop-color="#3b4f6b"/></linearGradient>'
            '<linearGradient id="dusk" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#3b2b4a"/><stop offset=".7" stop-color="#b8706a"/><stop offset="1" stop-color="#d08770"/></linearGradient>'
            '<radialGradient id="glow"><stop offset="0" stop-color="#ebcb8b" stop-opacity=".55"/><stop offset="1" stop-color="#ebcb8b" stop-opacity="0"/></radialGradient>'
            '<clipPath id="art"><rect width="100" height="100" rx="7"/></clipPath>'
            f'<symbol id="pod" viewBox="0 0 100 100"><g clip-path="url(#art)">{cover_pod()}</g></symbol>'
            f'<symbol id="song" viewBox="0 0 100 100"><g clip-path="url(#art)">{cover_song()}</g></symbol>')


# ---------------------------------------------------------------- the drawer
# crates/tannoy-board/src/drawer.rs, widget for widget. The look is
# bar-anchor's with Tannoy's own stylesheet on top, as the drawer loads it.

LOOK = kit.Look(app_css=APP / "crates/tannoy-board/src/style.css")
DRAWER_W = 400  # drawer.width
ART = 112  # Cover::new(112, 8.0)
SKIP = 15  # drawer.skip

# drawer.rs's glyphs (Material Design, in the Nerd Font).
PLAY, PAUSE, PREV, NEXT = "\U000f040a", "\U000f03e4", "\U000f04ae", "\U000f04ad"
SHUFFLE, REPEAT, REPEAT_ONE, SPEAKER = "\U000f049d", "\U000f0456", "\U000f0458", "\U000f04c3"
BACK15, FWD15 = "\U000f1946", "\U000f193a"  # skip_glyphs(15)
HIDDEN_TEXT = ("The title and cover stay off the bar while do not disturb is on or the screen is shared. "
               "The controls still work.")
# What drawer.rs's render_sink shows: the default sink and its volume, the
# speakers at the desk's 42%.
SINK = "Desk speakers \u00b7 42%"


def clock(sec: float) -> str:
    """tannoy_core::text::clock."""
    s = int(sec)
    return f"{s // 3600}:{s % 3600 // 60:02d}:{s % 60:02d}" if s >= 3600 else f"{s // 60}:{s % 60:02d}"


@dataclass(frozen=True)
class Track:
    player: str  # the MPRIS player's name, as the drawer shows it
    title: str
    artist: str
    album: str
    at: float  # seconds into the track
    length: float
    cover: str  # a symbol from cover_defs()
    podcast: bool  # long, no album: the skips show (drawer.skips = "auto")
    shuffle: bool | None = None  # None while the player has no Shuffle
    loop: str | None = None  # LoopStatus: None, "None", "Track", "Playlist"
    # What the player says it can do (Chrome's tab, recorded in
    # crates/tannoy-core/fixtures/chrome-player.json, has no next or
    # previous track).
    can_skip_tracks: bool = True


POD = Track("Chrome", "Where the Night Trains Go, with Iris Calloway", "Slow Signals", "", 552, 1600, "pod", True,
            can_skip_tracks=False)
SONG = Track("Spotify", "Paper Lanterns", "Marlow Fen", "Low Tide Radio", 107, 232, "song", False, False, "None")


@dataclass(frozen=True)
class DrawerState:
    track: Track  # the active player's track
    status: str = "playing"  # playing or paused
    hidden: bool = False  # do not disturb (or a screen share) hides titles
    players: tuple = (("Chrome", "playing"), ("Spotify", "paused"))  # (name, status), the chips in order
    picked: bool = False  # a player was picked: the aside says so and Auto shows


class Cover(Widget):
    """drawer.rs's `Cover` (cover.rs): a fixed square showing the image
    cropped to fill it, with rounded corners, in `.art`."""
    node = "widget"

    def __init__(self, symbol: str, **kw):
        super().__init__("art", size=(ART, ART), valign="start", **kw)
        self.symbol = symbol

    def draw_content(self, ctx, path, x, y, w, h):
        ctx.out.append(f'<use href="#{self.symbol}" x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}"/>')


class Scrub(Widget):
    """The `scale.scrub`: a trough, the highlight up to the position and
    the round slider on it, as style.css draws them."""
    node = "scale"

    def __init__(self, frac: float, **kw):
        super().__init__("scrub", hexpand=True, **kw)
        self.frac = frac

    def content_h(self, ctx, path, w):
        # GTK's scale keeps a 10 px content box (the default theme's
        # min-height) and the trough sits in its middle.
        return max(10.0, ctx.look.style(*path, "trough").min_height)

    def draw_content(self, ctx, path, x, y, w, h):
        tr = ctx.look.style(*path, "trough")
        hl = ctx.look.style(*path, "trough", "highlight")
        sl = ctx.look.style(*path, "trough", "slider")
        th = tr.min_height
        ty = y + (h - th) / 2
        decorate(ctx, tr, x, ty, w, th)
        size = sl.min_width
        # The slider's middle sits at the position along the whole trough.
        cx = x + w * self.frac
        if cx - x > 0:
            decorate(ctx, hl, x, ty, cx - x, th)
        cy = ty + th / 2
        ctx.out.append(f'<circle cx="{cx:.1f}" cy="{cy + 1:.1f}" r="{size / 2 + 0.5:g}" fill="#000" fill-opacity=".3"/>')
        ctx.out.append(f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="{size / 2:g}" {sl.background.paint()}/>')


def tone(status: str) -> str:
    """drawer.rs `tone`: the lamp's color for a state."""
    return {"playing": "go", "paused": "frost", "hidden": "caution"}.get(status, "idle")


def glyph_button(text: str, cls: str, spot: str, disabled=False) -> kit.Button:
    return kit.Button(text, cls.split() + ([":disabled"] if disabled else []), spot=spot)


def panel(s: DrawerState) -> kit.Drawn:
    t = s.track
    state = "hidden" if s.hidden else s.status
    n = len(s.players)
    header = kit.header("TANNOY", sub=f"{t.player} \u00b7 {n} player{'s' if n != 1 else ''}", status=tone(state),
                        chip=state)

    if s.hidden:
        now = kit.VBox([
            kit.HBox([kit.Label("HIDDEN", "section head", hexpand=True), kit.Label("DO NOT DISTURB IS ON", "section")], 6),
            kit.Label(HIDDEN_TEXT, wrap=True),
        ], 6, "card hidden")
    else:
        kind = f"PODCAST \u00b7 {t.player.upper()}" if t.podcast else t.player.upper()
        info = kit.VBox([
            kit.Label(kind, "kind"),
            kit.Label(t.title, "title", wrap=True, lines=3),
            kit.Label(t.artist, "artist", ellipsize=True),
            kit.Label(t.album, "album", ellipsize=True),
        ], 3, hexpand=True, valign="center")
        top = kit.HBox([Cover(t.cover, spot="cover"), info], 12)
        times = kit.HBox([kit.Label(clock(t.at), "time"), kit.Label(clock(t.length), "time", hexpand=True, xalign=1.0)], 0)
        now = kit.VBox([top, Scrub(t.at / t.length, spot="scrub"), times], 4, "track")

    # The controls: shuffle and repeat at the ends for players that have
    # them, the skips inside them while a podcast is up.
    playing = s.status == "playing"
    buttons = []
    if t.shuffle is not None:
        buttons.append(glyph_button(SHUFFLE, "mode" + (" active" if t.shuffle else ""), "shuffle"))
    if t.podcast:
        buttons.append(glyph_button(BACK15, "skip", "back"))
    buttons.append(glyph_button(PREV, "", "prev", disabled=not t.can_skip_tracks))
    buttons.append(glyph_button(PAUSE if playing else PLAY, "primary", "play"))
    buttons.append(glyph_button(NEXT, "", "next", disabled=not t.can_skip_tracks))
    if t.podcast:
        buttons.append(glyph_button(FWD15, "skip", "fwd"))
    if t.loop is not None:
        on = t.loop in ("Track", "Playlist")
        buttons.append(glyph_button(REPEAT_ONE if t.loop == "Track" else REPEAT, "mode" + (" active" if on else ""),
                                    "repeat"))
    controls = kit.HBox(buttons, 8, "controls", halign="center")

    # The players: a chip each, the active one in the accent; a pick adds Auto.
    chips = []
    for name, status in s.players:
        inside = kit.HBox([kit.Label("\u25cf", ["dot", "lamp", tone(status)]), kit.Label(name)], 5)
        chips.append(kit.Button(inside, ["active"] if name == t.player else [], spot=f"chip:{name}"))
    if s.picked:
        chips.append(kit.Button(kit.HBox([kit.Label("Auto")], 5), spot="chip:Auto"))
    aside = "PICKED \u00b7 MEDIA KEYS FOLLOW IT" if s.picked else "MEDIA KEYS FOLLOW THE LATEST"
    players = kit.VBox([
        kit.HBox([kit.Label("PLAYERS", "section", hexpand=True), kit.Label(aside, "section")], 6),
        kit.HBox(chips, 6, "players"),
    ], 6)

    output = kit.VBox([
        kit.Label("OUTPUT", "section"),
        kit.HBox([kit.Label(SPEAKER, "output-icon"), kit.Label(SINK, hexpand=True, ellipsize=True),
                  kit.Button("Change", "flat-chip", valign="center", spot="change")], 8),
    ], 6, "card")

    foot = kit.footer(hints=[("Space", "play/pause"), ("\u2190/\u2192", "seek"), ("Esc", "close")])
    return kit.Panel(LOOK, "tannoy", DRAWER_W, [header, now, controls, players, output, foot], spacing=12).draw()


def draw_drawer(s: DrawerState):
    """One state of the drawer, for dot-files' tour: (svg, height, spots),
    spots as (x, y, w, h) in the drawer's own coordinates: cover, scrub,
    shuffle, back, prev, play, next, fwd, repeat (those that show),
    chip:<player>, chip:Auto (once picked) and change."""
    p = panel(s)
    return p.svg, p.h, p.spots


def center(spot):
    x, y, w, h = spot
    return x + w / 2, y + h / 2


# The story's states: the podcast playing in Chrome, paused, Spotify
# picked and paused, then playing, then hidden by do not disturb.
BOTH_PAUSED = (("Chrome", "paused"), ("Spotify", "paused"))
SPOTIFY_PLAYS = (("Chrome", "paused"), ("Spotify", "playing"))
PODCAST = DrawerState(POD)
PODCAST_PAUSED = DrawerState(POD, "paused", players=BOTH_PAUSED)
SONG_PICKED = DrawerState(SONG, "paused", players=BOTH_PAUSED, picked=True)
SONG_PLAYING = DrawerState(SONG, players=SPOTIFY_PLAYS, picked=True)
HIDDEN = DrawerState(SONG, hidden=True, players=SPOTIFY_PLAYS, picked=True)

# Each look by name, for `preview.py --panel tannoy podcast` in dot-files.
PANELS = {
    "podcast": lambda: panel(PODCAST),
    "podcast-paused": lambda: panel(PODCAST_PAUSED),
    "song-picked": lambda: panel(SONG_PICKED),
    "song-playing": lambda: panel(SONG_PLAYING),
    "hidden": lambda: panel(HIDDEN),
}


# ---- end of the panel ----
# dot-files' bar hero (docs/bar/apps.py) runs everything above this line
# to draw the panel in its own tour, so keep the panel's code above it and
# the story below it.

from svgkit import DIM, FG, FROST, Svg  # noqa: E402

T = 14.0  # loop seconds
CLICK_ART, OPEN = 1.0, 1.08
CLICK_FWD = 2.7
CLICK_PAUSE = 4.0
CLICK_CHIP = 5.3
CLICK_PLAY = 6.5
LAG = 0.1  # a click reaches the player and comes back as a snapshot
DND_ON, DND_OFF = 8.1, 10.1
CLICK_OUT = 11.7
RESET = 13.2  # the podcast plays again and has the bar
STILL = 2.0  # reduced motion: the drawer open on the podcast

# The README's alt text says the same.
ALT = (
    "A dark desktop with Neovide open on ~/ledger, under a floating Gantry bar of frosted pills: Tannoy's media pill with a 3-bar equalizer, rounded podcast cover, progress underline and Slow Signals \u00b7 Where the Night Trains\u2026, cut at a word with a real "
    "ellipsis, then the lamps, the volume and the desk pill. A click on the cover opens the Tannoy drawer out of "
    "it: the podcast playing in Chrome with its cover, title and show, a scrub bar and its clock, 15 second skips "
    "around previous, pause and next (Chrome's tab has no next track, so those two are dim), the players Chrome "
    "and Spotify with the media keys following the latest, the output on the desk speakers at 42% and the keys. "
    "A click on the forward skip jumps 15 seconds ahead and a click on pause stops it, dimming the bar's pill. A "
    "click on the Spotify chip picks Spotify: the cover, the title and the bar's pill swap to Marlow Fen's Paper "
    "Lanterns, shuffle and repeat take the skips' places, an Auto chip appears, and a click on play starts it. "
    "Do not disturb comes on: Telegraph's bell in the desk pill crosses out, the media pill keeps only a music glyph, "
    "and the drawer shrinks to say the title is hidden while its controls stay. Do not disturb goes off again, "
    "and a click on the editor closes the drawer."
)

hero = kit.Hero(T, STILL, ALT, changes={
    "hyprland/window": [(0.0, "home-ledger")],
    "custom/tannoy": [(0.0, "podcast"), (CLICK_PAUSE + LAG, "podcast-paused"), (CLICK_CHIP + LAG, "paused"),
                      (CLICK_PLAY + LAG, "playing"), (DND_ON, "hidden"), (DND_OFF, "playing"), (RESET, "podcast")],
    "custom/telegraph": [(DND_ON, "quiet-dnd"), (DND_OFF, "quiet")],
})
# The camera: the window title, the media pill, the drawer above it, the lamps
# and the bell that do not disturb crosses out; its edges fall between the
# workspaces and the window title, and between the desk pill and Timetable's clock.
VIEW_X, VIEW_R = 309.0, 1447.7
hero.view(kit.View(VIEW_X, 1080 - (VIEW_R - VIEW_X) * kit.CANVAS_H / kit.CANVAS_W, VIEW_R - VIEW_X))

# Neovide, which has the focus (the bar's title, ~/ledger): the
# podcast plays in a Chrome tab on workspace 1.
NX, NY, NW, NH = 900, 548, 520, 452
hero.window(NX, NY, NW, NH, "neovide \u00b7 ~/ledger")
svg: Svg = hero.svg
CODE = [
    ("// Reconcile the month's statements against the ledger.", DIM),
    ("pub fn reconcile(book: &Book, rows: &[Row]) -> Report {", FG),
    ("    let mut report = Report::default();", FG),
    ("    for row in rows {", FG),
    ("        match book.find(row.id) {", FG),
    ("            Some(e) if e.amount == row.amount => {", FG),
    ("                report.matched += 1;", FG),
    ("            }", FG),
    ("            Some(e) => report.differ(e, row),", FG),
    ("            None => report.missing.push(row.id),", FG),
    ("        }", FG),
    ("    }", FG),
    ("    report", FG),
    ("}", FG),
]
for i, (line, color) in enumerate(CODE):
    svg.text(NX + 20, NY + 66 + i * 22, line, 13, color)
svg.text(NX + 20, NY + NH - 16, "NORMAL  ledger.rs", 12, FROST)

# The drawer: a look per second of play, since its clock ticks over.


def pod_at(t: float) -> float:
    """The podcast's position at t: playing until the pause, 15 seconds on
    after the skip."""
    return POD.at + min(t, CLICK_PAUSE + LAG) + (SKIP if t >= CLICK_FWD + LAG else 0)


def song_at(t: float) -> float:
    return SONG.at + max(0.0, t - CLICK_PLAY - LAG)


def ticks(start: float, end: float, at) -> list[float]:
    """When the clock changes between `start` and `end`."""
    out, t = [start], start
    while True:
        nxt = t + (1 - (at(t) % 1)) + 1e-6
        if nxt >= end:
            return out
        out.append(nxt)
        t = nxt


looks = []
for when in ticks(0.0, CLICK_FWD + LAG, pod_at) + ticks(CLICK_FWD + LAG, CLICK_PAUSE + LAG, pod_at):
    looks.append((when, panel(replace(PODCAST, track=replace(POD, at=pod_at(when))))))
paused_pod = replace(PODCAST_PAUSED, track=replace(POD, at=pod_at(CLICK_PAUSE + LAG)))
looks.append((CLICK_PAUSE + LAG, panel(paused_pod)))
looks.append((CLICK_CHIP + LAG, panel(SONG_PICKED)))
for when in ticks(CLICK_PLAY + LAG, DND_ON, song_at):
    looks.append((when, panel(replace(SONG_PLAYING, track=replace(SONG, at=song_at(when))))))
looks.append((DND_ON, panel(HIDDEN)))
for when in ticks(DND_OFF, T, song_at):
    looks.append((when, panel(replace(SONG_PLAYING, track=replace(SONG, at=song_at(when))))))

drawer = hero.panel("image#tannoy-art", looks, OPEN, CLICK_OUT + 0.05)
hero.click(CLICK_ART, "image#tannoy-art")
hero.click(CLICK_FWD, drawer.point("fwd", CLICK_FWD))
hero.press(drawer, "fwd", CLICK_FWD, rx=10)
hero.click(CLICK_PAUSE, drawer.point("play", CLICK_PAUSE))
hero.press(drawer, "play", CLICK_PAUSE, rx=10)
hero.click(CLICK_CHIP, drawer.point("chip:Spotify", CLICK_CHIP))
hero.press(drawer, "chip:Spotify", CLICK_CHIP, rx=999)
hero.click(CLICK_PLAY, drawer.point("play", CLICK_PLAY))
hero.press(drawer, "play", CLICK_PLAY, rx=10)
# Off the drawer, over Neovide, while do not disturb comes and goes.
hero.hover(DND_ON - 0.6, (NX + 260, NY + 230))
hero.click(CLICK_OUT, (NX + 380, NY + 330))
hero.rest = hero.to_canvas((NX + 320, NY + 260), 0)

out = hero.render()
Path(__file__).with_name("hero.svg").write_text(out, encoding="utf-8")
print(f"wrote hero.svg ({len(out) // 1024} KB, {len(looks)} looks); drawer {DRAWER_W}x{looks[0][1].h:.0f} "
      f"at ({drawer.x:.0f}, {drawer.bottom - looks[0][1].h:.0f})")
