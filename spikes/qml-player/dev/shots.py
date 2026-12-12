"""Pictures of the app on made-up data, in a headless compositor on a private
D-Bus: no window on the desktop, no sound, no network.

    dbus-run-session -- python3 -I dev/shots.py BINARY OUT_DIR NAME WIDTHxHEIGHT [KEY=VALUE ...] [-- STEP ...]

KEY=VALUE pairs go into the app's environment (KQ_DJ_DEMO, KQ_LIB_DEMO, ...).
Steps run in order after the window is up: `wait:SECONDS`, `shot[:SUFFIX]`,
`move:X,Y`, `click:X,Y`, `type:TEXT`, `typefile:PATH`, `key:NAME`, `scroll:X,Y,CLICKS`. Without
steps: wait 2.5 s, then one picture.
"""
import glob, os, shutil, signal, subprocess, sys, time

BIN, OUT, NAME, SIZE = sys.argv[1:5]
rest = sys.argv[5:]
split = rest.index("--") if "--" in rest else len(rest)
extra = dict(pair.split("=", 1) for pair in rest[:split])
steps = rest[split + 1:] or ["wait:2.5", "shot"]
RT = f"/run/user/{os.getuid()}/kqs{os.getpid()}"  # Short: socket paths are limited.
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

os.makedirs(OUT, exist_ok=True)
os.makedirs(RT, mode=0o700)
work = f"{ROOT}/target/dev/shots-work"
os.makedirs(work + "/tmp", exist_ok=True)
config = f"{work}/sway-{os.getpid()}.cfg"
with open(config, "w") as f:
    f.write(f"output HEADLESS-1 resolution {SIZE} position 0 0\ndefault_border none\nfocus_follows_mouse no\n")
base = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK")}
base.update(XDG_RUNTIME_DIR=RT, CC_PLACE="off", QT_QPA_PLATFORM="wayland", QT_FORCE_STDERR_LOGGING="1",
            QT_NO_XDG_DESKTOP_PORTAL="1", KQ_NO_AUDIO="1", KQ_DJ_DEMO="", KQ_MPRIS_NAME="org.mpris.MediaPlayer2.kqshots",
            KQ_CACHE=work + "/cache", TMPDIR=work + "/tmp", XDG_CONFIG_HOME=work + "/config", XDG_DATA_HOME=work + "/data")
base.update(extra)
if base.pop("KQ_REAL", "") == "1":
    # The real library (YouTube), still silent: for a last look, sparingly.
    del base["KQ_DJ_DEMO"]
sway = subprocess.Popen(["sway", "-c", config], env={**base, "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1"},
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
app = held = mouse = None
try:
    display = None
    for _ in range(50):
        found = [os.path.basename(x) for x in glob.glob(RT + "/wayland-*") if not x.endswith(".lock")]
        if found:
            display = found[0]
            break
        time.sleep(0.2)
    env = {**base, "WAYLAND_DISPLAY": display}
    sock = glob.glob(RT + "/sway-ipc.*.sock")
    if sock:
        env["SWAYSOCK"] = sock[0]
    # A keyboard that stays plugged in, so the seat has one before the app
    # asks; `type` and `key` then reach the window from their first letter.
    held = subprocess.Popen(["wtype", "-s", "3600000"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    width, height = SIZE.split("x")
    mouse = subprocess.Popen([sys.executable, "-I", ROOT + "/dev/pointer.py", width, height], env=env, stdin=subprocess.PIPE, text=True)

    def point(line):
        mouse.stdin.write(line + "\n")
        mouse.stdin.flush()
        time.sleep(0.12)

    app = subprocess.Popen([BIN], env=env, stdout=open(f"{OUT}/{NAME}.log", "w"), stderr=subprocess.STDOUT, start_new_session=True)
    time.sleep(1.2)
    for step in steps:
        what, _, arg = step.partition(":")
        if what == "wait":
            time.sleep(float(arg))
        elif what == "shot":
            path = f"{OUT}/{NAME}{'-' + arg if arg else ''}.png"
            subprocess.run(["grim", "-o", "HEADLESS-1", path], env=env, stderr=subprocess.DEVNULL)
            print(path)
        elif what in ("move", "click"):
            x, y = arg.split(",")
            point(f"move {x} {y}")
            if what == "click":
                point("click")
        elif what == "scroll":
            x, y, clicks = arg.split(",")
            point(f"move {x} {y}")
            point(f"scroll {clicks}")
        elif what == "type":
            subprocess.run(["wtype", "-s", "120", "-d", "25", arg], env=env)
        elif what == "typefile":
            # (What a file holds at that moment: a code that only exists once the app asked for it.)
            with open(arg) as f:
                subprocess.run(["wtype", "-s", "120", "-d", "25", f.read().strip()], env=env)
        elif what == "key":
            subprocess.run(["wtype", "-s", "120", "-k", arg], env=env)
    if app.poll() is not None:
        print("the app ended early", file=sys.stderr)
finally:
    for helper in (held, mouse):
        if helper:
            helper.kill()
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
    try:
        os.remove(config)
    except OSError:
        pass
