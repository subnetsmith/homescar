#!/usr/bin/env python3
"""The one-window way COSMIC gets (HOMESCAR_STAGE=1), on a pretend screen: one window, clicks only where a piece is.

Run inside dbus-run-session, after try_linux.py has the same tools. Leaves a picture and the app's log in check/stage/.
"""
import json, os, re, sqlite3, subprocess, sys, time
from pathlib import Path

app = str(Path(sys.argv[1]).resolve())
out = Path("check/stage").resolve()
data = out / "data"
data.mkdir(parents=True, exist_ok=True)
os.environ |= {"DISPLAY": ":98", "APPIMAGE_EXTRACT_AND_RUN": "1", "HOMESCAR_DATA": str(data), "HOMESCAR_STAGE": "1"}
failed = []
BEHIND = (0x20, 0x48, 0x7A)
SHELL = (150, 180)
QUEUE = (150, 180 + 304 + 8)  # under the shell's 304-high body, 8 apart


def check(what, ok, seen=""):
    print("PASS" if ok else "FAIL", what, seen, flush=True)
    if not ok:
        failed.append(what)


def run(*a):
    return subprocess.run(a, capture_output=True, text=True, check=True, timeout=20).stdout


def windows():
    found = {}
    for wid, title in re.findall(r'(0x\w+) "(Homescar[^"]*)"', run("xwininfo", "-root", "-tree")):
        info = run("xwininfo", "-id", wid)
        if "IsViewable" in info:
            found[title] = tuple(int(re.search(p, info)[1]) for p in (r"left X:\s+(-?\d+)", r"left Y:\s+(-?\d+)", r"Width: (\d+)", r"Height: (\d+)"))
    return found


def colour(x, y, size="20x20"):
    got = subprocess.run(["import", "-window", "root", "-crop", f"{size}+{x}+{y}", "-resize", "1x1!", "-depth", "8", "rgb:-"], capture_output=True, check=True).stdout
    return tuple(got[:3])


def drawn(x, y, size="20x20"):
    return max(abs(a - b) for a, b in zip(colour(x, y, size), BEHIND)) > 20


def takes_click(x, y):
    """Is there a window under this point that would get the click, or does it go to the desktop?"""
    run("xdotool", "mousemove", str(x), str(y))
    time.sleep(0.2)
    got = subprocess.run(["xdotool", "getmouselocation", "--shell"], capture_output=True, text=True, timeout=10)
    found = re.search(r"WINDOW=(\d+)", got.stdout)
    if not found:
        print("getmouselocation:", got.returncode, got.stdout, got.stderr, flush=True)
        return None
    return int(found[1]) != root


def whose(x, y):
    """Every shown top window over a point (xwininfo can't see input shapes), and whether a real click there reaches the desktop."""
    over = []
    for wid in re.findall(r"^\s+(0x[0-9a-f]+)", run("xwininfo", "-root", "-children"), re.M):
        info = run("xwininfo", "-id", wid)
        g = [int(re.search(p, info)[1]) for p in (r"left X:\s+(-?\d+)", r"left Y:\s+(-?\d+)", r"Width: (\d+)", r"Height: (\d+)")]
        if "IsViewable" in info and g[0] <= x < g[0] + g[2] and g[1] <= y < g[1] + g[3]:
            over.append((wid, re.search(r'Window id: \S+ (.*)', info)[1], g, run("xprop", "-id", wid, "WM_CLASS").strip()))
    # xev on the root only hears the press if no window took it
    ear = subprocess.Popen(["xev", "-root", "-event", "button"], stdout=subprocess.PIPE, text=True)
    time.sleep(1)
    run("xdotool", "mousemove", str(x), str(y), "click", "1")
    time.sleep(1)
    ear.terminate()
    heard = "ButtonPress" in ear.communicate(timeout=10)[0]
    return {"over": over, "desktop got the click": heard, "takes clicks in": click_area(over[0][0]) if over else None}


def click_area(wid):
    """The rectangles a window takes clicks in, as the X server has them."""
    from Xlib import display
    from Xlib.ext import shape
    w = display.Display().create_resource_object("window", int(wid, 16))
    return [(r.x, r.y, r.width, r.height) for r in w.shape_get_rectangles(shape.SK.Input).rectangles]


def at(spot, x, y):
    return spot[0] + x, spot[1] + y


def saved():
    with sqlite3.connect(data / "homescar.db") as db:
        return json.loads(db.execute("SELECT value FROM saved WHERE key = 'app'").fetchone()[0])


with sqlite3.connect(data / "homescar.db") as db:
    db.execute("CREATE TABLE saved (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    places = {"shell": list(SHELL), "panels": {"queue": {"open": True}}}
    db.execute("INSERT INTO saved VALUES ('app', ?)", (json.dumps({"volume": 0.0, "places": places}),))

screen = subprocess.Popen(["Xvfb", ":98", "-screen", "0", "1600x900x24"])
time.sleep(2)
root = int(re.search(r"Window id: (0x\w+)", run("xwininfo", "-root"))[1], 16)
run("hsetroot", "-solid", "#20487a")
glass = subprocess.Popen(["picom", "--backend", "xrender", "--config", "/dev/null"])
log = open(out / "app.log", "w")
homescar = subprocess.Popen([app], stdout=log, stderr=log)
try:
    for _ in range(60):
        time.sleep(0.5)
        if windows():
            break
    time.sleep(15)  # no graphics card: the first drawing is slow
    run("import", "-window", "root", str(out / "1 opened.png"))
    seen = windows()
    check("one window for everything", list(seen) == ["Homescar"], seen)
    check("and it covers the screen", seen.get("Homescar") == (0, 0, 1600, 900), seen)
    check("the shell is drawn where it was left", drawn(*at(SHELL, 150, 170)))
    check("the queue is drawn docked under it", drawn(*at(QUEUE, 100, 66)))
    check("the shell takes clicks", takes_click(*at(SHELL, 160, 180)))
    check("the queue takes clicks", takes_click(*at(QUEUE, 110, 76)))
    check("an empty part of the screen doesn't", takes_click(1400, 800) is False, whose(1400, 800))
    check("nor does the empty part beside the shell", takes_click(*at(SHELL, 600, 40)) is False)

    run("xdotool", "mousemove", *map(str, at(SHELL, 200, 180)))
    run("xdotool", "mousedown", "1")
    for _ in range(10):
        time.sleep(0.05)
        run("xdotool", "mousemove_relative", "--", "4", "3")
    time.sleep(0.3)
    run("xdotool", "mouseup", "1")
    time.sleep(1)
    moved = None
    for _ in range(20):
        moved = saved().get("places", {}).get("shell")
        if moved == [SHELL[0] + 40, SHELL[1] + 30]:
            break
        time.sleep(0.5)
    check("dragging moves the shell with the pointer", moved == [SHELL[0] + 40, SHELL[1] + 30], moved)
    QUEUE = (QUEUE[0] + 40, QUEUE[1] + 30)
    SHELL = (SHELL[0] + 40, SHELL[1] + 30)
    check("the queue comes along", drawn(*at(QUEUE, 100, 66)) and takes_click(*at(QUEUE, 110, 76)))
    check("and clicks follow them", takes_click(*at(SHELL, 160, 180)) and takes_click(SHELL[0] - 30, SHELL[1] + 150) is False)

    run("xdotool", "mousemove", *map(str, at(SHELL, 214, 48)))
    run("xdotool", "click", "1")
    time.sleep(2)
    run("import", "-window", "root", str(out / "2 queue put away.png"))
    check("putting the queue away hides it", not drawn(*at(QUEUE, 100, 66)))
    check("and clicks go through where it was", takes_click(*at(QUEUE, 110, 76)) is False)

    # again, with the library lying over the shell
    homescar.terminate()
    homescar.wait(10)
    with sqlite3.connect(data / "homescar.db") as db:
        places = {"shell": [150, 180], "panels": {"library": {"open": True, "at": [300, 120]}, "settings": {"open": True, "at": [1150, 200]}}}
        db.execute("UPDATE saved SET value = ? WHERE key = 'app'", (json.dumps({"volume": 0.0, "places": places}),))
    homescar = subprocess.Popen([app], stdout=log, stderr=log)
    time.sleep(20)
    run("import", "-window", "root", str(out / "3 library over the shell.png"))
    check("the library is drawn down to its bottom edge", drawn(340, 590, "60x10"))
    check("the shell shows through the library's see-through edge", drawn(302, 300, "8x40"))

    def wear(x, y):
        run("xdotool", "mousemove", str(x), str(y), "click", "1")
        time.sleep(6)
    wear(1224, 450)
    run("import", "-window", "root", str(out / "4 tape.png"))
    check("the tape recorder reaches below where the limpet did", drawn(200, 560))
    wear(1224, 320)
    run("import", "-window", "root", str(out / "5 limpet again.png"))
    check("and is gone once the limpet is back on", not drawn(200, 560) and drawn(200, 300))
finally:
    homescar.terminate()
    homescar.wait(10)
    glass.terminate()
    screen.terminate()

print("FAILED:" if failed else "ALL GOOD", *failed)
sys.exit(1 if failed else 0)
