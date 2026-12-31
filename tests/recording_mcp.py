#!/usr/bin/env python3
"""Opt-in synthetic-window recording E2E; media stays in process memory."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import uuid

from e2e_mcp import Client, Report, Unsupported, require_active, until, jpeg_dimensions
from supplemental_mcp import start

PREFIX="hyprland://recording/"

def read_blob(c,uri):
    response=c.rpc("resources/read",{"uri":uri})
    assert "result" in response,"completed recording resource rejected"
    contents=response["result"]["contents"]
    assert len(contents)==1 and contents[0]["uri"]==uri
    assert contents[0].get("mimeType")=="video/mp4" and "text" not in contents[0]
    data=base64.b64decode(contents[0]["blob"],validate=True)
    assert 0<len(data)<=8*1024*1024
    assert len(data)>=16 and data[4:8]==b"ftyp","missing actual MP4 ftyp header"
    return data

def probe_video(data):
    # Parse headers and packet metadata with ffprobe via stdin, never create
    # a local media file or play the clip. The backend has a bounded MP4.
    result=subprocess.run(["ffprobe","-v","error","-count_packets","-show_entries",
                           "stream=codec_type,width,height,nb_frames,nb_read_packets,duration:format=duration",
                           "-of","json","-i","pipe:0"],input=data,capture_output=True,timeout=8,check=True)
    p=json.loads(result.stdout)
    streams=p["streams"]
    assert len(streams)==1 and streams[0]["codec_type"]=="video","unexpected audio/non-video stream"
    v=streams[0]
    assert 0<v["width"]<=4096 and 0<v["height"]<=2160
    frames=int(v.get("nb_read_packets",v.get("nb_frames",0)))
    duration=float(p.get("format",{}).get("duration",v.get("duration",0)))
    assert 3<=frames<=6 and 1.25<=duration<=3.5,"unexpected clip duration/frame count"
    return frames,duration,int(v["width"]),int(v["height"])

def frame_digest(c,rid,t):
    data,result=c.call("recording",{"action":"frame","recording_id":rid,"timestamp_seconds":t})
    imgs=[e for e in result["content"] if e["type"]=="image"]
    assert len(imgs)==1
    image=imgs[0]
    raw=base64.b64decode(image["data"],validate=True)
    assert 0<len(raw)<=2*1024*1024
    if image["mimeType"]=="image/jpeg":
        width,height=jpeg_dimensions(raw)
    else:
        assert image["mimeType"]=="image/png" and raw[:8]==b"\x89PNG\r\n\x1a\n"
        width,height=struct.unpack(">II",raw[16:24])
    assert width>0 and height>0
    if "width" in data and "height" in data: assert (width,height)==(data["width"],data["height"])
    return hashlib.sha256(raw).digest()

def resources(c):
    response=c.rpc("resources/list")
    assert "result" in response
    return {r["uri"]:r for r in response["result"]["resources"]}

def suite(c,root):
    f=start(root,c,"record_probe.py")
    rid=None
    try:
        f.wait(lambda r:r["event"]=="tick")
        require_active(c,f)
        before=f.count("tick")
        started=c.call("recording",{"action":"start","window_id":f.id,"duration_seconds":3,"fps":2,"confirm":True})[0]
        rid=started["recording_id"]
        assert str(uuid.UUID(rid))==rid
        assert started["recording_status"]=="recording"
        uri=PREFIX+rid
        # A pending recording is not a completed media resource.
        initial=c.call("recording",{"action":"status","recording_id":rid})[0]
        assert initial["recording_id"]==rid and initial["recording_status"] in ("recording","stopping")
        assert uri not in resources(c),"unfinished media advertised as complete"
        c.call("recording",{"action":"start","window_id":f.id,"duration_seconds":2,"fps":2,"confirm":True},negative=True)
        until(lambda:f.count("tick")>=before+4)
        require_active(c,f)
        time.sleep(.4)
        stopped=c.call("recording",{"action":"stop","recording_id":rid})[0]
        assert stopped["recording_id"]==rid
        def completed():
            status=c.call("recording",{"action":"status","recording_id":rid})[0]
            assert status["recording_id"]==rid
            assert status["recording_status"]!="failed","backend reported recording failure"
            if status["recording_status"]=="completed":
                assert uri in resources(c),"completed recording missing from resources"
                return status
            assert uri not in resources(c),"unfinished media advertised"
            return None
        status=until(completed,timeout=12)
        assert resources(c)[uri]["mimeType"]=="video/mp4"
        blob=read_blob(c,uri)
        count,duration,width,height=probe_video(blob)
        byte_count=len(blob)
        assert status["resource_uri"]==uri and status["mime_type"]=="video/mp4" and status["audio"] is False
        assert status["bytes"]==byte_count and status["frames"]==count and abs(status["duration_seconds"]-duration)<=.05
        del blob
        first=frame_digest(c,rid,0)
        late=frame_digest(c,rid,min(1.5,duration-.5))
        assert first!=late,"separated frame timestamps produced identical content on changing fixture"
        c.call("recording",{"action":"frame","recording_id":rid,"timestamp_seconds":99},negative=True)
        c.call("recording",{"action":"delete","recording_id":rid})
        assert uri not in resources(c),"deleted recording is still advertised"
        denied=c.rpc("resources/read",{"uri":uri})
        assert "error" in denied and "result" not in denied,"deleted video still readable"
        c.call("recording",{"action":"status","recording_id":rid},negative=True)
        rid=None
        require_active(c,f)
        print(f"Recording proof: MP4 {byte_count} bytes, {count} video packets, {duration:.3f}s, {width}x{height}, no audio; timestamp frames differ, resource revoked after deletion.")
    finally:
        if rid is not None:
            # Explicit stop/deletion of only our own clip; if encoding is pending,
            # disconnect still clears session-local recording storage.
            try: c.call("recording",{"action":"stop","recording_id":rid})
            except Exception: pass
            try: c.call("recording",{"action":"delete","recording_id":rid})
            except Exception: pass
        f.close()

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--desktop",action="store_true",help="allow synthetic GTK fixture")
    p.add_argument("--record-synthetic",action="store_true",help="explicitly allow <=3s silent recording of synthetic GTK fixture only")
    a=p.parse_args()
    if not (a.desktop and a.record_synthetic): p.error("--desktop --record-synthetic required")
    c=Client(a.binary.resolve())
    report=Report()
    try:
        c.initialize()
        with tempfile.TemporaryDirectory(prefix="hyprmcp-recording-e2e-") as td:
            report.run("synthetic 3s recording lifecycle + MP4/blob/timestamp/delete proof",
                       lambda:suite(c,Path(td)))
    except Exception as e: report.record("FAIL","recording suite",str(e))
    finally: c.close()
    print("SUMMARY",json.dumps(report.counts,sort_keys=True))
    return int(report.counts["FAIL"]!=0)
if __name__=="__main__": raise SystemExit(main())
