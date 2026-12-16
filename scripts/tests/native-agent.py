"""Operate a private window through its authenticated socket, the installed CLI and live MCP."""
import json
import os
import socket
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path


def run(exe, base, alan):
    agent = base/"channel"
    agent.mkdir(mode=0o700)
    env = {**os.environ, "CADIO_AGENT":"1", "CADIO_AGENT_DIR":str(agent),
           "CADIO_NSH_BACKGROUND":"1","CADIO_DATA_HOME":str(base/"data"),"CADIO_NO_UPDATE_CHECK":"1"}
    runtime = base/"rt"
    env.update(HOME=str(base), XDG_DATA_HOME=str(base/"xdg"), TMPDIR=str(base),
               ALAN_INSTANCE_RUNTIME_DIR=str(runtime), ALAN_NO_UPDATE_CHECK="1")
    env.pop("ALAN_CONFIG_PATH", None)
    env.pop("CADIO_ALAN", None)
    if alan:
        env["CADIO_ALAN"] = "1"
    def ns(op, path, body=None):
        return sp.run(["alan","ns","--runtime-dir",runtime,op,"/mnt/cadio/"+path],
                      env=env, input=body, text=True, capture_output=True, timeout=10)
    def control(id, revision):
        ns("write","ctl",json.dumps({"id":id,"params":{},"if_revision":revision})).check_returncode()
        reply = ns("cat","ctl")
        reply.check_returncode()
        return json.loads(reply.stdout)
    proc = sp.Popen([exe,"--nsh"],env=env,start_new_session=True,stderr=sp.DEVNULL,stdout=sp.DEVNULL)
    try:
        deadline = time.monotonic()+25
        while not ((agent/"agent.sock").is_socket() and (agent/"agent.token").is_file()):
            if proc.poll() is not None or time.monotonic()>deadline: raise RuntimeError("No listening window")
            time.sleep(.1)
        def rpc(id, params=None, **fields):
            body={"token":(agent/"agent.token").read_text(),"id":id,"params":params or {},**fields}
            with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as sock:
                sock.settimeout(10)
                sock.connect(str(agent/"agent.sock"))
                sock.sendall((json.dumps(body)+"\n").encode())
                return json.loads(sock.makefile("rb").readline())
        def ok(id, params=None):
            resp=rpc(id,params)
            assert resp["ok"],resp
            return resp["result"]
        def cli(id):
            return json.loads(sp.check_output([exe,"agent","call",id,"{}"],env=env,timeout=15))["result"]
        def mcp(id, args=None):
            req={"jsonrpc":"2.0","id":1,"method":"tools/call",
                 "params":{"name":"cmd_exec","arguments":{"id":id,"params":args or {}}}}
            result=sp.run([exe,"mcp"],input=json.dumps(req)+"\n",capture_output=True,text=True,env=env,timeout=15,check=True)
            response=json.loads(result.stdout)
            assert "error" not in response,response
            return json.loads(response["result"]["content"][0]["text"])
        def observed(id):
            response=mcp(id)
            assert response["ok"],response
            return response["results"][0]["result"]
        base_revision = ok("observe.document")["revision"]
        out = rpc("doc.create_body",if_revision=base_revision)
        assert out["ok"],out
        entry = next(x for x in ok("agent.status")["journal"] if x["command"]=="doc.create_body")
        stale = rpc("doc.create_body", if_revision=base_revision)
        assert not stale["ok"] and "revision" in json.dumps(stale["error"]),stale
        assert cli("observe.document")["revision"] == entry["revision_after"]
        assert observed("observe.document")["revision"] == entry["revision_after"]
        picked=ok("select.face",{"entity":"f1","index":0})["picks"]
        assert picked and picked[0]["kind"]=="face" and picked[0]["entity"]=="f1"
        assert cli("observe.ui")["selection"] == observed("observe.ui")["selection"] == picked
        if alan:
            deadline = time.monotonic()+20
            while (revision:=ns("cat","doc/revision")).returncode:
                if time.monotonic()>deadline: raise RuntimeError(revision.stderr)
                time.sleep(.2)
            current = int(revision.stdout)
            assert current == entry["revision_after"]
            assert control("observe.ui",current)["result"]["selection"] == picked
            assert control("doc.create_body",base_revision)["error"]["kind"] == "stale_revision"
            assert int(ns("cat","doc/revision").stdout) == current
        else:
            assert not runtime.exists()
        ok("ui.new_tab")
        ok("doc.create_cylinder")
        if alan:
            blocked = ns("cat","doc/revision")
            assert blocked.returncode and "NoAccess" in blocked.stderr,blocked
        refused = rpc("ui.agent_undo",{"sequence":entry["sequence"]})
        assert not refused["ok"] and "different document tab" in json.dumps(refused),refused
        ok("ui.switch_tab",{"index":0})
        if alan:
            assert int(ns("cat","doc/revision").stdout) == current
        assert ok("ui.agent_undo",{"sequence":entry["sequence"]})["undone"]
        denied=mcp("doc.save",{"path":str(base/"unapproved.cadio")})
        assert not denied["ok"] and denied["refusal"]["kind"]=="path_refused",denied
        assert not (base/"unapproved.cadio").exists()
        if alan:
            ok("doc.new",{"discard":True})
            blocked = ns("cat","doc/revision")
            assert blocked.returncode and "NoAccess" in blocked.stderr,blocked
            print("Alan namespace, revision, selection and tab ownership passed.")
        print("Live window, CLI, MCP, face selection, revision guard, journal ownership and path policy passed.")
    finally:
        proc.terminate()
        try: proc.wait(timeout=5)
        except sp.TimeoutExpired: proc.kill(); proc.wait()
        # The attached host closes its namespace after the window closes stdin.
        deadline = time.monotonic()+10
        while True:
            try: os.killpg(proc.pid, 0)
            except ProcessLookupError: break
            if time.monotonic()>deadline: raise RuntimeError("Window child still running")
            time.sleep(.1)


if __name__ == "__main__":
    # macOS Unix sockets have short paths.
    with tempfile.TemporaryDirectory(prefix="cadio-agent-",dir="/tmp") as tmp:
        run(Path(sys.argv[1]).resolve(),Path(tmp), "--alan" in sys.argv[2:])
