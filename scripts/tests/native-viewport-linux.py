"""Operate a GTK Cadio window on a private Xvfb or Wayland/Sway display. Pass the built native executable."""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from PIL import ImageChops, ImageStat
from native_linux_display import LinuxDisplay
from native_linux_perf import plate_pixels, timings


def wait(check, timeout=30):
    finish = time.monotonic() + timeout
    while time.monotonic() < finish:
        value = check()
        if value:
            return value
        time.sleep(0.1)
    raise RuntimeError(f"timed out waiting for {check.__name__}")


def interference_gate(call, display, wid):
    """Both independently picked B-Rep faces must change in the compositor image."""
    original_tabs = call("observe.tabs")
    call("ui.new_tab")
    ids = [call("doc.create_body", {"width":20,"height":18,"above":2,"below":2,"name":name})["id"]
           for name in ("Left box", "Right box")]
    # The exposed halves are independently visible from the front. The 1 mm
    # height offset avoids coincident faces; the exact shared volume is 8*18*3.
    call("doc.place", {"id":ids[1],"x":12,"y":0,"z":1})
    call("select.clear")
    call("view.named", {"name":"front"})
    if call("observe.ui")["grid"]: call("view.toggle_grid")
    call("view.fit")
    ui = call("observe.ui")
    frame = display.dims(wid)
    x,y,w,h = ui["viewport"]
    x += float(frame["X"]); y += float(frame["Y"])
    scale = h/(2*math.tan(math.radians(35)/2)*ui["camera"]["distance"])
    points = [(round(x+w/2+d*scale),round(y+h/2)) for d in (-11,11)]
    bg = (round(x+w*.04),round(y+h*.1))
    # Identify both sample patches using true viewport clicks before tinting.
    for entity,point in zip(ids,points):
        display.click(*point)
        def picked():
            return any(p.get("entity")==entity and p.get("kind")=="face"
                       for p in call("observe.ui")["selection"])
        wait(picked, timeout=6)
    display.move(*bg)
    call("select.clear")
    wait(lambda:not call("observe.ui")["selection"])

    # Median of the 7x7 interior patch excludes an edge, isolated antialias
    # pixels or a cursor. All samples always use these same screen positions.
    def samples():
        image = display.image()
        return [ImageStat.Stat(image.crop((u-3,v-3,u+4,v+4))).median for u,v in points+[bg]]
    def delta(a,b):
        return max(abs(i-j) for i,j in zip(a,b))
    def neutral():
        left,right,background = samples()
        return [left,right,background] if all(delta(c,background)>24 for c in (left,right)) and delta(left,right)<8 else None
    before = wait(neutral)
    original_doc = call("observe.document")
    original_program = call("observe.program")["digest"]
    clash = call("observe.clash")
    assert set(clash["entities"])==set(ids) and clash["highlighted"],clash
    assert len(clash["clashes"])==1,clash
    pair = clash["clashes"][0]
    assert not pair["fallback_used"] and abs(pair["overlap_volume"]-432)<1e-5,pair
    def redness(c):
        return c[0]-(c[1]+c[2])/2
    latest = None
    def both_visible():
        nonlocal latest
        latest = samples()
        return latest if (all(redness(c)>20 and redness(c)-redness(n)>20
                              for c,n in zip(latest[:2],before[:2])) and
                          delta(latest[2],before[2])<=4) else None
    try:
        active = wait(both_visible, timeout=8)
    except RuntimeError as err:
        raise AssertionError({"clash":clash,"points":points,"neutral":before,"observed":latest}) from err
    call("ui.escape")
    def cleared():
        now = samples()
        return now if all(delta(a,b)<=4 for a,b in zip(now,before)) else None
    restored = wait(cleared, timeout=8)
    assert call("observe.document")==original_doc
    assert call("observe.program")["digest"]==original_program
    call("ui.close_tab", {"discard":True})
    assert call("observe.tabs")==original_tabs
    return {"entities":ids,"overlap_mm3":pair["overlap_volume"],"picked_points":points,
            "neutral":before,"highlighted":active,"after_escape":restored,
            "program_digest":original_program,"document_unchanged":True}


def restore_gate(call, scratch):
    """Drive the same visible task through the authenticated agent socket."""
    example = scratch / "motor.cadio"
    example.write_bytes((Path(__file__).resolve().parents[2] / "examples/gallery/motor_plate.cadio").read_bytes())
    original = call("observe.tabs")
    call("ui.open_tab", {"path":str(example)})
    def bore():
        return next(v["value"] for v in call("observe.parameters")["parameters"] if v["name"]=="bore")
    def press(prefix):
        def available():
            return next((h["name"] for h in call("observe.handles")["handles"]
                         if h["enabled"] and (h["name"]==prefix or (prefix.endswith(":") and h["name"].startswith(prefix)))), None)
        name = wait(available)
        call("system.press", {"name":name})
        return name
    assert bore() == 21
    task = call("plan.run", {"steps":[
        {"id":"doc.set_parameter", "params":{"name":"bore","expr":expr}} for expr in ("22", "22.4")
    ]})
    assert task["ok"] and bore() == 22.4, task
    press("workspace:review")
    sequence = press("agent:before:").split(":")[-1]
    assert bore() == 22.4
    press("agent:current:"+sequence)
    press("agent:restore:"+sequence)
    assert bore() == 21
    call("doc.undo")
    assert bore() == 22.4
    press("workspace:model")
    call("ui.close_tab", {"discard":True})
    assert call("observe.tabs") == original


def run(binary, scratch, software, wayland, benchmark=False, legacy=False, period_ms=1500, editor=False, clash_only=False):
    display = LinuxDisplay(wayland, legacy)
    env = {**os.environ, "GDK_BACKEND":"wayland" if wayland else "x11", "GSK_RENDERER":"cairo", "CADIO_AGENT":"1",
           "CADIO_TRACE_VIEW":"1","CADIO_DATA_HOME":str(scratch/"data"),
           "CADIO_AGENT_DIR":str(scratch/"agent"),"XDG_RUNTIME_DIR":str(scratch/"run")}
    if wayland: env["XDG_RUNTIME_DIR"] = os.environ["XDG_RUNTIME_DIR"]
    if benchmark: env.update(CADIO_TRACE_FRAMES="1", CADIO_TRACE_BATCH="1")
    env["CADIO_SOFTWARE_RENDERING"] = "1" if software else "0"
    env["CADIO_NO_UPDATE_CHECK"] = "1"
    (scratch/"run").mkdir(mode=0o700)
    doc = scratch/"plate.cadio"
    doc.write_text('# cadio-document 2\n! id document\n! name Annulus\n! units mm\n'
        '+ h1 doc.create_body {"above":3.0,"below":3.0,"height":24.0,"name":"Plate","width":24.0} -> {"created":["f1"],"target":["f1"]}\n'
        '+ h2 doc.cut_hole {"id":"f1","radius":5.0} -> {"target":["f1"]}\n')
    log = scratch/"gtk.log"
    with log.open("w") as stream:
        win = sp.Popen([binary] if legacy else [binary,"--nsh",doc], env=env, stdout=stream, stderr=stream)
    def call(command, params=None):
        response = sp.run([binary, "agent", "call", command,json.dumps(params or {})],
                          env=env, cwd=scratch, capture_output=True, text=True, timeout=15)
        if response.returncode: raise RuntimeError(f"{command}: {response.stderr} {response.stdout}")
        out = json.loads(response.stdout)
        if not out["ok"]:
            raise AssertionError(out)
        return out["result"]
    def window():
        if win.poll() is not None: raise RuntimeError(log.read_text())
        return display.window(win.pid)
    try:
        wid = wait(window)
        wait(lambda: (scratch/"agent/agent.token").exists() and (scratch/"agent/agent.sock").exists())
        ui = wait(lambda: (r if (r:=call("observe.ui")).get("viewport") else None))
        if legacy: call("doc.open", {"path":str(doc)})
        assert call("observe.document")["path"] == str(doc)
        # A file opens in the Z-up orthographic studio. Look down the bore axis.
        call("view.named", {"name":"front" if legacy else "top"})
        if ui["grid"]: call("view.toggle_grid")
        call("view.fit")
        ui = call("observe.ui")
        marker = "software" if software else "native-gpu"
        if not legacy: wait(lambda: f"CADIO_VIEWPORT {marker}" in log.read_text())
        if clash_only:
            print(json.dumps({"host":"GTK/Wayland" if wayland else "GTK/X11","renderer":marker,
                              "interference":interference_gate(call,display,wid)}))
            return
        if editor:
            # Exercise the native editor's real keyboard and selection. Its UTF-8
            # text, clipboard operations and shortcut must affect the live model.
            call("system.press", {"name":"workspace:pro"})
            source = 'use cadio_design::Part;\n// 尺寸 abc\npub fn plate() -> Part {\n    Part::new("plate").box_("base", 10.0, 8.0, 2.0, 3.0)\n}'
            call("ui.rust_edit", {"active":True,"text":source})
            wait(lambda:any(h["name"]=="source:rust:edit" for h in call("observe.handles")["handles"]))
            time.sleep(.4)
            for key in ["ctrl+Home", "Down", "End", "shift+Left", "shift+Left", "ctrl+c", "End", "ctrl+v", "ctrl+Return"]:
                display.key(wid,key)
                time.sleep(.12)
            expected=source.replace("尺寸 abc", "尺寸 abcbc")
            try:
                wait(lambda:call("observe.rust_dsl").get("source","").rstrip()==expected, timeout=4)
            except RuntimeError as err:
                before = call("observe.rust_dsl")
                handles=call("observe.handles")["handles"]
                apply=next(h for h in handles if h["name"]=="source:rust:apply")
                display.click(round(apply["x"]+apply["width"]/2),round(apply["y"]+apply["height"]/2))
                time.sleep(.2)
                details={"expected":expected,"at_key":before.get("source"),"after_click":call("observe.rust_dsl").get("source"),"apply_box":apply}
                try: details["apply_control"]=call("system.press",{"name":"source:rust:apply"})
                except Exception as e: details["refusal"]=str(e)
                if os.environ.get("CADIO_EDITOR_EVIDENCE"): display.image().save(os.environ["CADIO_EDITOR_EVIDENCE"])
                raise AssertionError(details) from err
            volume=call("observe.report")["volume"]
            assert abs(volume-400)<.01,volume
            print(json.dumps({"host":"GTK/Wayland" if wayland else "GTK/X11","utf8":True,
                              "physical_selection_copy_paste":True,"ctrl_return":True,"volume":volume}))
            return
        if benchmark:
            report = timings(display,wid,win.pid,call,log,legacy,period_ms,software)
            report["host"]="Wayland" if wayland else "X11"
            print(json.dumps(report))
            return

        if not legacy:
            # Use reported logical coordinates for real pointer input. The
            # released ids also serve the existing system.press protocol.
            def handle(name):
                return next((h for h in call("observe.handles")["handles"] if h["name"]==name),None)
            def check_popup_anchor(name,button):
                menu=wait(lambda:handle(name))
                assert (abs(menu["x"]-button["x"])<2 and
                        abs(menu["y"]-(button["y"]+button["height"]+2))<2),(menu,button)
            def click_handle(name):
                h = wait(lambda: (
                    c if (c := handle(name)) and c["width"] > 0 and c["height"] > 0 else None
                ))
                frame = display.dims(wid)
                display.click(float(frame["X"])+h["x"]+h["width"]/2,
                              float(frame["Y"])+h["y"]+h["height"]/2)
                return h, frame
            assert ui["viewport"][1] == 37, ui["viewport"]
            pro_h, pro_frame = click_handle("workspace:pro")
            try:
                wait(lambda: call("observe.ui")["viewport"][1] == 72, timeout=10)
            except RuntimeError as err:
                # Diagnostic probe on timeout: check whether a retry or another top-bar click lands.
                pro_h2, _ = click_handle("workspace:pro")
                time.sleep(0.5)
                ui_after_retry = call("observe.ui")
                sw_h, _ = click_handle("appbar:switcher")
                time.sleep(0.5)
                has_switcher = handle("switcher:new_tab") is not None
                raise AssertionError({
                    "pro_before": pro_h,
                    "pro_after": pro_h2,
                    "frame": pro_frame,
                    "ui_after_retry": ui_after_retry["viewport"],
                    "switcher_handle": sw_h,
                    "switcher_opened_by_click": has_switcher,
                }) from err
            ui = call("observe.ui")
            assert ui["viewport"][1] == 72, ui["viewport"]
            assert abs(float(display.dims(wid)["HEIGHT"])-sum(ui["viewport"][1::2])-59)<1, ui["viewport"]
            full=display.dims(wid)
            display.resize(wid,930,700)
            wait(lambda:int(display.dims(wid)["WIDTH"])==930)
            # GTK can resize the surface before the app publishes new hit
            # targets, especially on the software renderer. Wait for both.
            def compact_ready():
                vx,vy,vw,vh=call("observe.ui")["viewport"]
                trigger=handle("workspace:ribbon")
                return (vx==0 and vy==72 and vw<=930 and vh<700 and trigger
                        and trigger["x"]+trigger["width"]<=930 and handle("toolbar:sketch.begin"))
            wait(compact_ready)
            click_handle("workspace:ribbon")
            wait(lambda:call("observe.ui")["viewport"][1]==149)
            frame=display.dims(wid)
            x,y=int(frame["X"]),int(frame["Y"])
            display.move(x+550,y+99)
            # A physical horizontal wheel must reveal a different part of the
            # two-tier strip on a narrow display. Keep the pointer still.
            def tools(): return display.image().crop((x+20,y+82,x+880,y+143))
            time.sleep(.20)
            before=tools()
            caret=wait(lambda:handle("toolbar:dropdown:boolean"))
            display.scroll_right()
            wait(lambda:sum(ImageStat.Stat(ImageChops.difference(before,tools())).mean)>15)
            last_x = None
            def settled_caret():
                nonlocal last_x
                h = handle("toolbar:dropdown:boolean")
                if not h or h["x"] >= caret["x"] - 8:
                    return None
                if last_x is not None and abs(h["x"] - last_x) < 0.5:
                    return h
                last_x = h["x"]
                return None
            moved = wait(settled_caret)
            assert 0 < moved["x"]+moved["width"]/2 < 930, moved
            click_handle("toolbar:dropdown:boolean")
            check_popup_anchor("ribbon:menu:boolean",moved)
            display.key(wid,"Escape")
            wait(lambda:not handle("ribbon:menu:boolean"))
            click_handle("workspace:ribbon")
            wait(lambda:call("observe.ui")["viewport"][1]==72)
            display.resize(wid,int(full["WIDTH"]),int(full["HEIGHT"]))
            wait(lambda:call("observe.ui")["viewport"]==ui["viewport"])
            click_handle("workspace:ribbon")
            click_handle("ribbon:tab:View")
            wait(lambda:handle("ribbon:section:Orient"))
            click_handle("ribbon:tab:Model")
            wait(lambda:handle("toolbar:dropdown:boolean"))
            click_handle("workspace:ribbon")
            wait(lambda:call("observe.ui")["viewport"]==ui["viewport"])
            click_handle("appbar:switcher")
            click_handle("appbar:export")
            check_popup_anchor("ribbon:menu:export",handle("appbar:export"))
            click_handle("toolbar:doc.export_step")
            wait(lambda:doc.with_suffix(".step").is_file())
            assert doc.with_suffix(".step").read_bytes().startswith(b"ISO-10303-21")
            if not handle("appbar:export"):
                click_handle("appbar:switcher")
            click_handle("appbar:export")
            wait(lambda:handle("toolbar:doc.export_step"))
            display.key(wid,"Escape")
            wait(lambda:not handle("ribbon:menu:export"))
            if handle("appbar:export"):
                display.key(wid,"Escape")
                wait(lambda:not handle("appbar:export"))
            # Check the painted active underline after real mode switches. The
            # accent changes with the theme, but only one tab has a saturated rule.
            def highlighted(mode):
                rects = {h["name"]:h for h in call("observe.handles")["handles"]}
                frame = display.dims(wid)
                image = display.image()
                active = []
                for name in ("model", "code", "review"):
                    h = rects.get("workspace:"+name)
                    if not h: return False
                    u = round(float(frame["X"])+h["x"]+h["width"]/2)
                    v = round(float(frame["Y"])+h["y"]+h["height"])
                    rule = [image.getpixel((u,v-d))[:3] for d in (1,2,3)]
                    if any(max(rgb)-min(rgb)>90 for rgb in rule):
                        active.append(name)
                return active == [mode]
            wait(lambda:highlighted("model"))
            for mode in ("code", "review", "model"):
                click_handle("workspace:"+mode)
                wait(lambda:highlighted(mode))
            wait(lambda:call("observe.ui")["viewport"]==ui["viewport"])
            # Restoring the window also refits the studio camera. Measure its
            # live scale before projecting the known points on the part.
            restored = call("observe.ui")
            assert restored["viewport"] == ui["viewport"]
            for key in ("target", "yaw", "pitch"):
                assert restored["camera"][key] == ui["camera"][key], restored["camera"]
            ui = restored
        def geometry(ui):
            dims = display.dims(wid)
            x,y,w,h = ui["viewport"]
            x += float(dims["X"]); y += float(dims["Y"])
            mx, my = x+w/2, y+h/2
            depth = ui["camera"]["distance"] - (3 if legacy else 0)
            scale = h/(2*math.tan(math.radians(35)/2)*depth)
            return (mx,my), (mx+8*scale,my+2*scale), (x+w*.05,y+h*.12)

        points = geometry(ui)
        def colours():
            img = display.image()
            return [img.getpixel((round(u),round(v))) for u,v in points]

        def distance(a,b): return sum(abs(i-j) for i,j in zip(a,b))
        def plate():
            return plate_pixels(*colours(),shadow=not software)
        def move_off_model():
            display.move(*points[2])
        move_off_model()
        try:
            pixels = wait(plate)
        except RuntimeError as err:
            raise AssertionError({"camera":ui["camera"], "points":points, "pixels":colours()}) from err
        if software:
            # A flat physical face is one fill. Interior tessellation diagonals
            # must not introduce dark seams on an otherwise uniform plate.
            mx, my = points[0]
            radius = points[1][0] - mx
            img = display.image()
            ring = [img.getpixel((round(mx+radius*math.cos(a*math.pi/360)),
                                  round(my+radius*math.sin(a*math.pi/360)))) for a in range(720)]
            variation = max(distance(c, pixels[1]) for c in ring)
            assert variation < 24, f"visible seams on a planar CAD face: RGB variation {variation}"
        display.click(*points[1])
        def selected():
            picks = call("observe.ui")["selection"]
            return picks if picks and picks[0]["entity"]=="f1" and picks[0]["kind"]=="face" else None
        picks = wait(selected)
        move_off_model()
        def tint():
            cap = colours()[1]
            return cap if distance(cap,pixels[1])>24 and cap[0]-cap[2]>pixels[1][0]-pixels[1][2]+12 else None
        try:
            selected_pixel = wait(tint)
        except RuntimeError as err:
            raise AssertionError({"initial":pixels,"selected":colours()}) from err
        # Selecting the face places a manipulator at the exact bore center.
        # Click an exposed point still strictly inside the radius-5 aperture.
        pixel_per_mm = (points[1][0]-points[0][0])/8
        display.click(points[0][0]-2.5*pixel_per_mm,points[0][1]-1.8*pixel_per_mm)
        wait(lambda: not call("observe.ui")["selection"])
        if software:
            assert "CADIO_VIEWPORT native-gpu" not in log.read_text()
        else:
            assert "id-pick Some" in log.read_text() and "id-pick None" in log.read_text()
        display.resize(wid,1190,750)
        def resized():
            new = call("observe.ui")
            return new if abs(new["viewport"][2]-ui["viewport"][2])>40 else None
        after = wait(resized)
        points = geometry(after)
        move_off_model()
        resized_pixels = wait(plate)
        clash_pixels = interference_gate(call,display,wid)
        if not legacy: restore_gate(call, scratch)
        # GApplication forwards a second OS launch to the same visible workbench.
        second = scratch / "second plate.cadio"
        second.write_bytes(doc.read_bytes())
        sp.run([binary,"--nsh",second],env=env,check=True,timeout=10)
        wait(lambda: call("observe.document")["path"] == str(second))
        # Visibly guard a dirty document, cancel the native dialog, then save and quit.
        call("doc.create_body", {"width":4,"height":4,"above":2,"below":1})
        def centre():
            # The Gtk dialog is a centered overlay in the existing window.
            dims = display.dims(wid)
            x = int(dims["X"])+int(dims["WIDTH"])//2
            y = int(dims["Y"])+int(dims["HEIGHT"])//2
            return display.image().crop((x-80,y-40,x+80,y+40))
        def dialog_visible():
            # nsh 0.9 paints the center of its GTK alert in one of these
            # two theme surfaces. The cap/background may move after rebuild.
            pixels=centre().getdata()
            card=sum(p in ((23,23,23),(255,255,255)) for p in pixels)
            return card > len(pixels)*0.30
        wait(lambda: not dialog_visible())
        display.key(wid,"ctrl+q")
        wait(dialog_visible)
        display.key(wid,"Escape")
        wait(lambda:not dialog_visible())
        call("doc.save", {"path":str(second)})
        display.key(wid,"ctrl+q")
        assert win.wait(timeout=10)==0
        print(json.dumps({"host":"GTK/Wayland" if wayland else "GTK/X11","renderer":marker,"viewport":ui["viewport"],"face":picks,
            "hole_cap_outside":pixels,"selected_cap":selected_pixel,
            "resized":after["viewport"],"resized_hole_cap_outside":resized_pixels,
            "interference":clash_pixels,"ribbon_scroll_tabs_export":True,"chrome_top_bottom":[136,66] if legacy else [72,59],"second_launch_open":True,"cancelled_dirty_quit":True,"clean_quit":True}))
    except BaseException:
        print(log.read_text(), file=sys.stderr)
        raise
    finally:
        if win.poll() is None: win.terminate()
        try: win.wait(timeout=5)
        except sp.TimeoutExpired: win.kill(); win.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--software", action="store_true")
    parser.add_argument("--wayland", action="store_true")
    parser.add_argument("--timings", action="store_true", help="measure command-to-visible-frame latency and idle CPU")
    parser.add_argument("--legacy", action="store_true", help="use a legacy-only binary as the timing baseline")
    parser.add_argument("--period-ms",type=int,default=1500,help="minimum interval between benchmark inputs")
    parser.add_argument("--clash-only", action="store_true", help="run the two-body interference pixel check alone")
    parser.add_argument("--editor", action="store_true", help="exercise native source input and keyboard shortcuts")
    options = parser.parse_args()
    if options.period_ms<=0: parser.error("--period-ms must be positive")
    if options.legacy and (not options.timings or options.software or options.wayland):
        parser.error("--legacy requires --timings and an X11 comparison")
    with tempfile.TemporaryDirectory() as root:
        run(options.binary.resolve(), Path(root), options.software, options.wayland, options.timings, options.legacy, options.period_ms, options.editor, options.clash_only)
