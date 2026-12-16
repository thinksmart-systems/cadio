"""Operate a private window through its authenticated socket, the installed CLI and live MCP."""
import json
import os
import socket
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path


def run(exe, base):
    agent = base/"channel"
    agent.mkdir(mode=0o700)
    env = {**os.environ, "CADIO_AGENT":"1", "CADIO_AGENT_DIR":str(agent),
           "CADIO_NSH_BACKGROUND":"1","CADIO_DATA_HOME":str(base/"data"),"CADIO_NO_UPDATE_CHECK":"1"}
    proc = sp.Popen([exe,"--nsh"],env=env,stderr=sp.DEVNULL,stdout=sp.DEVNULL)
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
        ok("ui.new_tab")
        ok("doc.create_cylinder")
        refused = rpc("ui.agent_undo",{"sequence":entry["sequence"]})
        assert not refused["ok"] and "different document tab" in json.dumps(refused),refused
        ok("ui.switch_tab",{"index":0})
        assert ok("ui.agent_undo",{"sequence":entry["sequence"]})["undone"]
        denied=mcp("doc.save",{"path":str(base/"unapproved.cadio")})
        assert not denied["ok"] and denied["refusal"]["kind"]=="path_refused",denied
        assert not (base/"unapproved.cadio").exists()
        print("Live window, CLI, MCP, face selection, revision guard, journal ownership and path policy passed.")
    finally:
        proc.terminate()
        try: proc.wait(timeout=5)
        except sp.TimeoutExpired: proc.kill(); proc.wait()


if __name__ == "__main__":
    # macOS Unix sockets have short paths.
    with tempfile.TemporaryDirectory(prefix="cadio-agent-",dir="/tmp") as tmp:
        run(Path(sys.argv[1]).resolve(),Path(tmp))
