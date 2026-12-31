#!/usr/bin/env python3
"""Bounded independent MCP client; requires explicit --desktop for synthetic GUI."""
import argparse
import base64
import json
import os
from pathlib import Path
import queue
import secrets
import struct
import subprocess
import sys
import tempfile
import threading
import time

TOOLS = set("""desktop_status desktop_cancel list_monitors list_workspaces
list_windows active_window focus_workspace focus_window move_window resize_window
set_window_state close_window capture_screen capture_region capture_window
move_pointer click drag scroll type_text press_key accessibility_tree activate_element
set_element_text list_apps launch_app list_packages package_info wait_for""".split())
GUIDES = {"hyprland://guide/"+name for name in
          "overview apps windows vision input accessibility tabs background recovery packages".split()}
MAX_LINE = 24 * 1024 * 1024
STATES = {"NO_EFFECT", "APPLIED_UNVERIFIED", "APPLIED_VERIFIED", "UNKNOWN"}

class Unsupported(Exception):
    pass

class Client:
    def __init__(self, binary, env=None):
        self.p = subprocess.Popen([str(binary)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, bufsize=0, env=env)
        self._q = queue.Queue(maxsize=4)
        self._id = 0
        threading.Thread(target=self._reader, daemon=True).start()

    def _reader(self):
        try:
            while True:
                line = self.p.stdout.readline(MAX_LINE + 1)
                if not line:
                    self._q.put(EOFError("MCP stdout closed")); break
                if len(line) > MAX_LINE or not line.endswith(b"\n"):
                    self._q.put(ValueError("oversized/non-framed MCP stdout")); break
                self._q.put(json.loads(line))
        except Exception as e:
            self._q.put(e)

    def send(self, method, params=None, rid=None):
        msg = {"jsonrpc": "2.0", "method": method}
        if rid is not None: msg["id"] = rid
        if params is not None: msg["params"] = params
        self.p.stdin.write(json.dumps(msg).encode() + b"\n")
        self.p.stdin.flush()

    def rpc(self, method, params=None, timeout=12):
        self._id += 1
        rid = self._id
        self.send(method, params, rid)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                msg = self._q.get(timeout=max(0.01, deadline-time.monotonic()))
            except queue.Empty as e:
                raise TimeoutError(method + " response timed out") from e
            if isinstance(msg, Exception): raise msg
            assert msg.get("jsonrpc") == "2.0", "invalid JSON-RPC envelope"
            if msg.get("id") == rid: return msg
            assert "method" in msg and "id" not in msg, "unexpected/unhandled response"
        raise TimeoutError(method)

    def initialize(self):
        response = self.rpc("initialize", {"protocolVersion":"2025-03-26", "capabilities":{},
                            "clientInfo":{"name":"hyprland-mcp-e2e","version":"1.0"}})
        assert "result" in response, "MCP initialization rejected"
        assert response["result"]["protocolVersion"], "no negotiated protocol"
        capabilities=response["result"].get("capabilities",{})
        assert "tools" in capabilities and "resources" in capabilities, "tools/resources capability absent"
        self.send("notifications/initialized")

    def call(self, name, args=None, *, negative=False):
        msg = self.rpc("tools/call", {"name":name,"arguments":args or {}})
        if "error" in msg:
            assert negative, f"{name}: unexpected protocol error code={msg['error'].get('code')}"
            return None, None
        result = msg["result"]
        assert isinstance(result.get("content"), list), f"{name}: absent MCP content"
        out = result.get("structuredContent")
        if out is None:
            out = json.loads(next(x["text"] for x in result["content"] if x["type"]=="text"))
        assert out["operation"] == name and out["state"] in STATES
        assert isinstance(out.get("elapsed_ms"), int) and out.get("request_id")
        data = out.get("result", {})
        if negative:
            assert result.get("isError") is True, f"{name}: invalid request accepted"
            assert out["state"] == "NO_EFFECT", f"{name}: negative request not safely rejected"
            return data, result
        if result.get("isError"):
            err = data.get("error", {})
            if err.get("code") == "unsupported":
                raise Unsupported(f"{name}: {err.get('message','backend unsupported')}")
            # Server messages are fixed diagnostics, never raw exceptions or application data.
            detail=" ".join(str(err.get("message","")).split())[:400]
            raise AssertionError(f"{name}: {err.get('code','error')} ({out['state']}): {detail}")
        assert out["state"] != "UNKNOWN", f"{name}: effect unknown; no retry"
        return data, result

    def close(self):
        if self.p.stdin: self.p.stdin.close()
        try: self.p.wait(timeout=2)
        except subprocess.TimeoutExpired:
            self.p.terminate()
            try: self.p.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.p.kill(); self.p.wait(timeout=2)

class Report:
    def __init__(self): self.counts = {"PASS":0,"FAIL":0,"UNSUPPORTED":0,"NOT_TESTED":0}
    def record(self, verdict, name, reason=""):
        self.counts[verdict] += 1
        print(f"{verdict} {name}" + (": "+reason if reason else ""), flush=True)
    def run(self, name, fn):
        try:
            value = fn()
        except Unsupported as e:
            self.record("UNSUPPORTED", name, str(e))
            return None
        except Exception as e:
            self.record("FAIL", name, str(e))
            return None
        self.record("PASS", name)
        return value

def until(poll, timeout=4.0):
    end = time.monotonic()+timeout
    while time.monotonic()<end:
        val=poll()
        if val: return val
        time.sleep(.1)
    raise AssertionError("observable postcondition timed out")

class Fixture:
    def __init__(self, root, token):
        self.title = 'HYPR-MCP-PROBE-' + token
        self.events = root / (token+'.jsonl')
        self.events.touch(mode=0o600)
        self.p = subprocess.Popen([sys.executable, str(Path(__file__).parent/"fixtures/gtk_probe.py"),
                                   "--events",str(self.events),"--token",token],
                                  stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        self.id = None

    def records(self):
        if self.events.stat().st_size > 2*1024*1024: raise AssertionError("fixture log exceeds bound")
        result=[]
        for line in self.events.read_text().splitlines():
            try: result.append(json.loads(line))
            except json.JSONDecodeError: continue
        return result

    def wait(self, predicate):
        return until(lambda: next((r for r in reversed(self.records()) if predicate(r)),None))

    def find(self, c):
        # Read titles only of the unique explicitly created application, not other apps.
        # GTK Wayland app id is predictable; verify title and unique exact ID.
        app='org.hyprmcp.Probe'+self.title.split('-')[-1]
        def poll():
            windows=c.call("list_windows", {"app":app, "include_title":True})[0]["windows"]
            hit=[w for w in windows if w.get("title")==self.title and w.get("app")==app]
            assert len(hit)<=1, "ambiguous probe window"
            return hit[0] if hit else None
        w=until(poll)
        self.id=w["window_id"]
        return w

    def count(self, event): return sum(r["event"]==event for r in self.records())

    def close(self):
        if self.p.poll() is None:
            self.p.terminate()
            try: self.p.wait(timeout=2)
            except subprocess.TimeoutExpired: self.p.kill(); self.p.wait(timeout=2)

def active(c):
    window = c.call("active_window")[0].get("window") or {}
    return window.get("window_id"), window.get("workspace_id")

def require_active(c, fixture):
    assert active(c)[0] == fixture.id, "test fixture lost focus; refusing input"

def jpeg_dimensions(data):
    assert data[:2] == b"\xff\xd8", "invalid JPEG signature"
    i=2
    while i+5<len(data):
        assert data[i]==255, "invalid JPEG marker"
        while i<len(data) and data[i]==255: i+=1
        marker=data[i]; i+=1
        if marker in (0xd8,0xd9) or 0xd0<=marker<=0xd7: continue
        n=int.from_bytes(data[i:i+2],"big")
        assert n>=2 and i+n<=len(data), "invalid JPEG segment"
        if marker in (0xc0,0xc1,0xc2,0xc3,0xc5,0xc6,0xc7,0xc9,0xca,0xcb,0xcd,0xce,0xcf):
            return struct.unpack(">HH",data[i+3:i+7])[::-1]
        i+=n
    raise AssertionError("JPEG dimensions missing")

def capture(c, f, fmt="jpeg"):
    data, result = c.call("capture_window", {"window_id":f.id,"format":fmt})
    images=[x for x in result["content"] if x["type"]=="image"]
    assert len(images)==1
    assert images[0]["mimeType"]=="image/"+fmt
    img=base64.b64decode(images[0]["data"],validate=True)
    assert len(img)<=16*1024*1024
    if fmt=="jpeg": width,height=jpeg_dimensions(img)
    else:
        assert img[:8]==b"\x89PNG\r\n\x1a\n"
        width,height=struct.unpack(">II",img[16:24])
    assert (width,height)==(data["width"],data["height"])
    assert 0<width<=4096 and 0<height<=4096
    assert data.get("snapshot_id") and data.get("logical_rect")
    return data

def tree_node(c, f, predicate):
    tree=c.call("accessibility_tree",{"window_id":f.id,"max_depth":10,"max_nodes":100})[0]
    nodes=[n for n in tree["nodes"] if predicate(n)]
    assert len(nodes)==1, "semantic node absent or ambiguous"
    return {"window_id":f.id,"observation_id":tree["observation_id"],"node_id":nodes[0]["node_id"]}

def launch_suite(c, report, marker, desktop_id):
    def test():
        listed=c.call("list_apps",{"query":desktop_id})[0]["apps"]
        assert len(listed)==1 and listed[0]["application_id"]==desktop_id
        assert not marker.exists(), "fixture unexpectedly already launched"
        c.call("launch_app",{"application_id":desktop_id})
        until(marker.is_file)
    report.run("launch exact temporary desktop entry + marker receipt",test)
    report.run("unknown desktop entry rejected",lambda:c.call("launch_app",{"application_id":"hyprmcp-missing.desktop"},negative=True))

def resources_suite(c, report, test_file):
    def listing():
        response=c.rpc("resources/list")
        assert "result" in response, "resource listing rejected"
        result=response["result"]
        found=result["resources"]
        assert len(found)==10 and {r["uri"] for r in found}==GUIDES
        assert not result.get("nextCursor"), "unexpected resource pagination"
        assert all(r.get("mimeType")=="text/markdown" and r.get("name") for r in found)
    report.run("exact 10 static Markdown resource descriptors",listing)
    for uri in sorted(GUIDES):
        def read(uri=uri):
            response=c.rpc("resources/read",{"uri":uri})
            assert "result" in response,"registered resource read rejected"
            contents=response["result"]["contents"]
            assert len(contents)==1 and contents[0]["uri"]==uri
            assert contents[0].get("mimeType")=="text/markdown"
            assert isinstance(contents[0].get("text"),str) and contents[0]["text"].strip()
            assert "blob" not in contents[0]
        report.run("resource read "+uri.rsplit("/",1)[-1],read)
    for uri,description in [
        ("hyprland://guide/unknown","unregistered guide"),
        ("hyprland://guide/../overview","literal traversal"),
        ("hyprland://guide/%2e%2e/overview","encoded traversal"),
        (test_file.as_uri(),"local file URI")]:
        def reject(uri=uri):
            response=c.rpc("resources/read",{"uri":uri})
            assert "error" in response and "result" not in response,"unlisted URI accepted"
        report.run("resource rejects "+description,reject)

def desktop_suite(c, report, pointer=False):
    original=active(c)
    fixtures=[]
    with tempfile.TemporaryDirectory(prefix="hyprmcp-probes-") as td:
        try:
            def start_fixture():
                probe=Fixture(Path(td), "T"+secrets.token_hex(6))
                fixtures.append(probe)
                probe.wait(lambda r:r["event"]=="ready")
                probe.find(c)
                require_active(c,probe)
                return probe
            f=start_fixture()
            def foreground_text():
                require_active(c,f)
                before=f.count("text")
                c.call("type_text",{"window_id":f.id,"text":"mcp-probe","delivery":"foreground"})
                f.wait(lambda r:r["event"]=="text" and "mcp-probe" in r["value"])
                assert f.count("text")>before
                require_active(c,f)
            report.run("foreground text receipt",foreground_text)
            g=start_fixture()
            require_active(c,g)
            # Only synthetic windows are ever focused or mutated.
            other=active(c)
            def background_text():
                args=tree_node(c,f,lambda n:n.get("editable") and not n.get("sensitive"))
                c.call("set_element_text",dict(args,value="semantic-probe"))
                f.wait(lambda r:r["event"]=="text" and r["value"]=="semantic-probe")
                assert active(c)==other, "semantic background action stole focus"
            report.run("AT-SPI background set text",background_text)
            def background_button():
                before=f.count("button")
                args=tree_node(c,f,lambda n:n.get("name")=="Synthetic action" and "button" in n.get("role",""))
                c.call("activate_element",dict(args,action_index=0))
                until(lambda:f.count("button")==before+1)
                assert active(c)==other, "semantic click stole focus"
            report.run("AT-SPI background button",background_button)
            def background_tab():
                args=tree_node(c,f,lambda n:n.get("role")=="page tab list")
                c.call("activate_element",dict(args,selection_index=1))
                f.wait(lambda r:r["event"]=="tab" and r["index"]==1)
                assert active(c)==other, "semantic tab stole focus"
            def background_key():
                before=f.count("text")
                c.call("press_key",{"window_id":f.id,"key":"a","delivery":"background"})
                until(lambda:f.count("text")>before)
                assert active(c)==other and g.count("text")==0
            report.run("directed background key",background_key)
            report.run("AT-SPI background tab",background_tab)
            def inactive_capture():
                capture(c,f)
                assert active(c)==other, "capture stole focus"
            report.run("inactive window JPEG pixels/dimensions",inactive_capture)
            def background_move():
                w=f.find(c)
                ws=w["workspace_id"]
                assert active(c)==other
                c.call("set_window_state",{"window_id":f.id,"floating":True})
                until(lambda:f.find(c)["floating"] is True)
                assert active(c)==other, "float stole focus"
                dest=next((x["id"] for x in c.call("list_workspaces")[0]["items"]
                           if isinstance(x["id"],int) and x["id"]>0 and x["id"]!=ws),None)
                if dest is None:
                    raise Unsupported("no other existing regular workspace; no workspace created")
                try:
                    c.call("move_window",{"window_id":f.id,"workspace_id":dest})
                    until(lambda:f.find(c)["workspace_id"]==dest)
                    assert active(c)==other,"background move stole focus"
                finally:
                    if f.find(c)["workspace_id"]!=ws:
                        c.call("move_window",{"window_id":f.id,"workspace_id":ws})
                        until(lambda:f.find(c)["workspace_id"]==ws)
                assert active(c)==other
            report.run("float and move inactive synthetic window round-trip",background_move)
            def resize():
                w=f.find(c)
                c.call("set_window_state",{"window_id":f.id,"floating":True})
                until(lambda:f.find(c)["floating"] is True)
                desired=[620,440] if w["size"]!=[620,440] else [680,460]
                c.call("resize_window",{"window_id":f.id,"width":desired[0],"height":desired[1]})
                until(lambda:f.find(c)["size"]==desired)
                f.wait(lambda r:r["event"]=="geometry" and [r["width"],r["height"]]==desired)
                assert active(c)==other,"background resize stole focus"
            report.run("resize floating synthetic window exact dimensions",resize)
            def state_roundtrip():
                c.call("set_window_state",{"window_id":f.id,"floating":False})
                until(lambda:f.find(c)["floating"] is False)
                c.call("set_window_state",{"window_id":f.id,"floating":True})
                until(lambda:f.find(c)["floating"] is True)
                assert active(c)==other
                # Pointer backend refuses any overlapping mapped client, even below target.
                # Tile the exact fixture again to avoid self-created floating overlap.
                c.call("set_window_state",{"window_id":f.id,"floating":False})
                until(lambda:f.find(c)["floating"] is False)
                assert active(c)==other
            report.run("toggle exact window floating state round trip",state_roundtrip)
            def focus():
                c.call("focus_window",{"window_id":f.id})
                until(lambda:active(c)[0]==f.id)
            report.run("focus exact synthetic window",focus)
            require_active(c,f)
            def wait_focused():
                assert c.call("wait_for",{"window_id":f.id,"predicate":"focused","timeout_ms":1000})[0]["matched"] is True
                assert c.call("wait_for",{"window_id":f.id,"predicate":"closed","timeout_ms":100})[0]["matched"] is False
            report.run("wait_for focused and closed-negative",wait_focused)
            report.run("active window PNG dimensions",lambda:capture(c,f,"png"))
            # The exact point schema is local frame coordinates, snapshot validated by backend.
            def point_action(kind):
                require_active(c,f)
                frame=capture(c,f)
                if frame.get("pointer_eligible") is not True:
                    raise Unsupported("window-only snapshot not pointer eligible; no screen capture")
                w=f.find(c)
                geom=f.wait(lambda r:r["event"]=="geometry" and r["width"]==w["size"][0] and r["height"]==w["size"][1])
                x,y,width,height=geom["button"]
                point={"x":int(x+width/2),"y":int(y+height/2)}
                assert 0<=point["x"]<geom["width"] and 0<=point["y"]<geom["height"]
                before=f.count("button" if kind=="click" else "scroll")
                args={"window_id":f.id,"snapshot_id":frame["snapshot_id"],"point":point}
                if kind=="click": args.update(button="left",count=1)
                else: args.update(axis="vertical",amount=1)
                require_active(c,f)
                c.call(kind,args)
                until(lambda:f.count("button" if kind=="click" else "scroll")>before)
                require_active(c,f)
            def extra_pointer(kind):
                require_active(c,f)
                frame=capture(c,f)
                if frame.get("pointer_eligible") is not True:
                    raise Unsupported("window-only snapshot not pointer eligible")
                w=f.find(c)
                geom=f.wait(lambda r:r["event"]=="geometry" and [r["width"],r["height"]]==w["size"])
                x,y,width,height=geom["drag_area"]
                center={"x":int(x+width/2),"y":int(y+height/2)}
                assert width>40 and height>20
                args={"window_id":f.id,"snapshot_id":frame["snapshot_id"]}
                if kind=="right":
                    before=f.count("right")
                    c.call("click",dict(args,point=center,button="right"))
                    until(lambda:f.count("right")==before+1)
                else:
                    before=f.count("drag_end")
                    end={"x":center["x"]+10,"y":center["y"]+5}
                    c.call("drag",dict(args,points=[center,end],duration_ms=250,button="left"))
                    until(lambda:f.count("drag_end")==before+1)
                    f.wait(lambda r:r["event"]=="drag_end" and r["dx"]>=7 and r["dy"]>=2)
                require_active(c,f)
            if pointer:
                report.run("foreground native click receipt",lambda:point_action("click"))
                report.run("foreground native scroll receipt",lambda:point_action("scroll"))
                report.run("foreground native right click receipt",lambda:extra_pointer("right"))
                report.run("foreground native drag displacement and release",lambda:extra_pointer("drag"))
            else:
                report.record("NOT_TESTED","pointer events","requires exact eligible window-only snapshot; never capture other windows")
            # Stale ID should fail after exact probe window closes.
            dead=f.id
            def close():
                require_active(c,f)
                c.call("close_window",{"window_id":f.id,"confirm":False},negative=True)
                require_active(c,f)
                c.call("close_window",{"window_id":f.id,"confirm":True})
                f.wait(lambda r:r["event"]=="close")
                assert c.call("wait_for",{"window_id":dead,"predicate":"closed","timeout_ms":2500})[0]["matched"] is True
            report.run("explicit close synthetic window and wait_for closed",close)
            f.close()
            until(lambda: not c.call("list_windows",{"app":"org.hyprmcp.Probe"+f.title.split("-")[-1]})[0]["windows"])
            report.run("stale exact window ID rejected",lambda:c.call("focus_window",{"window_id":dead},negative=True))
            report.record("NOT_TESTED","focus workspace / fullscreen / maximize / cancel",
                          "not exercised in this E2E run; no coverage claimed")
            report.record("NOT_TESTED","full screen/region","capture only the synthetic window, never unrelated pixels")
        finally:
            for f in fixtures: f.close()
            # Never focus a user's real app to restore; compositor may restore implicitly.
            # Observe status without titles, and avoid printing private window IDs.
            try:
                restored=active(c)==original
                print("Cleanup: synthetic fixtures terminated; original focus "+("restored" if restored else "not restored by compositor; user chooses focus"))
            except Exception:
                print("Cleanup: synthetic fixtures terminated; focus restoration unverified")

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",required=True,type=Path)
    p.add_argument("--contract-only",action="store_true",help="validate stdio MCP tools/resources schemas without desktop session")
    p.add_argument("--desktop",action="store_true",help="explicitly allow synthetic GTK focus/input tests")
    p.add_argument("--pointer",action="store_true",help="allow pointer tests only with a window-only eligible snapshot; no full screen capture")
    a=p.parse_args()
    if a.pointer and not a.desktop: p.error("--pointer requires --desktop")
    if a.contract_only and a.desktop: p.error("--contract-only conflicts with --desktop")
    catalog=tempfile.TemporaryDirectory(prefix="hyprmcp-launch-")
    data=Path(catalog.name)
    apps=data/"applications"
    apps.mkdir()
    marker=data/"receipt"
    desktop_id="hyprmcp-test-"+secrets.token_hex(6)+".desktop"
    (apps/desktop_id).write_text("[Desktop Entry]\nType=Application\nName=HyprMCP Probe\nExec=/usr/bin/touch "+str(marker)+"\nTerminal=false\n")
    # Override only the MCP child catalog root; no real desktop entries are modified.
    env=dict(os.environ, XDG_DATA_HOME=str(data)) if a.desktop else None
    c=Client(a.binary.resolve(),env=env)
    report=Report()
    try:
        c.initialize()
        tools=c.rpc("tools/list")["result"]["tools"]
        names=[t["name"] for t in tools]
        assert len(names)==29 and set(names)==TOOLS, "tool catalog differs from expected 29 unique names"
        for tool in tools:
            assert tool.get("inputSchema",{}).get("type")=="object", "non-object input schema"
        report.record("PASS","MCP initialize + exact 29 tool schemas")
        # A disposable canary is used for the file: URI negative instead of querying real files.
        canary=data/"resource-canary.txt"
        canary.write_text("synthetic-resource-canary")
        resources_suite(c,report,canary)
        report.run("unknown tool rejected",lambda:c.call("__invalid_tool__",negative=True))
        report.run("unknown arg rejected",lambda:c.call("desktop_status",{"unexpected":True},negative=True))
        def oversized_frame():
            # The frame limit may reject before the JSON-RPC ID was read. Pipeline
            # the next valid frame, then require both the rejection and real recovery.
            c._id+=1
            bad_id=c._id
            c.send("tools/call",{"name":"type_text","arguments":{
                "window_id":"synthetic-invalid-target","text":"A"*(300*1024)}},bad_id)
            c._id+=1
            good_id=c._id
            c.send("tools/list",rid=good_id)
            error_seen=False
            list_seen=False
            deadline=time.monotonic()+12
            while not (error_seen and list_seen):
                remaining=deadline-time.monotonic()
                assert remaining>0,"bounded frame rejection/recovery timed out"
                try: response=c._q.get(timeout=remaining)
                except queue.Empty as e: raise AssertionError("bounded frame rejection/recovery timed out") from e
                if isinstance(response,Exception): raise response
                rid=response.get("id")
                if rid==good_id:
                    assert not list_seen and "result" in response
                    names=[t["name"] for t in response["result"]["tools"]]
                    assert len(names)==29 and set(names)==TOOLS,"MCP framing did not recover after rejection"
                    list_seen=True
                elif rid in (None,bad_id) and "error" in response:
                    assert not error_seen and "result" not in response
                    error_seen=True
                elif "method" in response and "id" not in response:
                    continue
                else:
                    raise AssertionError("oversized JSON frame not rejected at protocol boundary")
        report.run("oversized 300KiB frame rejected and transport recovers",oversized_frame)
        if a.contract_only:
            report.record("NOT_TESTED","local desktop inventory/effects","contract-only mode")
            print("SUMMARY",json.dumps(report.counts,sort_keys=True))
            return int(report.counts["FAIL"]!=0)
        status=c.call("desktop_status")[0]
        assert isinstance(status.get("capabilities"),dict), "capabilities missing"
        report.record("PASS","capability status")
        def inventory(name, field):
            data=c.call(name)[0]
            assert field in data, f"{name}: missing {field}"
            if field=="window":
                assert data[field] is None or isinstance(data[field],dict)
                return
            assert isinstance(data[field],list), f"{name}: malformed collection"
            if name=="list_windows":
                assert all("title" not in w and w.get("window_id") for w in data[field]), "unexpected title disclosure / missing window ID"
            elif name in ("list_apps","list_packages"):
                assert data.get("count")==len(data[field]), "inventory count mismatch"
        for name,field in [("list_monitors","items"),("list_workspaces","items"),("list_windows","windows"),
                           ("active_window","window"),("list_apps","apps"),("list_packages","packages")]:
            report.run(name+" read-only",lambda n=name,f=field:inventory(n,f))
        def package_info():
            d=c.call("package_info",{"name":"hyprland"})[0]
            assert d.get("name")=="hyprland" and isinstance(d.get("installed"),bool)
        report.run("package info read-only",package_info)
        report.run("unknown window ID rejected",lambda:c.call("focus_window",{"window_id":"invalid-probe-id"},negative=True))
        report.run("invalid input target rejected",lambda:c.call("type_text",{"window_id":"invalid-probe-id","text":"probe"},negative=True))
        report.run("invalid capture target rejected",lambda:c.call("capture_window",{"window_id":"invalid-probe-id"},negative=True))
        if a.desktop:
            if status.get("session_unlocked") is False:
                report.record("UNSUPPORTED","desktop suite","session not unlocked")
            else:
                launch_suite(c,report,marker,desktop_id)
                report.run("synthetic desktop fixture lifecycle",lambda:desktop_suite(c,report,a.pointer))
        else:
            report.record("NOT_TESTED","synthetic desktop effects","requires explicit --desktop")
    except Exception as e:
        report.record("FAIL","MCP suite",str(e))
    finally:
        c.close()
        catalog.cleanup()
    print("SUMMARY",json.dumps(report.counts,sort_keys=True))
    return int(report.counts["FAIL"]!=0)

if __name__=="__main__": raise SystemExit(main())
