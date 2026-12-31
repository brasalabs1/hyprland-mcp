#!/usr/bin/env python3
"""Synthetic changing visual surface for a short authorized recording."""
import argparse
import json
import time
import gi
gi.require_version('Gtk','4.0')
from gi.repository import Gtk, GLib

p=argparse.ArgumentParser()
p.add_argument('--events',required=True)
p.add_argument('--token',required=True)
a=p.parse_args()
assert a.token.isascii() and a.token.isalnum()
def event(kind,**values):
    with open(a.events,'a',encoding='utf-8') as f:
        f.write(json.dumps(dict(event=kind,t=time.monotonic_ns(),**values))+'\n')

def activate(app):
    w=Gtk.ApplicationWindow(application=app,title='HYPR-MCP-PROBE-'+a.token)
    w.set_default_size(480,320)
    w.set_decorated(False)
    box=Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    label=Gtk.Label(label='Synthetic recording frame 0')
    area=Gtk.DrawingArea()
    area.set_hexpand(True)
    area.set_vexpand(True)
    box.append(label)
    box.append(area)
    w.set_child(box)
    counter=0
    def draw(_,cr,width,height):
        color=((.12,.32,.76),(.78,.26,.24),(.21,.64,.36),(.72,.48,.14))[counter%4]
        cr.set_source_rgb(*color)
        cr.paint()
    area.set_draw_func(draw)
    def advance():
        nonlocal counter
        counter+=1
        label.set_text('Synthetic recording frame '+str(counter))
        area.queue_draw()
        event('tick',index=counter)
        return True
    w.present()
    def geometry():
        if w.get_width()>0 and w.get_height()>0:
            event('geometry',width=w.get_width(),height=w.get_height())
            return False
        return True
    GLib.timeout_add(150,geometry)
    GLib.timeout_add(420,advance)
    event('ready')
    GLib.timeout_add_seconds(60,lambda:(app.quit(),False)[1])

app=Gtk.Application(application_id='org.hyprmcp.Probe'+a.token)
app.connect('activate',activate)
app.run([])
