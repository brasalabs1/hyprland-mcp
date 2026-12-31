#!/usr/bin/env python3
"""Opt-in supplemental local-session E2E. No image retention or user-app input."""
import argparse
import base64
import json
from pathlib import Path
import secrets
import struct
import subprocess
import tempfile
import time

from e2e_mcp import Client, Fixture, Report, Unsupported, active, require_active, until, capture, jpeg_dimensions

def workspace(c):
    current=[w["id"] for w in c.call("list_workspaces")[0]["items"] if w.get("active")]
    assert len(current)==1,"active workspace not uniquely observable"
    return current[0]

def image_header(c,name,args,fmt):
    data,result=c.call(name,args)
    images=[x for x in result["content"] if x["type"]=="image"]
    assert len(images)==1 and images[0]["mimeType"]=="image/"+fmt
    img=base64.b64decode(images[0]["data"],validate=True)
    assert len(img)<=16*1024*1024
    if fmt=="jpeg": dims=jpeg_dimensions(img)
    else:
        assert img[:8]==b"\x89PNG\r\n\x1a\n" and img[12:16]==b"IHDR"
        dims=struct.unpack(">II",img[16:24])
    assert dims==(data["width"],data["height"])
    assert data["snapshot_id"] and 0<dims[0]<=4096 and 0<dims[1]<=2160
    # Never retain, display, write or transmit captured pixels beyond local MCP.
    return data,dims

def start(root,c,script="gtk_probe.py"):
    fixture=Fixture(root,"T"+secrets.token_hex(6),script)
    try:
        fixture.wait(lambda r:r["event"]=="ready")
        fixture.find(c)
        require_active(c,fixture)
        fixture.wait(lambda r:r["event"]=="geometry" and r["width"]>0 and r["height"]>0)
        time.sleep(.4)
        require_active(c,fixture)
        return fixture
    except BaseException:
        fixture.close()
        raise

def focus_workspace_roundtrip(c,root):
    original=active(c)
    base=workspace(c)
    destinations=[w["id"] for w in c.call("list_workspaces")[0]["items"]
                  if isinstance(w["id"],int) and w["id"]>0 and w["id"]!=base and w["windows"]==0]
    if not destinations: raise Unsupported("no existing empty regular workspace")
    dest=destinations[0]
    f=start(root,c)
    try:
        require_active(c,f)
        assert f.find(c)["workspace_id"]==base
        # Confirm destination still empty, so no real app is displaced.
        assert any(w["id"]==dest and w["windows"]==0 for w in c.call("list_workspaces")[0]["items"])
        c.call("move_window",{"window_id":f.id,"workspace_id":dest})
        until(lambda:f.find(c)["workspace_id"]==dest)
        assert workspace(c)==base and active(c)[0] in (original[0],None), "unexpected user focus change"
        c.call("focus_workspace",{"workspace_id":dest})
        until(lambda:workspace(c)==dest and active(c)[0]==f.id)
        require_active(c,f)
        c.call("move_window",{"window_id":f.id,"workspace_id":base})
        until(lambda:f.find(c)["workspace_id"]==base)
        # Restore the prior workspace only if the user did not change focus.
        if workspace(c)==dest:
            assert active(c)[0] in (None,f.id), "user changed focus; not forcing restore"
            c.call("focus_workspace",{"workspace_id":base})
        until(lambda:workspace(c)==base)
    finally:
        # Closing our own PID is safe even if user focus changed; don't force focus.
        f.close()

def monitor_images(c,root):
    monitors=c.call("list_monitors")[0]["items"]
    if len(monitors)!=1: raise Unsupported("screen test requires exactly one monitor")
    m=monitors[0]
    if m["scale"]!=1 or m["transform"]!=0: raise Unsupported("screen test requires unit-scale unrotated monitor")
    f=start(root,c)
    try:
        require_active(c,f)
        c.call("set_window_state",{"window_id":f.id,"fullscreen":True})
        until(lambda:f.find(c)["fullscreen"]&2)
        time.sleep(.8)
        def check_target():
            require_active(c,f)
            w=f.find(c)
            assert w["fullscreen"]&2 and w["monitor_id"]==m["id"]
            assert w["at"]==[m["x"],m["y"]] and w["size"]==[m["width"],m["height"]], "fixture does not cover explicit output"
        check_target()
        # Retry only read-only, explicitly NO_EFFECT stale geometry; allow
        # compositor animation settling, never repeat mutation/input.
        for attempt in range(3):
            check_target()
            try:
                screen,dims=image_header(c,"capture_screen",{"output_id":m["id"],"format":"jpeg"},"jpeg")
                break
            except AssertionError as e:
                if attempt==2 or not str(e).startswith("capture_screen: stale (NO_EFFECT)"): raise
                time.sleep(.35)
        assert dims==(m["width"],m["height"])
        assert screen["source"]=="output"
        rect={"x":m["x"]+m["width"]//2-100,"y":m["y"]+m["height"]//2-60,"width":200,"height":120}
        check_target()
        region,dims=image_header(c,"capture_region",{"snapshot_id":screen["snapshot_id"],"rect":rect,"format":"png"},"png")
        assert dims==(200,120) and region["source"]=="region" and region["logical_rect"]==rect
        check_target()
    finally:
        try:
            if active(c)[0]==f.id and f.find(c)["fullscreen"]&2:
                c.call("set_window_state",{"window_id":f.id,"fullscreen":False})
                until(lambda:not(f.find(c)["fullscreen"]&2))
        finally:
            f.close()

def cooperative_cancel(c,root):
    f=start(root,c)
    try:
        require_active(c,f)
        c._id+=1
        wait_id=c._id
        c.send("tools/call",{"name":"wait_for","arguments":{
            "window_id":f.id,"predicate":"closed","timeout_ms":4000}},wait_id)
        time.sleep(.2)
        c._id+=1
        cancel_id=c._id
        c.send("tools/call",{"name":"desktop_cancel","arguments":{
            "operation_id":"integer:"+str(wait_id)}},cancel_id)
        replies={}
        deadline=time.monotonic()+3
        while len(replies)<2:
            msg=c._q.get(timeout=max(.01,deadline-time.monotonic()))
            if isinstance(msg,Exception): raise msg
            assert msg.get("id") in (wait_id,cancel_id), "unexpected response"
            replies[msg["id"]]=msg["result"]
        def receipt(r):
            return r.get("structuredContent") or json.loads(next(x["text"] for x in r["content"] if x["type"]=="text"))
        cancel=receipt(replies[cancel_id])
        waited=receipt(replies[wait_id])
        assert not replies[cancel_id].get("isError") and cancel["result"]["cancellation_requested"] is True
        assert replies[wait_id].get("isError") and waited["state"]=="NO_EFFECT"
        assert waited["result"]["error"]["code"]=="cancelled"
        require_active(c,f)
    finally:
        f.close()

def horizontal_scroll(c,root):
    f=start(root,c,"scroll_probe.py")
    try:
        w=f.find(c)
        require_active(c,f)
        frame=capture(c,f)
        if frame.get("pointer_eligible") is not True: raise Unsupported("window-only snapshot not eligible")
        point={"x":w["size"][0]//2,"y":w["size"][1]//2}
        x,y,bw,bh=f.wait(lambda r:r["event"]=="geometry")["box"]
        assert x+4<point["x"]<x+bw-4 and y+4<point["y"]<y+bh-4
        before=f.count("scroll")
        require_active(c,f)
        def cursor():
            q=subprocess.run(["hyprctl","-j","cursorpos"],capture_output=True,check=True,text=True,timeout=2)
            v=json.loads(q.stdout)
            return v["x"],v["y"]
        original_cursor=cursor()
        data,_=c.call("scroll",{"window_id":f.id,"snapshot_id":frame["snapshot_id"],"point":point,"axis":"horizontal","amount":1},negative=True)
        assert data is not None and data["error"]["code"]=="unsupported","horizontal scroll not explicitly unsupported"
        time.sleep(.3)
        assert f.count("scroll")==before,"unsupported horizontal request delivered input"
        assert cursor()==original_cursor,"unsupported horizontal request moved cursor"
        require_active(c,f)
    finally: f.close()

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",required=True,type=Path)
    p.add_argument("--desktop",action="store_true")
    p.add_argument("--allow-screen",action="store_true",help="EXPLICIT opt-in for full-output and region image header validation while synthetic window covers output")
    p.add_argument("--horizontal-scroll",action="store_true",help="verify unsupported horizontal scroll has no cursor or fixture effect")
    a=p.parse_args()
    if not a.desktop: p.error("--desktop required for this supplemental suite")
    c=Client(a.binary.resolve())
    report=Report()
    try:
        c.initialize()
        with tempfile.TemporaryDirectory(prefix="hyprmcp-supplemental-") as td:
            root=Path(td)
            report.run("focus_workspace existing empty workspace and restore",lambda:focus_workspace_roundtrip(c,root))
            if a.allow_screen:
                report.run("fullscreen synthetic monitor JPEG + scoped region PNG headers",lambda:monitor_images(c,root))
            else: report.record("NOT_TESTED","screen/region","requires --allow-screen")
            if a.horizontal_scroll: report.run("horizontal wheel unsupported with no effect",lambda:horizontal_scroll(c,root))
            else: report.record("NOT_TESTED","horizontal wheel","requires --horizontal-scroll")
            report.run("cancel active read-only wait and preserve focused fixture",lambda:cooperative_cancel(c,root))
            report.run("cancel nonexistent operation no effect",lambda:c.call("desktop_cancel",{"operation_id":"string:synthetic-unregistered"},negative=True))
    except Exception as e: report.record("FAIL","supplemental suite",str(e))
    finally: c.close()
    print("SUMMARY",json.dumps(report.counts,sort_keys=True))
    return int(report.counts["FAIL"]!=0)
if __name__=="__main__": raise SystemExit(main())
