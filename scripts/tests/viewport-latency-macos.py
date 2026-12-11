#!/usr/bin/env python3
"""Time a window command to changed model pixels delivered by ScreenCaptureKit, including capture delay."""
import argparse, collections, json, math, os, platform, queue, socket, subprocess, tempfile, threading, time
from pathlib import Path

def distribution(ms):
    values=sorted(ms)
    return {"n":len(ms),"p50_ms":round(values[math.ceil(.50*len(ms))-1],2),"p95_ms":round(values[math.ceil(.95*len(ms))-1],2)}

def run(args,tmp):
    agent=tmp/"agent"
    agent.mkdir(mode=0o700)
    fixture=Path(args.document).resolve()
    binary=Path(args.binary).resolve()
    env={**os.environ,"CADIO_DATA_HOME":str(tmp/"data"),"CADIO_AGENT_DIR":str(agent),"CADIO_AGENT":"1",
         "CADIO_NO_UPDATE_CHECK":"1","CADIO_NSH_BACKGROUND":"1","CADIO_TRACE_FRAMES":"1","CADIO_TRACE_BATCH":"1"}
    log=open(tmp/"app.log","w")
    argv=[binary] if args.legacy else [binary,"--nsh",fixture]
    proc=subprocess.Popen(argv,env=env,stdout=log,stderr=log)
    stream=None
    try:
        def call(id,params=None):
            with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as conn:
                conn.settimeout(15)
                conn.connect(str(agent/"agent.sock"))
                conn.sendall((json.dumps({"id":id,"params":params or {},"token":(agent/"agent.token").read_text(),"allow_paths":[str(fixture.parent)]})+"\n").encode())
                reply=json.loads(conn.makefile("rb").readline())
                if not reply["ok"]: raise RuntimeError((id,reply))
                return reply["result"]
        for _ in range(180):
            if proc.poll() is not None: raise RuntimeError(f"app exited {proc.returncode}: {(tmp/'app.log').read_text()[-1000:]}")
            if (agent/"agent.sock").exists() and (agent/"agent.token").exists():
                try:
                    call("observe.ui"); break
                except (ConnectionRefusedError, FileNotFoundError):pass
            time.sleep(.15)
        if args.legacy: call("doc.open",{"path":str(fixture),"discard":True})
        call("view.fit")
        ui=call("observe.ui")
        handles=call("observe.handles")["handles"]
        viewport=next(h for h in handles if h["name"] in ["viewport","canvas"])
        time.sleep(.5)
        stream=subprocess.Popen([args.frames,str(proc.pid)],stdout=subprocess.PIPE,text=True,bufsize=1)
        changes=queue.Queue()
        def feed():
            for line in stream.stdout:
                ns,digest=map(int,line.split()); changes.put((ns,digest))
        threading.Thread(target=feed,daemon=True).start()
        for _ in range(10):
            try: changes.get(timeout=1.5);break
            except queue.Empty:
                if stream.poll() is not None:raise RuntimeError(f"capture process exit {stream.returncode}")
                call("view.orbit",{"yaw":.011,"pitch":0.0})
        else:raise RuntimeError("capture stream did not deliver a model sample")
        def clear():
            while True:
                try:changes.get_nowait()
                except queue.Empty:return
        # No timer, synthetic hover, or agent reads during the idle window.
        def traces(): return (tmp/"app.log").read_text(errors="replace").count("TRACE "+("render mean" if args.legacy else "native viewport encode mean"))
        time.sleep(.5);clear(); paid=traces(); time.sleep(1.0)
        idle={"model_pixel_changes":changes.qsize(),"render_calls":traces()-paid,"seconds":1}
        clear()
        delays=[]
        for i in range(args.samples+5):
            # DispatchTime.uptimeNanoseconds and CLOCK_UPTIME_RAW share the host boot epoch.
            # Python 3.9 monotonic_ns() measures from this Python process on macOS.
            start=time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)
            call("view.orbit",{"yaw":.055,"pitch":.013 if i%8<4 else -.013})
            while True:
                at,_=changes.get(timeout=4)
                if at > time.clock_gettime_ns(time.CLOCK_UPTIME_RAW) + 1_000_000:
                    raise RuntimeError("capture clock is outside the command clock epoch")
                if at>=start:break
            if i>=5:delays.append((at-start)/1e6)
            time.sleep(.06)
            clear()
        report={"profile":args.profile,"host":platform.platform(),"renderer":"legacy" if args.legacy else "nsh",
                "fixture":fixture.name,"viewport":viewport["bounds"] if "bounds" in viewport else {k:viewport.get(k) for k in ["x","y","width","height"]},
                "idle":idle,"orbit_to_captured_pixel_change":distribution(delays),"method":"Serial agent commands; central model pixels; includes ScreenCaptureKit callback latency."}
        print(json.dumps(report,indent=2))
    finally:
        if stream: stream.terminate(); stream.wait(timeout=4)
        proc.terminate()
        try: proc.wait(timeout=5)
        except subprocess.TimeoutExpired:proc.kill();proc.wait()
        log.close()

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary");parser.add_argument("frames");parser.add_argument("document")
    parser.add_argument("--samples",type=int,default=60);parser.add_argument("--legacy",action="store_true");parser.add_argument("--profile",default="release")
    a=parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="cadio-perf-",dir="/tmp") as temp:run(a,Path(temp))
