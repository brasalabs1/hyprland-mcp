#!/usr/bin/env python3
"""Independent loopback-only HTTP MCP contract; never invokes real desktop actions."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

from e2e_mcp import TOOLS, GUIDES, Report

BODY_LIMIT=256*1024
RESPONSE_LIMIT=10_000_000
ABSENT=object()

def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1",0))
        return s.getsockname()[1]

def rb_file(p,text,mode=0o600):
    fd=os.open(p,os.O_WRONLY|os.O_CREAT|os.O_EXCL,mode)
    with os.fdopen(fd,"w") as f: f.write(text+"\n")
    os.chmod(p,mode)

class HttpClient:
    def __init__(self,port,token):
        self.port=port
        self.token=token
        self.host=f"127.0.0.1:{port}"
        self.session=None
        self.version="2025-03-26"
    def request(self,method="POST",body=None,*,auth=ABSENT,host=ABSENT,origin=ABSENT,
                session=ABSENT,version=ABSENT,content_type="application/json",path="/mcp",
                raw=None,extra_headers=(),chunked=False):
        # Explicit loopback, bypass proxies; no redirect follow.
        h=http.client.HTTPConnection("127.0.0.1",self.port,timeout=8)
        headers=[("Host",self.host if host is ABSENT else host),
                 ("Accept","application/json, text/event-stream")]
        chosen_auth=self.token if auth is ABSENT else auth
        if chosen_auth is not None: headers.append(("Authorization","Bearer "+chosen_auth))
        if origin is not ABSENT and origin is not None: headers.append(("Origin",origin))
        chosen_session=self.session if session is ABSENT else session
        if chosen_session is not None: headers.append(("Mcp-Session-Id",chosen_session))
        chosen_version=self.version if version is ABSENT else version
        if chosen_session is not None and chosen_version is not None:
            headers.append(("MCP-Protocol-Version",chosen_version))
        payload=raw if raw is not None else (json.dumps(body).encode() if body is not None else b"")
        if method=="POST":
            headers.append(("Content-Type",content_type))
            if chunked: headers.append(("Transfer-Encoding","chunked"))
            else: headers.append(("Content-Length",str(len(payload))))
        headers.extend(extra_headers)
        try:
            h.putrequest(method,path,skip_host=True,skip_accept_encoding=True)
            for k,v in headers: h.putheader(k,v)
            if chunked:
                h.endheaders()
                for i in range(0,len(payload),16*1024):
                    chunk=payload[i:i+16*1024]
                    h.send(f"{len(chunk):x}\r\n".encode()+chunk+b"\r\n")
                h.send(b"0\r\n\r\n")
            else:
                h.endheaders(payload if payload else None)
            r=h.getresponse()
            if r.getheader("Content-Length"):
                assert int(r.getheader("Content-Length"))<=RESPONSE_LIMIT,"HTTP Content-Length exceeds response bound"
            data=r.read(RESPONSE_LIMIT+1)
            assert len(data)<=RESPONSE_LIMIT,"HTTP response exceeds 10,000,000-byte envelope"
            return r.status,{k.lower():v for k,v in r.getheaders()},data
        finally: h.close()
    def rpc(self,id,method,params=None,**kwargs):
        body={"jsonrpc":"2.0","id":id,"method":method}
        if params is not None: body["params"]=params
        return self.request(body=body,**kwargs)

def expect_status(result,expected):
    status,headers,data=result
    assert status in ({expected} if isinstance(expected,int) else expected),f"unexpected HTTP status {status}; expected {expected}"
    return headers,data

def rpc_result(result,request_id):
    headers,data=expect_status(result,200)
    mime=headers.get("content-type","")
    if mime.startswith("application/json"):
        messages=[json.loads(data)]
    elif mime.startswith("text/event-stream"):
        messages=[]
        for event in data.decode("utf-8").replace("\r\n","\n").split("\n\n"):
            lines=[line.removeprefix("data:").lstrip() for line in event.splitlines() if line.startswith("data:")]
            if lines and any(line.strip() for line in lines):
                messages.append(json.loads("\n".join(lines)))
    else:
        raise AssertionError("non-JSON/SSE MCP response")
    matched=[m for m in messages if m.get("id")==request_id]
    assert len(matched)==1 and matched[0]["jsonrpc"]=="2.0","incorrect JSON-RPC correlation"
    assert all(m.get("id")==request_id or ("method" in m and "id" not in m) for m in messages),"unexpected response ID"
    return headers,matched[0]

def start(binary,port,token_file,proxy_host=None,tailnet_ip=None):
    # No real credentials read, inherited proxy ignored, server only child-owned.
    argv=[str(binary),"--http","--port",str(port),"--token-file",str(token_file)]
    if proxy_host is not None: argv.extend(["--proxy-host",proxy_host])
    if tailnet_ip is not None: argv.extend(["--tailnet-ip",tailnet_ip])
    return subprocess.Popen(argv,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)

def stop(p):
    if p.poll() is None:
        p.terminate()
        try: p.wait(timeout=3)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait(timeout=3)

def wait_listening(p,client):
    deadline=time.monotonic()+5
    while time.monotonic()<deadline:
        assert p.poll() is None,"HTTP child exited before startup"
        try:
            # No token sent until unauthenticated handshake verifies the server
            # returns expected boundary response. Port chosen locally.
            if client.request("GET",auth=None,session=None)[0]==401:
                return
            raise AssertionError("loopback port did not return expected auth denial")
        except (ConnectionRefusedError,ConnectionResetError): time.sleep(.1)
    raise AssertionError("HTTP startup timeout")

def suite(binary,report,root):
    token_file=root/"token"
    token=secrets.token_urlsafe(48)
    rb_file(token_file,token)
    bad_token_file=root/"bad-mode-token"
    rb_file(bad_token_file,token,0o644)
    def insecure_file():
        p=start(binary,free_port(),bad_token_file)
        try:
            try: code=p.wait(timeout=2)
            except subprocess.TimeoutExpired as e: raise AssertionError("server accepted insecure token file mode") from e
            assert code!=0,"invalid token file startup succeeded"
        finally: stop(p)
    report.run("insecure token file mode rejected at startup",insecure_file)
    port=free_port()
    c=HttpClient(port,token)
    p=start(binary,port,token_file)
    try:
        wait_listening(p,c)
        no_session={"session":None}
        init={"protocolVersion":c.version,"capabilities":{},"clientInfo":{"name":"http-contract","version":"1"}}
        report.run("missing bearer blocked",lambda:expect_status(c.rpc(1,"initialize",init,auth=None,**no_session),401))
        report.run("wrong bearer blocked",lambda:expect_status(c.rpc(1,"initialize",init,auth="not-the-token",**no_session),401))
        report.run("wrong Host blocked",lambda:expect_status(c.rpc(1,"initialize",init,host="unauthorized.invalid",**no_session),403))
        report.run("wrong Origin blocked",lambda:expect_status(c.rpc(1,"initialize",init,origin="https://unauthorized.invalid",**no_session),403))
        report.run("wrong endpoint blocked",lambda:expect_status(c.rpc(1,"initialize",init,path="/not-mcp",**no_session),404))
        report.run("duplicate bearer rejected",lambda:expect_status(c.rpc(1,"initialize",init,extra_headers=(("Authorization","Bearer invalid"),),**no_session),{400,401,403}))
        report.run("pre-init call missing session blocked",lambda:expect_status(c.rpc(2,"tools/list",**no_session),404))
        draft_meta={"io.modelcontextprotocol/protocolVersion":c.version,
                    "io.modelcontextprotocol/clientCapabilities":{}}
        report.run("draft stateless metadata blocked before initialization",lambda:expect_status(c.rpc(20,"initialize",dict(init,_meta=draft_meta),**no_session),400))
        report.run("server/discover legacy bypass blocked before initialization",lambda:expect_status(c.rpc(21,"server/discover",{"_meta":draft_meta},**no_session),400))
        def oversized(chunked=False):
            payload=json.dumps({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
                "name":"recording","arguments":{"action":"status","recording_id":"x"*(BODY_LIMIT+1)}}}).encode()
            assert len(payload)>BODY_LIMIT
            expect_status(c.request(raw=payload,chunked=chunked),413)
        def initialize():
            headers,response=rpc_result(c.rpc(4,"initialize",init,origin=f"http://{c.host}",**no_session),4)
            assert "result" in response and "error" not in response
            result=response["result"]
            assert "tools" in result["capabilities"] and "resources" in result["capabilities"]
            assert result.get("protocolVersion") in ("2025-03-26","2025-11-25")
            c.version=result["protocolVersion"]
            c.session=headers.get("mcp-session-id")
            assert isinstance(c.session,str) and 16<=len(c.session)<=256 and c.session!=token,"invalid session ID"
        report.run("initialize authenticated JSON-RPC and new session",initialize)
        assert c.session,"cannot test further without session"
        report.run("second initialize forbidden",lambda:expect_status(c.rpc(5,"initialize",init,session=None),409))
        report.run("initialized notification accepted",lambda:expect_status(c.request(body={"jsonrpc":"2.0","method":"notifications/initialized"}),{202,204}))
        report.run("oversized request blocked before dispatch",oversized)
        report.run("oversized chunked request blocked",lambda:oversized(True))
        report.run("post-init auth still mandatory",lambda:expect_status(c.rpc(6,"tools/list",auth=None),401))
        report.run("authenticated draft stateless bypass blocked",lambda:expect_status(c.rpc(22,"tools/list",{"_meta":draft_meta}),400))
        report.run("authenticated server/discover blocked",lambda:expect_status(c.rpc(23,"server/discover",{}),400))
        report.run("session omitted blocked",lambda:expect_status(c.rpc(7,"tools/list",session=None),404))
        report.run("protocol version omitted blocked",lambda:expect_status(c.rpc(17,"tools/list",version=None),{400,404}))
        report.run("wrong protocol version blocked",lambda:expect_status(c.rpc(18,"tools/list",version="1900-01-01"),{400,404}))
        report.run("unknown session blocked",lambda:expect_status(c.rpc(8,"tools/list",session="synthetic-nonexistent-session"),404))
        report.run("GET stream intentionally unavailable",lambda:expect_status(c.request("GET"),405))
        def catalog():
            _,v=rpc_result(c.rpc(9,"tools/list"),9)
            names=[x["name"] for x in v["result"]["tools"]]
            assert len(names)==len(TOOLS) and set(names)==TOOLS
            _,v=rpc_result(c.rpc(10,"resources/list"),10)
            listed=[x["uri"] for x in v["result"]["resources"]]
            assert len(listed)==len(GUIDES) and set(listed)==GUIDES
            _,v=rpc_result(c.rpc(11,"resources/read",{"uri":"hyprland://guide/overview"}),11)
            resource=v["result"]["contents"][0]
            assert resource["mimeType"]=="text/markdown" and resource["text"].strip()
        report.run("exact authenticated tool/resource catalog and guide read",catalog)
        def guide_fallbacks():
            for i,uri in enumerate(sorted(GUIDES)):
                name=uri.rsplit("/",1)[-1]
                _,v=rpc_result(c.rpc(300+i,"resources/read",{"uri":uri}),300+i)
                expected=v["result"]["contents"][0]["text"]
                _,v=rpc_result(c.rpc(400+i,"tools/call",{"name":"desktop_status","arguments":{"guide":name}}),400+i)
                result=v["result"]
                assert not result.get("isError",False)
                receipt=result.get("structuredContent")
                if receipt is None:
                    receipt=json.loads(next(x["text"] for x in result["content"] if x["type"]=="text"))
                assert receipt["operation"]=="desktop_status" and receipt["state"]=="NO_EFFECT"
                assert receipt["result"]=={"state":"NO_EFFECT","guide":name,"uri":uri,"mime_type":"text/markdown","text":expected}
            for i,guide in enumerate(("unknown","../overview","hyprland://guide/overview","hyprland://recording/00000000-0000-4000-8000-000000000000",bad_token_file.as_uri())):
                _,v=rpc_result(c.rpc(500+i,"tools/call",{"name":"desktop_status","arguments":{"guide":guide}}),500+i)
                if "error" not in v:
                    result=v["result"]
                    assert result.get("isError") is True
                    receipt=result.get("structuredContent") or json.loads(next(x["text"] for x in result["content"] if x["type"]=="text"))
                    assert receipt["state"]=="NO_EFFECT"
        report.run("all 11 HTTP desktop_status guide fallbacks exact and paths denied",guide_fallbacks)
        def no_file_read():
            _,v=rpc_result(c.rpc(12,"resources/read",{"uri":bad_token_file.as_uri()}),12)
            assert "error" in v and "result" not in v,"non-resource file URI disclosed"
            _,v=rpc_result(c.rpc(13,"resources/read",{"uri":"hyprland://guide/../overview"}),13)
            assert "error" in v and "result" not in v
        report.run("raw file URI and traversal rejected",no_file_read)
        def parallel():
            # Simultaneous independent read-only requests; response correlation
            # and session isolation checked even when server rejects overload.
            def read(i):
                if i%4==0:
                    res=c.rpc(100+i,"tools/list",session=f"nonexistent-{i}")
                    expect_status(res,404)
                    return "denied"
                res=c.rpc(100+i,"resources/read",{"uri":"hyprland://guide/overview"})
                if res[0] in (429,503): return "bounded"
                _,v=rpc_result(res,100+i)
                assert v["result"]["contents"][0]["uri"]=="hyprland://guide/overview"
                return "valid"
            with ThreadPoolExecutor(max_workers=8) as pool: verdicts=list(pool.map(read,range(12)))
            assert verdicts.count("denied")==3 and verdicts.count("valid")>=1
        report.run("concurrent reads correlated, invalid sessions denied, bounded envelope",parallel)
        report.run("DELETE invalid session denied",lambda:expect_status(c.request("DELETE",session="synthetic-nonexistent-session"),404))
        report.run("DELETE without bearer denied",lambda:expect_status(c.request("DELETE",auth=None),401))
        def delete():
            expect_status(c.request("DELETE"),{200,202,204})
            assert p.wait(timeout=5)==0,"exclusive HTTP server did not exit cleanly after DELETE"
            try:
                connection=socket.create_connection(("127.0.0.1",port),timeout=.5)
            except (ConnectionRefusedError,OSError): return
            connection.close()
            raise AssertionError("deleted session left loopback listener reachable")
        report.run("DELETE destroys exclusive session/listener",delete)
    finally: stop(p)

def proxy_suite(binary,report,root):
    token_file=root/"proxy-test-token"
    token=secrets.token_urlsafe(48)
    rb_file(token_file,token)
    proxy="synthetic.example.ts.net"
    port=free_port()
    c=HttpClient(port,token)
    p=start(binary,port,token_file,proxy_host=proxy)
    try:
        wait_listening(p,c)
        init={"protocolVersion":c.version,"capabilities":{},"clientInfo":{"name":"synthetic-proxy-contract","version":"1"}}
        origin=f"https://{proxy}"
        report.run("approved proxy authority still requires bearer",lambda:expect_status(c.rpc(1,"initialize",init,host=proxy,origin=origin,auth=None),401))
        report.run("proxy Host suffix spoof blocked",lambda:expect_status(c.rpc(2,"initialize",init,host=proxy+".evil.invalid",origin=origin),403))
        report.run("proxy Host subdomain spoof blocked",lambda:expect_status(c.rpc(3,"initialize",init,host="other."+proxy,origin=origin),403))
        report.run("proxy Origin suffix spoof blocked",lambda:expect_status(c.rpc(4,"initialize",init,host=proxy,origin=origin+".evil.invalid"),403))
        report.run("proxy Origin wrong scheme blocked",lambda:expect_status(c.rpc(5,"initialize",init,host=proxy,origin=f"http://{proxy}"),403))
        def allowed():
            headers,v=rpc_result(c.rpc(6,"initialize",init,host=proxy,origin=origin),6)
            assert "result" in v
            c.session=headers.get("mcp-session-id")
            assert c.session and c.session!=token
            c.version=v["result"]["protocolVersion"]
            expect_status(c.request(body={"jsonrpc":"2.0","method":"notifications/initialized"},host=proxy,origin=origin),{202,204})
            _,v=rpc_result(c.rpc(7,"tools/list",host=proxy,origin=origin),7)
            assert {x["name"] for x in v["result"]["tools"]}==TOOLS
            expect_status(c.request("DELETE",host=proxy,origin=origin),{200,202,204})
            assert p.wait(timeout=5)==0
        report.run("exact configured proxy Host and HTTPS Origin authenticated, then closed",allowed)
    finally: stop(p)

def tailnet_cli_negatives(binary,report,root):
    # No successful listener is requested. Throwaway credentials, ephemeral
    # port, negative-only addresses, and immediate child cleanup on failure.
    token_file=root/"tailnet-negative-token"
    rb_file(token_file,secrets.token_urlsafe(48))
    def denied(ip,proxy=None,port=None):
        p=start(binary,port or free_port(),token_file,proxy_host=proxy,tailnet_ip=ip)
        try:
            try:
                rc=p.wait(timeout=2)
            except subprocess.TimeoutExpired as e:
                raise AssertionError("invalid direct bind was not refused before serving") from e
            assert rc!=0,"invalid direct bind startup reported success"
        finally: stop(p)
    for ip in ("0.0.0.0","127.0.0.1","192.0.2.10","100.63.255.255","100.128.0.0","not-an-ip","::1"):
        report.run("direct tailnet CLI rejects "+ip,lambda ip=ip:denied(ip))
    # Pick a synthetic CGNAT address not assigned on any local IPv4 device;
    # no address scanning, network request, credential or actual tailnet IP
    # is retained. If local inventory is unavailable, report unsupported.
    def unassigned():
        try:
            q=subprocess.run(["ip","-j","-4","addr","show"],capture_output=True,check=True,text=True,timeout=2)
            local={a["local"] for interface in json.loads(q.stdout) for a in interface.get("addr_info",[])}
        except (OSError,ValueError,subprocess.SubprocessError) as e:
            from e2e_mcp import Unsupported
            raise Unsupported("cannot prove synthetic CGNAT address unassigned") from e
        ip=next((i for i in ("100.64.0.0","100.64.0.1","100.127.255.254") if i not in local),None)
        if ip is None:
            from e2e_mcp import Unsupported
            raise Unsupported("all test candidates unexpectedly assigned")
        denied(ip)
        port=free_port()
        different=port-1 if port>1 else port+1
        denied(ip,proxy=f"synthetic.example.ts.net:{different}",port=port)
    report.run("direct tailnet rejects unassigned CGNAT and mismatched authority",unassigned)

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",required=True,type=Path)
    a=p.parse_args()
    report=Report()
    try:
        with tempfile.TemporaryDirectory(prefix="hyprmcp-http-contract-") as td:
            suite(a.binary.resolve(),report,Path(td))
            proxy_suite(a.binary.resolve(),report,Path(td))
            tailnet_cli_negatives(a.binary.resolve(),report,Path(td))
    except Exception as e:
        report.record("FAIL","HTTP contract",str(e))
    print("SUMMARY",json.dumps(report.counts,sort_keys=True))
    return int(report.counts["FAIL"]!=0)
if __name__=="__main__": raise SystemExit(main())
