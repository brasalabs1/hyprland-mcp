#!/usr/bin/env python3
"""Synthetic GTK fixture: app events only, no outside data."""
import argparse
import json
import os
import time

import gi
gi.require_version('Gtk', '4.0')
from gi.repository import Gtk, GLib

p = argparse.ArgumentParser()
p.add_argument('--events', required=True)
p.add_argument('--token', required=True)
a = p.parse_args()
if not a.token.isascii() or not a.token.isalnum():
    raise ValueError('invalid fixture token')

def event(name, **values):
    with open(a.events, 'a', encoding='utf-8') as f:
        f.write(json.dumps(dict(event=name, t=time.monotonic_ns(), **values)) + '\n')

def activate(app):
    win = Gtk.ApplicationWindow(application=app, title='HYPR-MCP-PROBE-' + a.token)
    win.set_default_size(640, 400)
    win.set_decorated(False)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=16)
    win.set_child(box)
    entry = Gtk.Entry()
    entry.set_placeholder_text('Synthetic editor')
    entry.connect('changed', lambda e: event('text', value=e.get_text()))
    entry.connect('activate', lambda _: event('enter'))
    box.append(entry)
    button = Gtk.Button(label='Synthetic action')
    button.set_hexpand(True)
    button.set_vexpand(True)
    button.connect('clicked', lambda *_: event('button'))
    box.append(button)
    drag_area=Gtk.DrawingArea()
    drag_area.set_content_width(120)
    drag_area.set_content_height(64)
    box.append(drag_area)
    scroll_area=Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    scroll_area.set_size_request(-1,42)
    scroll_area.append(Gtk.Label(label='Synthetic wheel target'))
    box.append(scroll_area)
    right=Gtk.GestureClick.new()
    right.set_button(3)
    right.connect('released',lambda *_:event('right'))
    drag_area.add_controller(right)
    drag=Gtk.GestureDrag.new()
    drag.set_button(1)
    drag.connect('drag-end',lambda _,dx,dy:event('drag_end',dx=dx,dy=dy))
    drag_area.add_controller(drag)
    win.connect('close-request',lambda *_:(event('close'),False)[1])
    tabs = Gtk.Notebook()
    tabs.append_page(Gtk.Label(label='Synthetic first'), Gtk.Label(label='First'))
    tabs.append_page(Gtk.Label(label='Synthetic second'), Gtk.Label(label='Second'))
    tabs.connect('switch-page', lambda _, _page, idx: event('tab', index=idx))
    box.append(tabs)
    # Use the proven GTK box bubble-phase path; target a dedicated harmless
    # noninteractive child rather than an actionable button.
    scroll = Gtk.EventControllerScroll.new(Gtk.EventControllerScrollFlags.BOTH_AXES)
    def on_scroll(controller, dx, dy):
        position=None
        try:
            current=controller.get_current_event()
            raw=current.get_position()
            if len(raw)==3 and raw[0]:
                position=list(raw[1:])
            elif len(raw)==2:
                position=list(raw)
        except Exception:
            # Some GDK versions don't expose scroll coordinates. dx/dy
            # and receipt still prove actual wheel delivery to this window.
            pass
        event('scroll', dx=dx, dy=dy, position=position)
        return False
    box.add_controller(scroll)
    win.present()
    entry.grab_focus()
    def geometry():
        good, rect = button.compute_bounds(win)
        entry_good, entry_rect = entry.compute_bounds(win)
        drag_good, drag_rect = drag_area.compute_bounds(win)
        wheel_good, wheel_rect = scroll_area.compute_bounds(win)
        if good and entry_good and drag_good and wheel_good:
            event('geometry', width=win.get_width(), height=win.get_height(),
                  button=[rect.get_x(), rect.get_y(), rect.get_width(), rect.get_height()],
                  entry=[entry_rect.get_x(), entry_rect.get_y(), entry_rect.get_width(), entry_rect.get_height()],
                  drag_area=[drag_rect.get_x(),drag_rect.get_y(),drag_rect.get_width(),drag_rect.get_height()],
                  scroll_area=[wheel_rect.get_x(),wheel_rect.get_y(),wheel_rect.get_width(),wheel_rect.get_height()])
        return True
    GLib.timeout_add(250, geometry)
    event('ready', pid=os.getpid(), title=win.get_title())
    GLib.timeout_add_seconds(180, lambda: (app.quit(), False)[1])

app = Gtk.Application(application_id='org.hyprmcp.Probe' + a.token)
app.connect('activate', activate)
app.run([])
