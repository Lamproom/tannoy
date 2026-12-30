#!/usr/bin/env python3
"""The parts of a desktop Tannoy watches, faked for tools/e2e.sh.

    fake-desktop.py hyprland <socket path>   # Hyprland's .socket2.sock
    fake-desktop.py swaync                   # swaync's do not disturb
    fake-desktop.py logbook <socket path>    # Logbook's daemon
    fake-desktop.py niri <socket path>       # niri's IPC, for its casts

All take commands on stdin. hyprland sends each line to whoever is
connected (`\\xNN` escapes make any byte). swaync takes `on`, `off`, `hang`
(stop answering) and `answer`. logbook takes `on` and `off`: whether it
records the screen. niri takes `on` and `off` (something like wf-recorder copies
the screen), `hang` (connections are accepted and nothing is said) and `answer`.
"""

import json
import os
import socket
import sys
import threading


def hyprland(path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if os.path.exists(path):
        os.remove(path)
    server = socket.socket(socket.AF_UNIX)
    server.bind(path)
    server.listen()
    clients = []

    def accept():
        while True:
            conn, _ = server.accept()
            clients.append(conn)
            print("connected", flush=True)

    threading.Thread(target=accept, daemon=True).start()
    for line in sys.stdin:
        data = line.rstrip("\n").encode().decode("unicode_escape").encode("latin-1") + b"\n"
        for c in clients[:]:
            try:
                c.sendall(data)
            except OSError:
                clients.remove(c)
    os.remove(path)


def logbook(path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    server = socket.socket(socket.AF_UNIX)
    server.bind(path)
    server.listen()
    state = {"on": False}
    bars = []

    def bar_line():
        return (json.dumps({"class": ["screen"] if state["on"] else ["off"]}) + "\n").encode()

    def serve(conn):
        cmd = json.loads(conn.makefile().readline() or "{}")
        if cmd.get("cmd") == "subscribe":
            bars.append(conn)
            conn.sendall(bar_line())
        elif cmd.get("cmd") == "snapshot":
            screen = {"phase": "recording"} if state["on"] else None
            conn.sendall((json.dumps({"ok": True, "snapshot": {"screen": screen}}) + "\n").encode())
            conn.close()

    def accept():
        while True:
            conn, _ = server.accept()
            threading.Thread(target=serve, args=(conn,), daemon=True).start()

    threading.Thread(target=accept, daemon=True).start()
    for line in sys.stdin:
        state["on"] = line.strip() == "on"
        for c in bars[:]:
            try:
                c.sendall(bar_line())
            except OSError:
                bars.remove(c)
    os.remove(path)


def niri(path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    server = socket.socket(socket.AF_UNIX)
    server.bind(path)
    server.listen()
    state = {"on": False, "hang": False}
    streams = []

    def casts():
        return [{
            "stream_id": 1, "session_id": 1, "kind": "WlrScreencopy",
            "target": {"Output": {"name": "DP-1"}}, "is_dynamic_target": False,
            "is_active": True, "pid": 1, "pw_node_id": None,
        }] if state["on"] else []

    def send(conn, value):
        conn.sendall((json.dumps(value) + "\n").encode())

    def serve(conn):
        asked = conn.makefile().readline().strip()
        if state["hang"] or not asked:
            return
        if asked == '"EventStream"':
            send(conn, {"Ok": "Handled"})
            send(conn, {"WindowsChanged": {"windows": []}})
            send(conn, {"CastsChanged": {"casts": casts()}})
            streams.append(conn)
        else:
            send(conn, {"Ok": {"Casts": casts()}} if asked == '"Casts"' else {"Err": "no"})
            conn.close()

    def accept():
        while True:
            conn, _ = server.accept()
            held.append(conn)
            threading.Thread(target=serve, args=(conn,), daemon=True).start()

    held = []
    threading.Thread(target=accept, daemon=True).start()
    for line in sys.stdin:
        cmd = line.strip()
        if cmd in ("hang", "answer"):
            state["hang"] = cmd == "hang"
            if state["hang"]:
                for c in streams:
                    c.shutdown(socket.SHUT_RDWR)
                streams.clear()
            continue
        state["on"] = cmd == "on"
        for c in list(streams):
            try:
                if state["on"]:
                    send(c, {"CastStartedOrChanged": {"cast": casts()[0]}})
                else:
                    send(c, {"CastStopped": {"stream_id": 1}})
            except OSError:  # a daemon that was restarted
                streams.remove(c)
    os.remove(path)


def swaync():
    from gi.repository import Gio, GLib

    name, path = "org.erikreider.swaync.cc", "/org/erikreider/swaync/cc"
    node = Gio.DBusNodeInfo.new_for_xml(
        f'<node><interface name="{name}"><method name="GetDnd">'
        '<arg direction="out" type="b"/></method></interface></node>'
    )
    state = {"dnd": False, "hang": False, "conn": None}

    def call(conn, sender, p, iface, method, params, inv):
        if not state["hang"]:
            inv.return_value(GLib.Variant("(b)", (state["dnd"],)))

    def on_bus(conn, _):
        state["conn"] = conn
        conn.register_object(path, node.interfaces[0], call, None, None)

    def command(cmd):
        if cmd in ("on", "off"):
            state["dnd"] = cmd == "on"
            state["conn"].emit_signal(
                None, path, name, "SubscribeV2",
                GLib.Variant("(ubbb)", (0, state["dnd"], False, False)),
            )
        else:
            state["hang"] = cmd == "hang"

    def read():
        for line in sys.stdin:
            GLib.idle_add(command, line.strip())
        os._exit(0)

    threading.Thread(target=read, daemon=True).start()
    Gio.bus_own_name(Gio.BusType.SESSION, name, Gio.BusNameOwnerFlags.NONE, on_bus, None, None)
    GLib.MainLoop().run()


if __name__ == "__main__":
    if sys.argv[1:2] == ["hyprland"]:
        hyprland(sys.argv[2])
    elif sys.argv[1:2] == ["logbook"]:
        logbook(sys.argv[2])
    elif sys.argv[1:2] == ["niri"]:
        niri(sys.argv[2])
    elif sys.argv[1:] == ["swaync"]:
        swaync()
    else:
        sys.exit(__doc__)
