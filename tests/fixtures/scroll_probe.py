#!/usr/bin/env python3
"""Minimal synthetic GTK wheel receipt, separate from the multi-widget UI."""
import argparse
import json
import time
import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, GLib

p=argparse.ArgumentParser()
p.add_argument("--events",required=True)
p.add_argument("--token",required=True)
a=p.parse_args()
assert a.token.isascii() and a.token.isalnum()
def event(kind,**values):
    with open(a.events,"a",encoding="utf-8") as f:
        f.write(json.dumps(dict(event=kind,t=time.monotonic_ns(),**values))+"\n")

def activate(app):
    w=Gtk.ApplicationWindow(application=app,title="HYPR-MCP-PROBE-"+a.token)
    w.set_default_size(600,350)
    box=Gtk.Box(orientation=Gtk.Orientation.VERTICAL,spacing=12)
    for side in ("top","bottom","start","end"):
        getattr(box,"set_margin_"+side)(24)
    w.set_child(box)
    box.append(Gtk.Label(label="Synthetic wheel probe"))
    entry=Gtk.Entry()
    entry.set_placeholder_text("Synthetic text")
    box.append(entry)
    button=Gtk.Button(label="Synthetic action")
    box.append(button)
    scroll=Gtk.EventControllerScroll.new(Gtk.EventControllerScrollFlags.BOTH_AXES)
    scroll.connect("scroll",lambda _,dx,dy:(event("scroll",dx=dx,dy=dy),False)[1])
    box.add_controller(scroll)
    box.append(Gtk.Label(label="Synthetic local fixture only"))
    w.present()
    entry.grab_focus()
    def geometry():
        good,r=box.compute_bounds(w)
        if good:
            event("geometry",width=w.get_width(),height=w.get_height(),
                  box=[r.get_x(),r.get_y(),r.get_width(),r.get_height()])
        return True
    GLib.timeout_add(250,geometry)
    event("ready")
    GLib.timeout_add_seconds(150,lambda:(app.quit(),False)[1])

app=Gtk.Application(application_id="org.hyprmcp.Probe"+a.token)
app.connect("activate",activate)
app.run([])
