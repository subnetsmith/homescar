#!/usr/bin/env python3
"""Uses the finished AppImage the way a person would, on a pretend screen with a pretend sound card.

Run inside dbus-run-session. Needs xvfb, picom, hsetroot, xdotool, imagemagick, pulseaudio, pulseaudio-utils,
libasound2-plugins and ffmpeg.
Leaves pictures and the app's log in check/.
"""
import json, math, os, re, sqlite3, struct, subprocess, sys, time, wave
from pathlib import Path

app = str(Path(sys.argv[1]).resolve())
out = Path("check").resolve()
data, music = out / "data", out / "Music"
for d in (data, music, out / "config"):
    d.mkdir(parents=True, exist_ok=True)
os.environ |= {"DISPLAY": ":97", "APPIMAGE_EXTRACT_AND_RUN": "1", "HOMESCAR_DATA": str(data), "XDG_CONFIG_HOME": str(out / "config")}
(out / "config/user-dirs.dirs").write_text(f'XDG_MUSIC_DIR="{music}"\n')
log = open(out / "app.log", "w")
failed = []


def check(what, ok, seen=""):
    print("PASS" if ok else "FAIL", what, seen, flush=True)
    if not ok:
        failed.append(what)


def run(*a):
    return subprocess.run(a, capture_output=True, text=True, check=True).stdout


def windows():
    """Every Homescar window you can see: title -> (x, y, width, height)."""
    found = {}
    for wid, title in re.findall(r'(0x\w+) "(Homescar[^"]*)"', run("xwininfo", "-root", "-tree")):
        info = run("xwininfo", "-id", wid)
        if "IsViewable" in info:
            at = [re.search(p, info)[1] for p in (r"left X:\s+(-?\d+)", r"left Y:\s+(-?\d+)", r"Width: (\d+)", r"Height: (\d+)")]
            found[title] = tuple(map(int, at))
    return found


def corner(title):
    return windows()[title][:2]


def picture(name):
    run("import", "-window", "root", str(out / f"{name}.png"))


def mean(title, x, y, w, h):
    """The average colour of part of a window, as it looks on the screen."""
    wx, wy = corner(title)
    crop = subprocess.run(["import", "-window", "root", "-crop", f"{w}x{h}+{wx + x}+{wy + y}", "-resize", "1x1!", "-depth", "8", "rgb:-"],
                          capture_output=True, check=True).stdout
    return tuple(crop[:3])


def mouse(title, x, y):
    wx, wy = corner(title)
    run("xdotool", "mousemove", str(wx + x), str(wy + y))
    time.sleep(0.15)


def click(title, x, y, times=1):
    mouse(title, x, y)
    run("xdotool", "click", "--repeat", str(times), "--delay", "90", "1")
    time.sleep(1.2)


def keys(title, *names):
    wid = re.search(r'(0x\w+) "' + re.escape(title) + '"', run("xwininfo", "-root", "-tree"))[1]
    run("xdotool", "windowfocus", "--sync", wid)
    run("xdotool", "key", "--delay", "60", *names)
    time.sleep(1.5)


def loudest(secs, do=None):
    """The loudest sample the pretend sound card got while `do` was done."""
    reel = out / "tape.raw"
    with open(reel, "wb") as f:  # a pipe would fill up and stop it
        tape = subprocess.Popen(["parec", "-d", "@DEFAULT_MONITOR@", "--format=s16le", "--latency-msec=50"], stdout=f)
    time.sleep(1)
    if do:
        do()
    time.sleep(secs)
    tape.terminate()
    tape.wait()
    got = reel.read_bytes()
    reel.unlink()
    return max(map(abs, struct.unpack(f"<{len(got) // 2}h", got[: len(got) // 2 * 2])), default=0)


def drag(title, x, y, dx, dy):
    mouse(title, x, y)
    run("xdotool", "mousedown", "1")
    for i in range(1, 11):
        time.sleep(0.05)
        run("xdotool", "mousemove_relative", "--", str(dx * i // 10 - dx * (i - 1) // 10), str(dy * i // 10 - dy * (i - 1) // 10))
    time.sleep(0.2)
    run("xdotool", "mouseup", "1")
    time.sleep(0.8)


def saved():
    with sqlite3.connect(data / "homescar.db") as db:
        return json.loads(db.execute("SELECT value FROM saved WHERE key = 'app'").fetchone()[0])


def start():
    p = subprocess.Popen([app], stdout=log, stderr=log)
    for _ in range(60):
        time.sleep(0.5)
        if len(windows()) >= 3:
            break
    time.sleep(12)  # the test machine has no graphics card, and draws slowly the first time
    return p


SHELL, ROCK, PURSE, GLASS = "Homescar", "Homescar library", "Homescar queue", "Homescar settings"
OVERLAY = "Homescar overlay"
BEHIND = (0x7A, 0x20, 0x48)


def all_drawn(when):
    seen = windows()
    check(f"{when}: all three pieces are there", set(seen) == {SHELL, ROCK, PURSE}, seen)
    for title, box in {SHELL: (150, 170, 20, 20), ROCK: (440, 20, 60, 12), PURSE: (100, 66, 100, 12)}.items():
        colour = mean(title, *box) if title in seen else BEHIND
        check(f"{when}: {title} is drawn", max(abs(a - b) for a, b in zip(colour, BEHIND)) > 20, colour)


for n, note in enumerate((330, 440)):
    with wave.open(str(music / f"{n + 1} tone.wav"), "wb") as w:
        w.setparams((2, 2, 44100, 0, "NONE", ""))
        w.writeframes(b"".join(struct.pack("<hh", *(int(9000 * math.sin(i * note * math.tau / 44100)),) * 2) for i in range(44100 * 12)))
with sqlite3.connect(data / "homescar.db") as db:
    db.execute("CREATE TABLE saved (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    places = {"shell": [150, 180], "panels": {"library": {"open": True}, "queue": {"open": True}}}
    db.execute("INSERT INTO saved VALUES ('app', ?)", (json.dumps({"volume": 0.0, "places": places}),))

screen = subprocess.Popen(["Xvfb", ":97", "-screen", "0", "1600x900x24"])
time.sleep(2)
run("hsetroot", "-solid", "#7a2048")
glass = subprocess.Popen(["picom", "--backend", "xrender", "--config", "/dev/null"])
subprocess.run(["pulseaudio", "--start", "--exit-idle-time=-1"], check=True)
run("pactl", "load-module", "module-null-sink")
try:
    homescar = start()
    picture("1 opened")
    all_drawn("first start")

    before = windows()
    drag(SHELL, 200, 180, 40, 30)
    after = windows()
    check("dragging the shell brings its panels", all(after[k][:2] == (before[k][0] + 40, before[k][1] + 30) for k in before), after)
    home = corner(ROCK)
    drag(ROCK, 500, 24, 120, 60)
    check("a panel can be pulled off", corner(ROCK) == (home[0] + 120, home[1] + 60) and corner(SHELL) == after[SHELL][:2], corner(ROCK))
    drag(ROCK, 500, 24, -110, -52)
    check("and clicks back into place", corner(ROCK) == home, corner(ROCK))

    click(SHELL, 214, 48)
    check("the queue goes away", PURSE not in windows())
    click(SHELL, 214, 48)
    all_drawn("after reopening the queue")

    click(ROCK, 216, 191)  # Use my Music folder
    time.sleep(2)
    click(ROCK, 153, 32)  # Songs
    click(ROCK, 300, 104, times=2)
    time.sleep(7)
    picture("2 playing")
    now = saved()
    check("a song plays through the sound card", len(now["queue"]["entries"]) == 2 and now["at"] > 2, (now["at"], len(now["queue"]["entries"])))
    time.sleep(12)
    now = saved()
    check("and runs into the next one", now["queue"]["current"] == now["queue"]["entries"][1]["uid"], now["at"])

    old = windows()
    click(SHELL, 246, 61)
    time.sleep(2)
    now = windows()
    check("settings opens, and the rest moves over to make room", GLASS in now and all(now[k][0] > old[k][0] for k in old), now)
    def colours():
        return mean(SHELL, 60, 180, 220, 30), mean(GLASS, 120, 200, 200, 30), mean(ROCK, 440, 20, 60, 12)
    plain = colours()
    click(GLASS, 141, 131)  # the second theme
    time.sleep(1.5)
    picture("3 night dive")
    check("a theme changes every piece", all(max(abs(a - b) for a, b in zip(*pair)) > 5 for pair in zip(plain, colours())), (plain, colours()))

    click(GLASS, 73, 131)
    before = windows()
    keys(GLASS, *["Tab"] * 20, "space")  # from the limpet to 150%
    time.sleep(4)
    now = windows()
    picture("4 bigger")
    check("it can be made bigger", now[SHELL][2:] == (585, 645) and now[ROCK][2:] == (1000, 650), now)
    keys(GLASS, "shift+Tab", "shift+Tab", "space")
    time.sleep(4)
    check("and its usual size again", windows() == before, windows())

    mouse(GLASS, 180, 200)
    run("xdotool", "click", "--repeat", "40", "--delay", "30", "4")  # back to the top of the list
    time.sleep(1)
    click(GLASS, 277, 359)  # Bizarre, which isn't a shell
    time.sleep(4)
    now = windows()
    x, y = now[SHELL][:2]
    check("another kind of player lines its panels up", [now[k][:2] for k in (ROCK, PURSE, GLASS)] == [(x + 358, y), (x, y + 248), (x - 348, y)], now)
    click(ROCK, 177, 32)  # Songs
    click(ROCK, 300, 104, times=2)
    click(SHELL, 278, 32)
    time.sleep(1)
    now = windows()
    check("the overlay opens in the corner", OVERLAY in now and now[OVERLAY][0] > 1000 and now[OVERLAY][1] > 700, now)
    drag(OVERLAY, 120, 35, -200, -80)
    check("and can be moved", corner(OVERLAY) == (now[OVERLAY][0] - 200, now[OVERLAY][1] - 80), corner(OVERLAY))
    seen = mean(OVERLAY, 140, 14, 60, 8)
    check("and is drawn", max(abs(a - b) for a, b in zip(seen, BEHIND)) > 20, seen)
    time.sleep(1)
    picture("5 another player and the overlay")
    click(OVERLAY, 248, 41)
    time.sleep(6)
    paused = saved()["at"]
    time.sleep(6)
    check("its pause button pauses", 0 < paused == saved()["at"], (paused, saved()["at"]))
    click(OVERLAY, 306, 41)
    check("its close button puts it away", OVERLAY not in windows())
    click(GLASS, 71, 131)  # back to the limpet
    time.sleep(1.5)
    click(SHELL, 246, 61)
    check("and everything goes home again after", {k: v[:2] for k, v in windows().items()} == {k: v[:2] for k, v in old.items()}, windows())
    click(SHELL, 306, 135)
    check("the close button closes it", homescar.wait(10) == 0)
    for n in (2, 3):
        homescar = start()
        picture(f"start {n}")
        all_drawn(f"start {n}")
        click(SHELL, 306, 135)
        homescar.wait(10)

    # loud enough to record, and with a video to play
    run("ffmpeg", "-f", "lavfi", "-i", "testsrc2=d=40:s=640x360", "-f", "lavfi", "-i", "sine=d=40", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", str(music / "3 film.mp4"))
    with sqlite3.connect(data / "homescar.db") as db:
        db.execute("UPDATE saved SET value = ? WHERE key = 'app'", (json.dumps(saved() | {"volume": 0.8}),))
    homescar = start()
    quiet = loudest(1)
    heard = [loudest(1, lambda: click(SHELL, 214, 48, times=2)) for _ in range(3)]
    check("its keys make a sound", quiet < 20 and min(heard) > 300, (quiet, heard))
    click(SHELL, 246, 61)
    click(GLASS, 141, 260)  # Old TV
    time.sleep(3)
    click(ROCK, 153, 32)  # Songs
    click(ROCK, 300, 148, times=2)
    time.sleep(8)
    picture("6 television")
    check("a video's sound plays", saved()["at"] > 1 and loudest(1) > 300, saved()["at"])
    keys(SHELL, "m")
    check("and the player still listens", loudest(1) < 20)
except Exception as e:
    picture("stuck")
    check("got to the end", False, repr(e))
finally:
    subprocess.run(["pkill", "-x", "homescar"])
    subprocess.run(["pulseaudio", "--kill"])
    glass.kill()
    screen.kill()
broken = [line for line in (out / "app.log").read_text().splitlines() if re.match(r"(shell|library|queue|settings|overlay): ", line)]
check("no page errors", not broken, broken)
for d in (data, music, out / "config"):
    subprocess.run(["rm", "-rf", str(d)])
sys.exit(bool(failed))
