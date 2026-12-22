#! /usr/bin/env nix-shell
#! nix-shell -i python3 -p "python3.withPackages (ps: [ ps.pygobject3 ])" glib gobject-introspection
"""A stand-in for org.freedesktop.ScreenSaver on the session bus. Usage: fake-screensaver.py LOG
Each call is a line in LOG: `Inhibit <app> <reason> -> <cookie>` or `UnInhibit <cookie>`.
Writes `ready` into LOG's directory's `screensaver-ready` once it owns the name."""
import os, sys
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

log = sys.argv[1]
XML = """<node><interface name="org.freedesktop.ScreenSaver">
<method name="Inhibit"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="u" direction="out"/></method>
<method name="UnInhibit"><arg type="u" direction="in"/></method>
<method name="SimulateUserActivity"/>
</interface></node>"""
cookie = [100]

def note(line):
    with open(log, "a") as f:
        f.write(line + "\n")

def call(conn, sender, path, iface, method, params, inv):
    if method == "Inhibit":
        cookie[0] += 1
        app, reason = params.unpack()
        note(f"Inhibit {app} {reason} -> {cookie[0]}")
        inv.return_value(GLib.Variant("(u)", (cookie[0],)))
    elif method == "UnInhibit":
        note(f"UnInhibit {params.unpack()[0]}")
        inv.return_value(None)
    else:
        note(method)
        inv.return_value(None)

def acquired(conn, name):
    for p in ("/org/freedesktop/ScreenSaver", "/ScreenSaver"):
        conn.register_object(p, Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], call, None, None)

def got_name(conn, name):
    open(os.path.join(os.path.dirname(log), "screensaver-ready"), "w").close()

Gio.bus_own_name(Gio.BusType.SESSION, "org.freedesktop.ScreenSaver", Gio.BusNameOwnerFlags.NONE,
                 acquired, got_name, None)
GLib.MainLoop().run()
