"""See dev/decks.sh. Arguments: BINARY FIXTURES OUT NAME WIDTHxHEIGHT ORDER SET [metered|closed]..."""
import glob, os, shutil, signal, subprocess, sys, time

BIN, FIXTURES, OUT, NAME, SIZE, ORDER, SET = sys.argv[1:8]
FLAGS = sys.argv[8:]
PLAYER = "kqdecks"
RT = f"/run/user/{os.getuid()}/kqd{os.getpid()}"  # Short: socket paths are limited.
TICK = os.sysconf("SC_CLK_TCK")
LENGTH = 100.0  # Of every track dev/fixtures.sh makes.
FADE = next((float(w[5:]) for w in SET.split(",") if w.startswith("fade=")), 6.0)


def pc(*args):
    try:
        r = subprocess.run(["playerctl", "-p", PLAYER, *args], capture_output=True, text=True, timeout=5)
        return r.stdout.strip() if r.returncode == 0 else ""
    except subprocess.TimeoutExpired:
        return ""


def num(text, fallback=-1.0):
    try:
        return float(text)
    except ValueError:
        return fallback


def wait(condition, seconds, every=0.1):
    end = time.time() + seconds
    while time.time() < end:
        value = condition()
        if value:
            return value
        time.sleep(every)
    return None


def tree(root):
    ps = {}
    for d in glob.glob("/proc/[0-9]*"):
        try:
            s = open(d + "/stat").read()
            f = s[s.rindex(")") + 2:].split()
            ps[int(d[6:])] = (int(f[1]), int(f[11]) + int(f[12]))
        except (OSError, ValueError):
            pass
    keep = {root}
    while True:
        new = {p for p, v in ps.items() if v[0] in keep} - keep
        if not new:
            return {p: ps[p][1] for p in keep if p in ps}
        keep |= new


def cost(root, seconds):
    before, started = tree(root), time.time()
    time.sleep(seconds)
    after, took = tree(root), time.time() - started
    return 100 * sum(v - before.get(k, 0) for k, v in after.items()) / TICK / took


os.makedirs(OUT + "/shots", exist_ok=True)
os.makedirs(RT, mode=0o700)
work = f"{OUT}/decks-{NAME}"
os.makedirs(work, exist_ok=True)
config = work + "/sway.cfg"
with open(config, "w") as f:
    f.write(f"output HEADLESS-1 resolution {SIZE} position 0 0\ndefault_border none\nfocus_follows_mouse no\n")
base = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK")}
base.update(XDG_RUNTIME_DIR=RT, CC_PLACE="off", QT_QPA_PLATFORM="wayland", QT_FORCE_STDERR_LOGGING="1",
            QT_NO_XDG_DESKTOP_PORTAL="1", KQ_NO_AUDIO="1", KQ_DJ_FIXTURES=FIXTURES, KQ_DJ_FIXTURE_ORDER=ORDER,
            KQ_DJ_FIXTURE_SET=SET, KQ_MPRIS_NAME="org.mpris.MediaPlayer2." + PLAYER, KQ_CACHE=work + "/cache",
            KQ_METERED="yes" if "metered" in FLAGS else "no", XDG_CONFIG_HOME=work + "/config", XDG_DATA_HOME=work + "/data")
if "closed" not in FLAGS:
    base["KQ_DECKS"] = "1"
if "fresh" in FLAGS:
    shutil.rmtree(work + "/cache", ignore_errors=True)
sway = subprocess.Popen(["sway", "-c", config], env={**base, "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1"},
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
app = held = None
try:
    display = wait(lambda: [os.path.basename(x) for x in glob.glob(RT + "/wayland-*") if not x.endswith(".lock")], 10)
    env = {**base, "WAYLAND_DISPLAY": display[0]}

    def shot(step):
        path = f"{OUT}/shots/{NAME}-{SIZE}-{step}.png"
        subprocess.run(["grim", "-o", "HEADLESS-1", path], env=env, stderr=subprocess.DEVNULL)
        print("SHOT", path, flush=True)

    def key(name):
        subprocess.run(["wtype", "-s", "120", "-k", name], env=env, stderr=subprocess.DEVNULL)

    # A keyboard that stays plugged in, so the seat has one before the app
    # asks: keys then reach the window from the first one (as in dev/shots.py).
    held = subprocess.Popen(["wtype", "-s", "3600000"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    app = subprocess.Popen([BIN], env=env, stdout=open(work + "/app.log", "w"), stderr=subprocess.STDOUT, start_new_session=True)
    assert wait(lambda: pc("status") == "Playing", 40), "never played"
    first = pc("metadata", "title")
    time.sleep(7)
    shot("1-playing")
    if "cost" in FLAGS:
        print(f"COST {NAME} {SIZE} playing: {cost(app.pid, 10):.1f}% of one core", flush=True)
    if "toggle" in FLAGS:
        # D closes the view and opens it again; the music goes on.
        a = num(pc("position"))
        key("d"); time.sleep(1.5)
        shot("1b-closed")
        print(f"COST {NAME} {SIZE} closed again: {cost(app.pid, 8):.1f}% of one core", flush=True)
        key("d"); time.sleep(1.5)
        shot("1c-reopened")
        b = num(pc("position"))
        print(f"CHECK the music went on through closing and opening: {b - a:.1f} s in about 11 s", flush=True)
    if "marks" in FLAGS:
        # Bar 1 and the drop where the track is now, the outro further on;
        # then the drop again in the same place takes that mark away.
        key("b"); time.sleep(0.4)
        key("f"); time.sleep(0.6)
        shot("1m-marked")
        pc("position", f"{LENGTH * 0.6:.1f}")
        time.sleep(2.5)
        key("o"); time.sleep(0.6)
        shot("1n-outro-marked")
        print("CHECK marks kept:", sorted(os.listdir(work + "/cache/marks")) if os.path.isdir(work + "/cache/marks") else "none", flush=True)
        for name in sorted(glob.glob(work + "/cache/marks/*.json")):
            print("MARKS", os.path.basename(name), open(name).read(), flush=True)
    if "short" not in FLAGS:
        # Leaves the engine the time to read the beats before the fade.
        pc("position", f"{LENGTH - FADE - 24:.1f}")
        time.sleep(9)
        shot("2-before")
        start = LENGTH - FADE
        wait(lambda: num(pc("position")) >= start + 1.2 or pc("metadata", "title") != first, 30, 0.05)
        shot("3-mix-start")
        wait(lambda: num(pc("position")) >= start + FADE * 0.5 or pc("metadata", "title") != first, 30, 0.05)
        shot("4-mix-middle")
        if "cost" in FLAGS:
            print(f"COST {NAME} {SIZE} mixing: {cost(app.pid, FADE * 0.3):.1f}% of one core", flush=True)
        wait(lambda: num(pc("position")) >= start + FADE * 0.85 or pc("metadata", "title") != first, 30, 0.05)
        shot("5-mix-late")
        wait(lambda: pc("metadata", "title") != first, 30)
        time.sleep(5)
        shot("6-after")
    print("CHECK no crash:", app.poll() is None, flush=True)
    pc("pause")
    time.sleep(0.6)
    if "cost" in FLAGS:
        print(f"COST {NAME} {SIZE} paused: {cost(app.pid, 5):.1f}% of one core", flush=True)
finally:
    if app and app.poll() is None:
        os.killpg(app.pid, signal.SIGTERM)
        try:
            app.wait(4)
        except subprocess.TimeoutExpired:
            os.killpg(app.pid, signal.SIGKILL)
    if held:
        held.kill()
    sway.terminate()
    try:
        sway.wait(5)
    except subprocess.TimeoutExpired:
        sway.kill()
    shutil.rmtree(RT, ignore_errors=True)
    for line in open(work + "/app.log", errors="replace").read().splitlines()[:40]:
        print("LOG", line)
