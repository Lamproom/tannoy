//! Startup: the application, the daemon subscription, and a watch that
//! rereads Tannoy's config when it changes. bar-anchor's `boot` and `link`
//! do the parts every drawer shares.

use crate::drawer::{Board, Msg};
use bar_anchor::{boot, link};
use gtk::glib;
use gtk::prelude::*;
use std::rc::Rc;
use std::time::Duration;
use tannoy_core::protocol::{Event, SubKind};

const IDLE_EXIT: Duration = Duration::from_secs(600);

pub fn main() -> glib::ExitCode {
    if boot::version_flag("tannoy-board", &tannoy_core::version()) {
        return glib::ExitCode::SUCCESS;
    }
    let app = boot::application("io.github.nathanielinman.Tannoy");
    boot::on_activate_once(&app, |app| {
        if !bar_anchor::drawer::layer_shell_available() {
            eprintln!("tannoy-board: this compositor does not support wlr-layer-shell");
        }
        let (tx, rx) = async_channel::unbounded::<Msg>();
        let board = Board::new(app, tx.clone());
        // One drawer open at a time across the apps: another app's drawer
        // opening closes this one. Closed, the listener drops notifications
        // without waking the GTK main loop.
        let drawers = boot::join_drawers_when("tannoy", board.drawer().open_flag(), &tx, || {
            Msg::OtherDrawerOpened
        });
        board.drawer().enable_idle_exit(app, IDLE_EXIT, {
            let b = Rc::downgrade(&board);
            move || b.upgrade().is_none_or(|b| b.can_idle_exit())
        });
        boot::on_terminate({
            let (drawer, app) = (board.drawer().clone(), app.clone());
            move || drawer.quit(&app)
        });
        let watches = {
            let tx = tx.clone();
            boot::watch_files([tannoy_core::paths::config_file()], move || {
                let _ = tx.send_blocking(Msg::ConfigChanged);
            })
        };
        let sock = tannoy_core::paths::socket_path();
        let hello = tannoy_core::protocol::subscribe_line(SubKind::Board, None);
        link::follow(
            "tannoy-board",
            move || link::connect_unix(&sock, &hello),
            |line| serde_json::from_str::<Event>(line).ok(),
            move |l| tx.send_blocking(Msg::Link(l)).is_ok(),
        );
        boot::run_loop(rx, (drawers, watches), move |msg| board.handle(msg));
    });
    app.run_with_args::<&str>(&[])
}
