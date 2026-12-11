"""Operate an isolated Xvfb or Sway display through its compositor protocols."""
import io
import json
import os
import subprocess as sp
from PIL import Image, ImageGrab


class LinuxDisplay:
    def __init__(self, wayland=False, legacy=False):
        self.wayland = wayland
        self.pid = None
        self.title = "^Untitled document$" if legacy else "^Cadio$"
        self.input_env = {**os.environ}
        if wayland: self.input_env["DISPLAY"] = os.environ["CADIO_TEST_PARENT_DISPLAY"]

    def sway(self, command):
        result = json.loads(sp.check_output(["swaymsg", "-r", command]))
        if not all(reply["success"] for reply in result):
            raise RuntimeError(result)

    def node(self):
        def visit(n):
            if (n.get("app_id") == "systems.thinksmart.cadio" and n.get("visible")
                    and n.get("name") == "Cadio" and n.get("pid")==self.pid):
                return n
            return next((v for c in n["nodes"]+n["floating_nodes"] if (v:=visit(c))),None)
        return visit(json.loads(sp.check_output(["swaymsg","-r","-t","get_tree"])))

    def window(self,pid):
        self.pid = pid
        if self.wayland:
            node = self.node()
            return node["id"] if node else None
        p = sp.run(["xdotool","search","--all","--onlyvisible","--pid",str(pid),"--name",self.title],capture_output=True,text=True)
        return p.stdout.splitlines()[0] if p.stdout.strip() else None

    def dims(self,wid):
        if self.wayland:
            r = self.node()["rect"]
            return {k.upper():v for k,v in r.items()}
        return dict(line.split("=",1) for line in sp.check_output(
            ["xdotool","getwindowgeometry","--shell",wid],text=True).splitlines())

    def move(self,x,y):
        sp.run(["xdotool","mousemove",str(round(x)),str(round(y))],check=True,env=self.input_env)

    def click(self,x,y):
        self.move(x,y)
        sp.run(["xdotool","click","1"],check=True,env=self.input_env)

    def scroll_right(self):
        if self.wayland:
            # Sway's nested X11 backend drops horizontal wheel buttons. Use
            # the compositor's virtual pointer axis on the actual Wayland seat.
            sp.run(["wlrctl","pointer","scroll","0","120"],check=True)
        else:
            sp.run(["xdotool","click","--repeat","9","--delay","30","7"],env=self.input_env,check=True)

    def image(self):
        if self.wayland:
            return Image.open(io.BytesIO(sp.check_output(["grim","-t","ppm","-"]))).convert("RGB")
        return ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")

    def resize(self,wid,w,h):
        if self.wayland: self.sway(f"[con_id={wid}] resize set width {w} px height {h} px")
        else: sp.run(["xdotool","windowsize",wid,str(w),str(h)],check=True)

    def key(self,wid,key):
        if self.wayland:
            self.sway(f"[con_id={wid}] focus")
            sp.run(["xdotool","key",key],env=self.input_env,check=True)
        else: sp.run(["xdotool","windowfocus",wid,"key",key],check=True)
