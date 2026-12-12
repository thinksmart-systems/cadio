"""Measure commands through their visible canvas response on the private display."""
import os
import re
import statistics
import math
import time
from pathlib import Path
from PIL import ImageChops, ImageStat


def plate_pixels(hole, cap, outside, shadow):
    """Check a clear bore and a distinct metal cap at the top camera."""
    def diff(a,b): return sum(abs(i-j) for i,j in zip(a,b))
    # The GPU ground shadow is visible through the aperture. It attenuates
    # the warm sheet uniformly, unlike the cool metal of a filled cap.
    if shadow:
        clear = all(.68*b-3 < h < .86*b+3 for h,b in zip(hole,outside)) and max(hole)-min(hole)<18
    else:
        clear = diff(hole,outside)<12
    if clear and min(diff(hole,cap),diff(cap,outside))>30:
        return [hole,cap,outside]


def timings(display, wid, pid, call, log, legacy, period_ms, software):
    def layout():
        return call("observe.ui")["viewport"]
    def resize(size, current):
        dims = display.dims(wid)
        display.resize(wid,int(dims['WIDTH'])+round(size[0]-current[2]),
                       int(dims['HEIGHT'])+round(size[1]-current[3]))
    def rect():
        x,y,w,h = layout()
        dims = display.dims(wid)
        return x+int(dims['X']), y+int(dims['Y']), w,h
    def wait(check):
        until=time.monotonic()+12
        while time.monotonic()<until:
            if result:=check(): return result
        raise RuntimeError("no visible change after command")
    def at_size(size):
        x,y,w,h=layout()
        return (x,y,w,h) if abs(w-size[0])<=1 and abs(h-size[1])<=1 else None
    def thumbnail(r):
        x,y,w,h=r
        area=(round(x+.12*w),round(y+.15*h),round(x+.88*w),round(y+.85*h))
        return display.image().crop(area).resize((96,72))
    def delta(a,b): return sum(ImageStat.Stat(ImageChops.difference(a,b)).mean)
    def serial(operation):
        t=time.monotonic()
        operation()
        return round((time.monotonic()-t)*1000,1)
    size=(900,600)
    resize(size,layout()); wait(lambda:at_size(size))
    call("view.named",{"name":"front" if legacy else "top"}); call("view.fit")
    x,y,w,h=box=rect()
    display.move(x+w*.07,y+h*.14)
    def stable():
        before=thumbnail(box)
        time.sleep(.12)
        return before if delta(before,thumbnail(box))<.5 else None
    wait(stable)
    distance=call("observe.ui")["camera"]["distance"]
    px_per_mm=h/(2*math.tan(math.radians(35)/2)*(distance-(3 if legacy else 0)))
    def plate():
        image=display.image()
        at=lambda a,b: image.getpixel((round(a),round(b)))
        hole=at(x+w/2,y+h/2); outside=at(x+w*.05,y+h*.12)
        cap=at(x+w/2+8*px_per_mm,y+h/2+2*px_per_mm)
        return plate_pixels(hole,cap,outside,shadow=not (software or legacy))
    colours=wait(plate)
    sample_cost=[serial(lambda:thumbnail(box)) for _ in range(6)]
    trace_at=len(log.read_text())
    orbit=[]; orbit_starts=[]; resize_starts=[]
    def pace(starts):
        if starts: time.sleep(max(0.,starts[-1]+period_ms/1000-time.monotonic()))
        starts.append(time.monotonic())
    def cadence(starts):
        return round(statistics.median([1000*(b-a) for a,b in zip(starts,starts[1:])]),1)
    def p95(values): return sorted(values)[math.ceil(.95*len(values))-1]
    for yaw in (.19,-.19)*12:
        pace(orbit_starts)
        previous=thumbnail(box)
        def rotate():
            call("view.orbit",{"yaw":yaw,"pitch":yaw*.7})
            wait(lambda:delta(previous,thumbnail(box))>3)
        orbit.append(serial(rotate))
        wait(stable)
    trace=log.read_text()[trace_at:]
    encode=[int(n)*.001 for n in re.findall(r"TRACE native viewport encode mean ([0-9]+) us",trace)]
    # No agent requests during this interval. /proc includes the whole GUI
    # process and its threads, and the trace count distinguishes encoded frames.
    def ticks(stat):
        fields=stat.read_text().rsplit(")",1)[1].split()
        return int(fields[11])+int(fields[12])
    def threads():
        samples={}
        for task in (Path("/proc")/str(pid)/"task").iterdir():
            try: samples[(int(task.name),(task/"comm").read_text().strip())]=ticks(task/"stat")
            except FileNotFoundError: pass
        return samples
    def compositor():
        if display.wayland:
            return int(Path(os.environ["SWAYSOCK"]).stem.split(".")[-1])
        for proc in Path("/proc").glob("[0-9]*"):
            try:
                args=(proc/"cmdline").read_bytes().split(b"\0")
                if Path(os.fsdecode(args[0])).name=="Xvfb" and os.fsencode(os.environ["DISPLAY"]) in args:
                    return int(proc.name)
            except (IndexError, OSError): pass
    comp=compositor(); tps=os.sysconf("SC_CLK_TCK")
    def cpu_seconds(pid): return ticks(Path(f"/proc/{pid}/stat"))/tps
    def frames(): return log.read_text().count("TRACE frame gap mean ")
    time.sleep(1.5)
    idle=[]; busy={}
    for _ in range(3):
        t0=time.monotonic(); cpu=cpu_seconds(pid); c=cpu_seconds(comp) if comp else 0
        old=threads(); n=frames()
        time.sleep(5)
        elapsed=time.monotonic()-t0
        for task,now in threads().items():
            if (diff:=now-old.get(task,now)): busy[task[1]]=busy.get(task[1],0)+diff
        idle.append({"s":round(elapsed,2),"app_cpu_percent":round(100*(cpu_seconds(pid)-cpu)/elapsed,2),
                     "compositor_cpu_percent":round(100*(cpu_seconds(comp)-c)/elapsed,2) if comp else None,
                     "viewport_frame_gaps":frames()-n})
    panels = None
    if not legacy:
        # The inspector changes its own rows. None of these requests change model pixels.
        dims = display.dims(wid)
        display.move(float(dims["X"]) + 8, float(dims["Y"]) + 8)
        wait(stable)
        time.sleep(.5)
        reference = call("observe.ui")
        start = frames()
        for _ in range(2):
            call("ui.metrics_toggle", {})
            call("observe.handles")
            time.sleep(.25)
            current = call("observe.ui")
            assert current["viewport"] == reference["viewport"], (reference["viewport"], current["viewport"])
            assert current["camera"] == reference["camera"], (reference["camera"], current["camera"])
        panels = frames()-start
        assert panels == 0, f"inspector/read commands encoded {panels} redundant GPU frames"
    call("view.named", {"name":"front" if legacy else "top"})
    wait(stable)
    resize_ms=[]
    for target in [(1050,670),size]*10:
        pace(resize_starts)
        before=thumbnail(box)
        original=layout()
        def resize_visible():
            nonlocal box
            resize(target,original)
            wait(lambda:at_size(target))
            # Use the old screen-space crop for this comparison. Resampling
            # the new viewport into the same box could hide a real resize.
            wait(lambda:delta(before,thumbnail(box))>4)
            box=rect()
        resize_ms.append(serial(resize_visible))
        wait(stable)
    return {"api":"agent to compositor pixel change","requested_period_ms":period_ms,"renderer":"legacy-gpui" if legacy else "nsh",
            "fixture":"24x24x6 radius-5 through hole","hole_cap_outside":colours,"viewport":size,"orbit_ms":orbit,
            "orbit_median_ms":statistics.median(orbit),"orbit_p95_ms":p95(orbit),
            "orbit_interval_median_ms":cadence(orbit_starts),"resize_interval_median_ms":cadence(resize_starts),
            "capture_only_median_ms":statistics.median(sample_cost),
            "native_encoding_median_ms":round(statistics.median(encode),2) if encode else None,
            "native_encoded_frames_during_orbit":len(encode) if encode else None,"resize_ms":resize_ms,
            "resize_median_ms":statistics.median(resize_ms),"resize_p95_ms":p95(resize_ms),
            "inspector_only_gpu_frames":panels,"idle_five_second_windows":idle,"app_idle_cpu_ms_by_thread_name":{k:round(v*1000/tps) for k,v in busy.items()}}
