"""CPU and RAM of the DJ screen, per thread, in a private headless compositor.

    dbus-run-session -- python3 -I dev/cost.py BINARY OUT_DIR SCENARIO [SECONDS]

SCENARIO: demo-play, demo-paused, demo-start (made-up data), or local (the real
engine on the synthetic tracks of dev/fixtures.sh; no network, no sound).
Measures with the window shown, then moved to another workspace (hidden), then
back, and saves a screenshot of each. Nothing here touches the user's desktop:
the compositor, the bus and the runtime directory are private.
"""
import collections, glob, json, os, shutil, signal, subprocess, sys, time

BIN, OUT, SCENARIO = sys.argv[1:4]
SECONDS = float(sys.argv[4]) if len(sys.argv) > 4 else 10
RT = f"/run/user/{os.getuid()}/kqc{os.getpid()}"
TICK = os.sysconf("SC_CLK_TCK")
NAME = "kqcost"


def threads(root):
    """pid -> {tid: (comm, ticks)} for the process tree under root."""
    ps = {}
    for d in glob.glob("/proc/[0-9]*"):
        try:
            s = open(d + "/stat").read()
            f = s[s.rindex(")") + 2:].split()
            ps[int(d[6:])] = int(f[1])
        except (OSError, ValueError):
            pass
    keep = {root}
    while True:
        new = {p for p, parent in ps.items() if parent in keep} - keep
        if not new:
            break
        keep |= new
    out = {}
    for p in keep:
        for t in glob.glob(f"/proc/{p}/task/[0-9]*"):
            try:
                s = open(t + "/stat").read()
                comm = s[s.index("(") + 1:s.rindex(")")]
                f = s[s.rindex(")") + 2:].split()
                out[(p, int(t.rsplit("/", 1)[1]))] = (comm, int(f[11]) + int(f[12]))
            except (OSError, ValueError):
                pass
    return out


def pss(root):
    total = 0
    for p in {k[0] for k in threads(root)}:
        try:
            for line in open(f"/proc/{p}/smaps_rollup"):
                if line.startswith("Pss:"):
                    total += int(line.split()[1])
                    break
        except OSError:
            pass
    return total / 1024


def measure(root, seconds):
    before, started = threads(root), time.time()
    time.sleep(seconds)
    after, took = threads(root), time.time() - started
    by = collections.Counter()
    for k, (comm, ticks) in after.items():
        by[comm] += ticks - before.get(k, (comm, 0))[1]
    scale = 100 / TICK / took
    total = sum(by.values()) * scale
    return total, {c: v * scale for c, v in by.most_common() if v * scale >= 0.05}, pss(root)


os.makedirs(OUT, exist_ok=True)
os.makedirs(RT, mode=0o700)
with open(OUT + "/sway.cfg", "w") as f:
    f.write("output HEADLESS-1 resolution 1280x800 position 0 0\ndefault_border none\nfocus_follows_mouse no\n")
base = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK")}
base.update(XDG_RUNTIME_DIR=RT, CC_PLACE="off", QT_QPA_PLATFORM="wayland", QT_FORCE_STDERR_LOGGING="1",
            QT_NO_XDG_DESKTOP_PORTAL="1", KQ_NO_AUDIO="1", KQ_MPRIS_NAME="org.mpris.MediaPlayer2." + NAME,
            KQ_CACHE=OUT + "/cache", XDG_CONFIG_HOME=OUT + "/config", XDG_DATA_HOME=OUT + "/data")
extra = {}
if SCENARIO.startswith("demo-"):
    extra["KQ_DJ_DEMO"] = SCENARIO[5:].replace("start", "idle")
    if extra["KQ_DJ_DEMO"] == "idle":
        extra["KQ_DJ_DEMO"] = ""  # unknown scene name: the start screen
elif SCENARIO == "local":
    extra["KQ_LOCAL_TRACKS"] = os.environ["KQ_TEST_FIXTURES"]
    extra["KQ_DJ_SEED"] = "aaaaaaaaaaa"
extra.update(json.loads(os.environ.get("KQ_EXTRA_ENV", "{}")))
sway = subprocess.Popen(["sway", "-c", OUT + "/sway.cfg"], env={**base, "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1"},
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
app = None
results = {}
try:
    end = time.time() + 10
    display = []
    while not display and time.time() < end:
        display = [os.path.basename(x) for x in glob.glob(RT + "/wayland-*") if not x.endswith(".lock")]
        time.sleep(0.1)
    env = {**base, **extra, "WAYLAND_DISPLAY": display[0]}
    sock = [x for x in glob.glob(RT + "/sway-ipc.*")][0]
    env["SWAYSOCK"] = sock
    msg = lambda *a: subprocess.run(["swaymsg", *a], env=env, capture_output=True, text=True).stdout
    shot = lambda name: subprocess.run(["grim", "-o", "HEADLESS-1", f"{OUT}/{name}.png"], env=env, stderr=subprocess.DEVNULL)
    app = subprocess.Popen([BIN], env={**env, "QSG_INFO": "1"}, stdout=open(OUT + "/app.log", "w"), stderr=subprocess.STDOUT, start_new_session=True)
    time.sleep(8 if SCENARIO == "local" else 5)
    if SCENARIO == "local":
        time.sleep(6)

    frames = lambda: open(OUT + "/app.log", errors="replace").read().count("frame rendered")

    def phase(name, seconds):
        f0 = frames()
        total, by, ram = measure(app.pid, seconds)
        fps = (frames() - f0) / seconds
        results[name] = {"cpu": round(total, 2), "fps": round(fps), "ram": round(ram), "threads": {k: round(v, 2) for k, v in by.items()}}
        top = ", ".join(f"{k} {v:.1f}" for k, v in list(by.items())[:9])
        print(f"{SCENARIO:11s} {name:8s} {total:5.1f}% {ram:5.0f} MB {fps:4.0f} fps  {top}", flush=True)

    phase("visible", SECONDS)
    shot("visible")
    if os.environ.get("KQ_ONLY") == "visible":
        raise SystemExit
    msg("workspace", "2")
    time.sleep(2)
    phase("hidden", SECONDS)
    msg("workspace", "1")
    time.sleep(2)
    phase("back", SECONDS)
    shot("back")
    if SCENARIO == "local":
        pc = lambda *a: subprocess.run(["playerctl", "-p", NAME, *a], env=env, capture_output=True, text=True, timeout=5).stdout.strip()
        print("status", pc("status"), "position", pc("position"))
        pc("pause")
        time.sleep(2)
        phase("paused", SECONDS)
        print("status", pc("status"))
        msg("workspace", "2")
        time.sleep(1)
        phase("pausedhid", SECONDS)
        msg("workspace", "1")
        pc("play")
        time.sleep(2)
        pos = []
        for _ in range(3):
            pos.append(pc("position"))
            time.sleep(2)
        print("position advances:", pos, pc("status"))
    print("alive:", app.poll() is None)
finally:
    if app and app.poll() is None:
        os.killpg(app.pid, signal.SIGTERM)
        try:
            app.wait(4)
        except subprocess.TimeoutExpired:
            os.killpg(app.pid, signal.SIGKILL)
    sway.terminate()
    try:
        sway.wait(5)
    except subprocess.TimeoutExpired:
        sway.kill()
    shutil.rmtree(RT, ignore_errors=True)
    shutil.rmtree(OUT + "/cache", ignore_errors=True)
json.dump(results, open(f"{OUT}/{SCENARIO}.json", "w"))
