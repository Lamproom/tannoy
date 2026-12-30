<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Lamproom/brand/main/lockups/tannoy-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/Lamproom/brand/main/lockups/tannoy-light.svg">
    <img alt="Tannoy" src="https://raw.githubusercontent.com/Lamproom/brand/main/lockups/tannoy-dark.svg" height="64">
  </picture>
</p>

<p align="center">
  <img src="docs/assets/hero.svg" width="100%" alt="A dark desktop with Neovide open on ~/ledger, under a floating Gantry bar of frosted pills: Tannoy's media pill with a 3-bar equalizer, rounded podcast cover, progress underline and Slow Signals · Where the Night Trains…, cut at a word with a real ellipsis, then the lamps, the volume and the desk pill. A click on the cover opens the Tannoy drawer out of it: the podcast playing in Chrome with its cover, title and show, a scrub bar and its clock, 15 second skips around previous, pause and next (Chrome's tab has no next track, so those two are dim), the players Chrome and Spotify with the media keys following the latest, the output on the desk speakers at 42% and the keys. A click on the forward skip jumps 15 seconds ahead and a click on pause stops it, dimming the bar's pill. A click on the Spotify chip picks Spotify: the cover, the title and the bar's pill swap to Marlow Fen's Paper Lanterns, shuffle and repeat take the skips' places, an Auto chip appears, and a click on play starts it. Do not disturb comes on: Telegraph's bell in the desk pill crosses out, the media pill keeps only a music glyph, and the drawer shrinks to say the title is hidden while its controls stay. Do not disturb goes off again, and a click on the editor closes the drawer.">
</p>

<!-- docs -->
<p align="center"><a href="https://lamproom.github.io/tannoy/"><b>Docs</b></a>: setup, every command and every config key, on one page.</p>
<!-- /docs -->

<p align="center">
  <b>Now playing in your bar, with the cover beside it. Click it and the player slides out of that icon.</b><br>
  Every MPRIS player at once, the one you picked answering the media keys,<br>
  a scrub bar and podcast skips, and titles that stay off your screen shares.
</p>

<p align="center">
  <a href="https://github.com/Lamproom/tannoy/releases/latest"><img src="https://img.shields.io/github/v/release/Lamproom/tannoy?color=88c0d0&amp;label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/status-early-ebcb8b" alt="Early">
  <img src="https://img.shields.io/badge/Arch%20%2B%20Hyprland%20first-Linux%20%C2%B7%20Wayland-a3be8c" alt="Arch and Hyprland first; Linux with Wayland">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-b48ead" alt="MIT license"></a>
</p>

A tannoy is the station loudspeaker that tells the platform what is arriving.
[Switchyard](https://github.com/Lamproom/switchyard) dispatches your
work, [Roundhouse](https://github.com/Lamproom/roundhouse) says whether
the machine is fit to run it, and Tannoy tells you what is playing.

## Why

My bar had a `currently-playing.sh` that ran `playerctl` five times every
three seconds and cut every field at 20 characters, mid-word, which is how a
podcast became "StarTalk - Why We Haven't Reach". With Chrome and Spotify both
open, playerctl picked one and I didn't get a say in which. There was no
position, no way to skip back 15 seconds in a podcast, and no cover. That
script is what Tannoy replaces.

- **Signals, not polling.** The daemon listens to MPRIS over D-Bus: a player
  appearing, its track or state changing, a seek. The bar redraws when
  something changes and costs nothing in between. The position is the one
  thing MPRIS never announces, so Tannoy reads it once a second while the
  drawer is open, and works it out from the last known one for the bar's
  optional [progress line](#a-progress-line).
- **The player you meant.** Every `org.mpris.MediaPlayer2.*` player is
  tracked. The bar, the media keys and the drawer all follow the player you
  **picked** while it is running, else the one that most recently started
  playing. A pick survives the player restarting.
- **Text that ends on a word.** Artist and title are cut at a word boundary
  with a real `…`, never in the middle of one (40 characters by default).
- **Cover art in the bar.** `file://` covers (Chrome, local players) and
  `https://` ones (Spotify) are cached on disk, and a waybar `image` module
  shows them. The daemon tells waybar when the cover changes; nothing polls.
- **Private on a screen share.** While do not disturb is on (swaync,
  Telegraph, dunst or mako), the bar
  shows a dim music glyph instead of the title, the cover goes away, and the
  drawer says why. A screen share or a Logbook recording does the same on its
  own, so you don't have to remember do not disturb before you share
  ([what it can't see](#screen-shares)).
- **It opens from the icon you clicked.** The drawer springs out of the bar
  on whichever monitor you clicked, using the same anchoring code as
  Roundhouse and Switchyard, and it has the same look as every other drawer
  in the suite.

## What's in the drawer

The cover, the title, artist and album, and a scrub bar you can drag to
seek, with the position and length under it. Previous, play/pause and next,
shuffle and repeat toggles for players that have them, plus -15s and +15s
when the track looks like a podcast (a Spotify episode, a podcast genre, or
over 20 minutes with no album, which is what a podcast in a browser tab
looks like). A chip per player: click one to pick it. The default output
device with a button that runs your switcher. <kbd>Space</kbd> plays and
pauses, <kbd>←</kbd>/<kbd>→</kbd> seek 5 seconds, <kbd>n</kbd>/<kbd>p</kbd>
skip, and <kbd>Esc</kbd> or a click outside closes it (on Hyprland the click
still lands where you aimed it). A control that cannot work (a player with
no next track, or one that cannot seek) says why at the top of the drawer
for a few seconds. A click on the cover closes the drawer
and brings the player's window forward, for players that offer it over MPRIS
(Spotify, mpv and VLC do; Chrome does not).

`tannoy status` prints the same thing in a terminal, and `tannoy status
--json` gives it to scripts.

## Install

**On Arch**, add [Lamproom/pkgbuilds](https://github.com/Lamproom/pkgbuilds#install) to your paru config once, then:

```sh
paru -Sy --pkgbuilds && paru -S lamproom-tannoy-bin
tannoy doctor
```

It runs on Linux with Wayland (Windows and macOS are
[experiments](#windows-and-macos)). Under Hyprland the drawer
opens at the icon you clicked; under sway and niri it opens on the monitor
you clicked, at the end of the bar that holds the module (left, center or
right in waybar's config). Elsewhere, grab a tarball from the
[releases](https://github.com/Lamproom/tannoy/releases) (each one also
carries the man page, shell completions, the systemd user unit and example
configs in `examples/`) or build from source:

```sh
# Arch: the drawer's libraries, and PipeWire's (clang reads its headers)
sudo pacman -S --needed gtk4 gtk4-layer-shell libpipewire clang

git clone https://github.com/Lamproom/tannoy
cd tannoy
cargo build --release
install -Dm755 target/release/tannoy target/release/tannoy-board -t ~/.local/bin/
tannoy doctor
```

To upgrade, install the new binaries the same way. The running daemon,
drawer and bar module notice that their binary was replaced and switch to
the new one on the next media key or player event; `tannoy restart` does it
at once. (Coming from 0.1, stop the old daemon once with
`pkill -f 'tannoy daemon'`.)

Have the daemon start with your session by enabling the user unit. Without
it the bar starts the daemon the first time it runs `tannoy bar`, inside its
own service if it has one, and restarting the bar then stops the daemon as
well. For a `~/.local/bin`
install, copy
[`packaging/systemd/tannoy.service`](packaging/systemd/tannoy.service) to
`~/.config/systemd/user/` and point `ExecStart` at `%h/.local/bin/tannoy`.

```sh
systemctl --user enable --now tannoy.service
```

systemd restarts it after a crash, an upgrade or `tannoy restart`. If the
bar or a command starts a daemon first, the unit's own start finds it
running and stops without an error: either way one daemon runs. With the
packaged unit enabled, the bar and the commands ask systemd for it.

The drawer's output row reads the default device with `wpctl` (PipeWire).
Do not disturb comes from whichever notification daemon runs:
[swaync](https://github.com/ErikReider/SwayNotificationCenter),
[Telegraph](https://github.com/Lamproom/telegraph),
[dunst](https://dunst-project.org) (paused) or
[mako](https://github.com/emersion/mako) (a `do-not-disturb` mode, or the
one `dnd.mako_mode` names). With none of them, do not disturb counts as off.

To remove it: `systemctl --user disable --now tannoy.service` if you enabled
it, `pkill -f 'tannoy daemon'`, then delete `tannoy` and `tannoy-board` from
`~/.local/bin`, the modules from waybar's config, and
`~/.config/tannoy`, `~/.cache/tannoy` and `~/.local/state/tannoy`.

### Screen shares

Tannoy hides the title and cover while PipeWire carries your screen (a call in
a browser, OBS, anything that asks through a portal) or
[Logbook](https://github.com/Lamproom/logbook) records it, on any compositor.
They come back a second or two after it ends. If PipeWire stops answering,
`tannoy status` and `tannoy doctor` say so.

Hyprland also reports the recorders and screenshot tools that copy the screen
without PipeWire, such as wf-recorder and grim. It calls a screen that stands
still stopped, so Tannoy checks that nobody is copying the bar before it shows
the title again: about two seconds after the end, or up to half a minute after
a still one. niri lists its casts, those recorders among them, and says when
each starts and ends. Other compositors
say nothing, so there a recorder that skips PipeWire is not seen (do not
disturb works everywhere).

It is best effort: a share is only known once it has started, so its first
frames can show the title. If a title must never be captured, tell Hyprland to
keep the bar (Gantry or waybar) and the drawer out of every capture:

```lua
hl.layer_rule({
  name            = "bar-private",
  match           = { namespace = "^(gantry|waybar|tannoy)$" },
  no_screen_share = true,
})
```

### Windows and macOS

Experimental, and frozen: the daemon and the CLI build there and CI tests
them, but neither has been run on a real Windows or Mac desktop, and there is
no bar or drawer. Windows sees every app in the system media controls; macOS
sees only Music and Spotify, since 15.4 keeps Now Playing from other programs.
Do not disturb and screen shares are not seen, so titles always show.
[docs/design.md](docs/design.md#platforms) has the details.

## Put it in your bar

### Gantry

[Gantry](https://github.com/Lamproom/gantry) has a Tannoy lamp and shows it
once `tannoy` is installed: the equalizer, the cover, the title and the
progress line. Tannoy turns `bar.cover` and `bar.progress` on for it by
itself. Click it for the drawer, right-click for the next track, middle-click
to pause, scroll to seek. The rest of this section is for waybar.

### waybar

Two modules in a group, so they share a pill: the cover and the text.

```jsonc
"modules-right": ["group/pill-media", "..."],

"group/pill-media": {
  "orientation": "horizontal",
  "modules": ["image#tannoy-art", "custom/tannoy"]
},
"image#tannoy-art": {
  "exec": "~/.local/bin/tannoy art",
  "size": 18,
  "interval": "once",
  "signal": 12,
  "on-click": "~/.local/bin/tannoy toggle"
},
"custom/tannoy": {
  "exec": "~/.local/bin/tannoy bar",
  "return-type": "json",
  "on-click": "~/.local/bin/tannoy toggle",
  "on-click-right": "~/.local/bin/tannoy next",
  "on-click-middle": "~/.local/bin/tannoy play-pause",
  "on-scroll-up": "~/.local/bin/tannoy seek +5",
  "on-scroll-down": "~/.local/bin/tannoy seek -5",
  "tooltip": true
}
```

Use full paths: a waybar started by systemd usually does not have
`~/.local/bin` on its `PATH`. `tannoy bar` starts the daemon the first time
it runs, and the daemon starts the drawer the first time you click.

The image module runs `tannoy art` once and again whenever the daemon sends
waybar `SIGRTMIN+12` (`art.signal`), which it does when the cover changes.
With no cover `tannoy art` prints a path that never exists, and waybar
hides the module (an empty line would leave the last cover up). Keep
`signal` in the module and `art.signal` in the config the same.

The text module's class is `playing`, `paused`, `hidden` (do not disturb) or
`stopped`, and its text is empty when nothing plays, which hides it:

```css
#custom-tannoy.playing { color: #88c0d0; }
#custom-tannoy.paused,
#custom-tannoy.hidden { color: #616e88; }
```

Waybar cannot hide a group's padding and border when every module in it is
empty, so a pill drawn on the group would sit there empty whenever nothing
plays. Draw it on the two modules instead: the text module also gets the
class `with-art` while the image module shows a cover, so the text can be a
whole pill on its own and hand its left end to the cover.

```css
#custom-tannoy { background: #282a2e; border: 1px solid #4c566a; border-radius: 10px; padding: 0 12px; }
#custom-tannoy.with-art { border-left: none; border-radius: 0 10px 10px 0; padding-left: 8px; }
#image.tannoy-art image { background: #282a2e; border: 1px solid #4c566a; border-right: none; border-radius: 10px 0 0 10px; padding-left: 10px; }
```

For the media keys, point them at the same commands. In Hyprland's Lua
config:

```lua
hl.bind("XF86AudioPlay", hl.dsp.exec_cmd("~/.local/bin/tannoy play-pause"))
hl.bind("XF86AudioNext", hl.dsp.exec_cmd("~/.local/bin/tannoy next"))
hl.bind("XF86AudioPrev", hl.dsp.exec_cmd("~/.local/bin/tannoy previous"))
```

### A progress line

A 2px line along the bottom of the text module can show how far the track is.
Under waybar it is off until you turn it on in `~/.config/tannoy/config.toml`:

```toml
[bar]
progress = true
```

The module then has the class `progress`, and `progress-0` to `progress-100`
in steps of 2. Waybar has no progress bar for a custom module, so the CSS
draws it: copy
[`waybar-progress.css`](packaging/examples/waybar-progress.css) (also in each
release, and under `/usr/share/doc/lamproom-tannoy-bin/examples` on Arch) to
`~/.config/waybar/tannoy-progress.css` and import it at the top of waybar's
`style.css`:

```css
@import "tannoy-progress.css";
@define-color tannoy_progress #88c0d0; /* optional: your own color */
```

It only shows the position; scroll on the module or open the drawer to seek.
The line dims while paused, and is not there while the title is hidden or the
player gives no length (a live stream). It starts after the cover, which is a
module of its own, unless both are [one module](#one-module). If a player buffers without saying so, the line is ahead by
that much until the next seek, the next track or the next time the drawer opens.

### One module

Waybar 0.16 and later can show a picture in a custom module, so the cover and
the text can be one module instead of two. That makes the pill one box to
style, runs the progress line under the cover too, and gives the cover the
text's clicks and scrolling. Turn it on in Tannoy's config:

```toml
[bar]
cover = true
```

then take `image#tannoy-art` out of waybar's config and give the text module
`icon`:

```jsonc
"custom/tannoy": {
  "exec": "~/.local/bin/tannoy bar",
  "icon": true,
  "icon-size": 18,
  "return-type": "json",
  // ...the clicks as above
}
```

```css
#custom-tannoy { background: #282a2e; border: 1px solid #4c566a; border-radius: 10px; padding: 0 12px 0 3px; }
#custom-tannoy.with-art { padding-left: 10px; }
```

Without a cover the module shows a clear picture a pixel wide, with waybar's
8px (`icon-spacing`) after it, which is why the padding differs. Turn `cover`
on only together with `icon`: without it the picture sits outside the pill, and
an older waybar prints its path.

## Commands

| Command | What it does |
|---|---|
| `tannoy play-pause`, `next`, `previous` | Sent to the picked player |
| `tannoy raise` | Brings the picked player's window forward, if it can |
| `tannoy shuffle [on\|off]`, `loop [none\|track\|playlist]` | Shuffle and repeat, for players that have them; no argument flips or steps |
| `tannoy seek +5`, `seek -15`, `seek 90` | Relative with a sign, else to that second |
| `tannoy pick spotify`, `pick auto` | Pick by name, key or prefix; `auto` follows whichever started playing last |
| `tannoy toggle`, `show`, `hide` | The drawer, from the clicked icon (`--center` to center it) |
| `tannoy bar`, `tannoy art` | The bar module, and the cover for a waybar `image` module |
| `tannoy status [--json]` | What is playing, on which players (no titles while they are hidden) |
| `tannoy doctor` | Checks D-Bus, the notification daemon, that the daemon is watching the compositor and PipeWire for screen shares, that the daemon and drawer are this build, the bar (Gantry or waybar), the art signal and the drawer |
| `tannoy restart` | Restarts the daemon and the drawer |

`man tannoy` has the details. Shell completions for bash, zsh and fish (which
complete `pick` with the running players) are in
[`packaging/completions`](packaging/completions) and in each release.

## Config

Everything is optional. `~/.config/tannoy/config.toml`:

```toml
[bar]
max_chars = 40         # artist · title, cut at a word boundary
separator = " · "
icon_playing = ""      # a glyph before the text while playing, e.g. ""
icon_paused = ""       # and while paused
icon_hidden = "\U000F075A"  # what do not disturb leaves in the bar (md-music)
# progress = false     # a progress line under the title; unset, it is on under Gantry
# cover = false        # the cover in the text itself, see "One module"; unset, on under Gantry
namespace = "waybar"   # the bar's layer-shell namespace

[dnd]
hide = true            # hide title and cover while do not disturb is on
text = ""              # text after icon_hidden, e.g. "hidden"
screen_share = true    # also hide title and cover while the screen is shared or recorded
mako_mode = "do-not-disturb"  # the mako mode that means do not disturb

[art]
enabled = true
signal = 12            # waybar gets SIGRTMIN+12 when the cover changes; 0 = never
fallback = "none"      # no cover: "none" hides the module, "player" shows the app icon, or an image path
timeout = 5            # seconds for an https download

[players]
ignore = []            # bus-name keys never tracked, e.g. ["firefox"]; playerctld always is
prefer = []            # keys that win when nothing is picked, e.g. ["spotify"]

[drawer]
width = 400
max_height = 0.85      # largest height, as a fraction of the monitor
gap = 8                # between the bar and the panel
skip = 15              # seconds the podcast buttons jump
skips = "auto"         # "auto" (podcasts), "always" or "never"

[output]
command = "points pick"   # what the Change button runs; "" hides the button

[theme]
# font = "JetBrains Mono"   # the drawer's font; colors are in style.css
```

A typo in the config leaves the last good one in use (the defaults, when there
was none) and the drawer says what is wrong at the top. The default
`output.command` opens [Points](https://github.com/Lamproom/points) on its
devices; without Points installed the button does not show. `~/.config/bar-anchor/style.css` restyles every drawer in the suite and
`~/.config/tannoy/style.css` this one, and an edit to either shows at once;
redefining one of bar-anchor's `@define-color ba_*` tokens there (`ba_accent`,
`ba_go`, `ba_panel`, ...) recolors everything that uses it.
[style.css](crates/tannoy-board/src/style.css) has the classes of Tannoy's
own widgets.

## Siblings

Tannoy is one lamp of the [Lamproom](https://github.com/Lamproom) suite. A few
of the others: [Gantry](https://github.com/Lamproom/gantry) (the bar they sit
in), [Switchyard](https://github.com/Lamproom/switchyard) (builds and
launches), [Roundhouse](https://github.com/Lamproom/roundhouse) (the
machine), [Telegraph](https://github.com/Lamproom/telegraph) (notifications)
and [Points](https://github.com/Lamproom/points) (sound devices). They share `bar-anchor`, so every
drawer opens from its own icon with the same motion, and the same `Anchor`
JSON, so one could hand another a click. None of them needs the others.

## Cost

The daemon holds one D-Bus connection and sleeps until a player, the
notification daemon, the compositor, PipeWire or Logbook sends a signal. It
starts no processes to sample anything. Cover downloads run on a helper thread with a timeout and never hold
up the bar. With the drawer open it adds one `Position` read a second.
`bar.progress` adds a bar redraw for every 2% of a playing track (about every
4 seconds in a 3 minute song, never more than one a second) and none while
paused.

## Development

```sh
cargo test --workspace
tools/e2e.sh   # the daemon, bar and CLI against a fake desktop on a private bus
# A dev daemon that leaves an installed one alone:
export TANNOY_RUNTIME_DIR=/tmp/tn-dev/run TANNOY_STATE_DIR=/tmp/tn-dev/state \
       TANNOY_CACHE_DIR=/tmp/tn-dev/cache TANNOY_CONFIG_DIR=/tmp/tn-dev/config
cargo run -p tannoy -- daemon &
# A player to poke at without touching real media:
tools/fake-player.py --title "Get Lucky" --title "Instant Crush" --artist "Daft Punk"
cargo build -p tannoy-board && cargo run -p tannoy -- toggle --center
```

See [AGENTS.md](AGENTS.md) for the crate layout and
[docs/design.md](docs/design.md) for how it works.

## License

MIT
