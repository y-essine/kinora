"""See dev/connect.sh. Arguments: BINARY FIXTURES OUT DEVICE_MJS [KEEP]."""
import glob, json, os, re, shutil, signal, subprocess, sys, threading, time

BIN, FIXTURES, OUT, DEVICE = sys.argv[1:5]
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PLAYER = "kqconnect"
ACCOUNT = os.environ.get("KQ_CONNECT_ACCOUNT", "kd_test_1")
RT = f"/run/user/{os.getuid()}/kqc{os.getpid()}"  # Short: socket paths are limited.
W, H = 1280, 800
TICK = os.sysconf("SC_CLK_TCK")
checks = []


def check(name, ok, detail=""):
    checks.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + (f": {detail}" if detail != "" else ""), flush=True)
    return bool(ok)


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


def wait(condition, seconds, every=0.15):
    end = time.time() + seconds
    while time.time() < end:
        value = condition()
        if value:
            return value
        time.sleep(every)
    return None


def cpu(root, seconds):
    def ticks():
        total = 0
        for d in glob.glob("/proc/[0-9]*"):
            try:
                s = open(d + "/stat").read()
                f = s[s.rindex(")") + 2:].split()
                if int(d[6:]) == root or int(f[1]) == root:
                    total += int(f[11]) + int(f[12])
            except (OSError, ValueError):
                pass
        return total
    before, started = ticks(), time.time()
    time.sleep(seconds)
    return 100 * (ticks() - before) / TICK / (time.time() - started)


class Fake:
    """The backend's pretend device, typed to and read from."""

    def __init__(self, env, name, *more):
        self.lines = []
        self.proc = subprocess.Popen(["node", DEVICE, "--name", name, *more], env=env, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.proc.stdout:
            line = line.rstrip("\n")
            self.lines.append(line)
            # (A pairing code signs a device in: not for a log.)
            print("    fake| " + re.sub(r"pairing code \S+", "pairing code ******", re.sub(r"--pair \S+", "--pair ******", line)), flush=True)

    def say(self, line):
        self.mark = len(self.lines)
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()

    def saw(self, pattern, seconds=8, since=None):
        """The first line since the last `say` that matches."""
        start = self.mark if since is None else since
        return wait(lambda: next((m for m in (re.search(pattern, l) for l in self.lines[start:]) if m), None), seconds)

    def state(self):
        self.say("state")
        m = self.saw(r"\d (playing|paused|nothing loaded)(.*)$", 4)
        return (m.group(1) + m.group(2)) if m else ""

    def stop(self):
        if self.proc.poll() is None:
            try:
                self.say("quit")
                self.proc.wait(3)
            except Exception:
                os.killpg(self.proc.pid, signal.SIGKILL)


os.makedirs(OUT, exist_ok=True)
for old in glob.glob(OUT + "/*.png"):
    os.remove(old)
work = OUT + "/work"
shutil.rmtree(work, ignore_errors=True)
os.makedirs(work + "/home")
os.makedirs(RT, mode=0o700)
config = work + "/sway.cfg"
with open(config, "w") as f:
    f.write(f"output HEADLESS-1 resolution {W}x{H} position 0 0\ndefault_border none\nfocus_follows_mouse no\n")
base = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK")}
base.update(XDG_RUNTIME_DIR=RT, CC_PLACE="off", QT_QPA_PLATFORM="wayland", QT_FORCE_STDERR_LOGGING="1",
            QT_NO_XDG_DESKTOP_PORTAL="1", KQ_NO_AUDIO="1", KQ_LOCAL_TRACKS=FIXTURES, KQ_LIB_DEMO="anon", KQ_METERED="no",
            KQ_MPRIS_NAME="org.mpris.MediaPlayer2." + PLAYER, KQ_CACHE=work + "/cache", TMPDIR=work,
            XDG_CONFIG_HOME=work + "/config", XDG_DATA_HOME=work + "/data", XDG_STATE_HOME=work + "/state")
# The pretend device keeps its sign-in under its own home: nothing lands in ~/.config/kinora.
fake_env = {**os.environ, "HOME": work + "/home"}
sway = subprocess.Popen(["sway", "-c", config], env={**base, "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1"},
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
app = held = mouse = fake = None
try:
    display = wait(lambda: [os.path.basename(x) for x in glob.glob(RT + "/wayland-*") if not x.endswith(".lock")], 10)
    env = {**base, "WAYLAND_DISPLAY": display[0]}
    held = subprocess.Popen(["wtype", "-s", "3600000"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    mouse = subprocess.Popen([sys.executable, "-I", ROOT + "/dev/pointer.py", str(W), str(H)], env=env, stdin=subprocess.PIPE, text=True)

    def shot(name):
        path = f"{OUT}/{name}.png"
        subprocess.run(["grim", "-o", "HEADLESS-1", path], env=env, stderr=subprocess.DEVNULL)
        print("SHOT " + path, flush=True)

    def point(line):
        mouse.stdin.write(line + "\n")
        mouse.stdin.flush()
        time.sleep(0.15)

    def click(x, y):
        point(f"move {x} {y}")
        point("click")
        time.sleep(0.25)

    def key(name, *mods):
        args = ["wtype", "-s", "120"]
        for mod in mods:
            args += ["-M", mod]
        subprocess.run(args + ["-k", name], env=env, stderr=subprocess.DEVNULL)
        time.sleep(0.25)

    def typed(text):
        subprocess.run(["wtype", "-s", "120", "-d", "30", text], env=env, stderr=subprocess.DEVNULL)

    # ------------------------------------------------------------ the pretend phone
    fake = Fake(fake_env, "Fake phone", "--as", ACCOUNT, "--kind", "phone")
    if not check("the pretend phone has its test account", wait(lambda: any("devices:" in l for l in fake.lines), 20)):
        raise SystemExit("no pretend device: " + " / ".join(fake.lines[-3:]))

    # ------------------------------------------------------------ the app, signed out
    app = subprocess.Popen([BIN], env=env, stdout=open(OUT + "/app.log", "w"), stderr=subprocess.STDOUT, start_new_session=True)
    check("the app is up, with nothing playing", wait(lambda: pc("status") in ("Stopped", "Paused"), 20), pc("status"))
    time.sleep(1.5)
    key("comma", "ctrl")
    time.sleep(0.8)
    shot("01-settings-signed-out")

    # ------------------------------------------------------------ pairing, on the screen
    fake.say("pair")
    code = fake.saw(r"pairing code (\w{6}) ")
    check("the phone shows a pairing code", code)
    click(1035, 265)
    typed(code.group(1).lower())
    time.sleep(0.3)
    key("Return")
    account = work + "/config/kinora-qml/kinora-account.json"
    check("the code signs this computer in", wait(lambda: os.path.exists(account), 10))
    check("the tokens are for the user only", os.path.exists(account) and os.stat(account).st_mode & 0o777 == 0o600,
          oct(os.stat(account).st_mode & 0o777) if os.path.exists(account) else "no file")
    me = json.load(open(work + "/config/kinora-qml/connect-device.json"))["id"]
    there = fake.saw(r"\((desktop), kinora-desktop\)", 10, since=0)
    check("the phone sees this computer", there)
    time.sleep(1.2)
    shot("02-settings-signed-in")
    click(1247, 32)
    time.sleep(0.5)
    log = open(OUT + "/app.log", errors="replace").read()
    secrets = json.load(open(account))
    check("no token in the app's log", secrets["access"] not in log and secrets["refresh"] not in log)
    to = "to " + me[:8] + " "

    # ------------------------------------------------------------ the phone steers this computer
    fake.say(to + "load aaaaaaaaaaa Steady - Test Tones")
    check("load: acked", fake.saw(r"did it \(load", 15))
    check("load: it plays here", wait(lambda: pc("status") == "Playing", 20), pc("metadata", "title"))
    check("the phone sees it playing", wait(lambda: fake.saw(r"kinora-desktop\) playing ", 1, since=fake.mark), 12))
    time.sleep(2)
    fake.say(to + "pause")
    check("pause", fake.saw(r"did it \(pause") and wait(lambda: pc("status") == "Paused", 5))
    fake.say(to + "play")
    check("play", fake.saw(r"did it \(play") and wait(lambda: pc("status") == "Playing", 5))
    fake.say(to + "seek 40")
    check("seek", fake.saw(r"did it \(seek") and wait(lambda: 39 < num(pc("position")) < 46, 8), pc("position"))
    check("the phone sees the seek", wait(lambda: fake.saw(r"kinora-desktop\) playing .* at 0:4\d", 1, since=fake.mark), 8))
    fake.say(to + "volume 0.5")
    check("volume (the slider's half is an eighth of the amplitude)", fake.saw(r"did it \(volume") and wait(lambda: abs(num(pc("volume")) - 0.125) < 0.01, 5), pc("volume"))
    first = pc("metadata", "title")
    time.sleep(9)  # The next track gets ready on the other deck.
    fake.say(to + "next")
    check("next", fake.saw(r"did it \(next") and wait(lambda: pc("metadata", "title") not in ("", first), 30), pc("metadata", "title"))
    time.sleep(1)
    fake.say(to + "queue zzzzzzzzzzz Queued - From The Phone")
    check("queue", fake.saw(r"did it \(queue"))
    click(640, 400)  # (Anywhere quiet: the pointer leaves the settings corner.)
    time.sleep(0.5)
    shot("03-playing-here")
    print(f"COST playing here: {cpu(app.pid, 6):.1f}% of one core", flush=True)
    fake.say(to + "stop")
    check("stop: it pauses", fake.saw(r"did it \(stop") and wait(lambda: pc("status") == "Paused", 5))

    # ------------------------------------------------------------ this computer as the phone's remote
    here = pc("metadata", "title")
    fake.say("play fakesong001 Somewhere Else - The Pretenders")
    check("remote: MPRIS shows the phone's song", wait(lambda: pc("metadata", "title") == "Somewhere Else", 8), pc("metadata", "title"))
    check("remote: and its artist, playing", pc("metadata", "artist") == "The Pretenders" and pc("status") == "Playing", pc("status"))
    a = num(pc("position")); time.sleep(3); b = num(pc("position"))
    check("remote: its position moves on with the clock", 2.4 < b - a < 3.6, f"{b - a:.2f} s in 3 s")
    time.sleep(0.5)
    shot("04-library-remote")
    print(f"COST as a remote (library): {cpu(app.pid, 6):.1f}% of one core", flush=True)
    pc("pause")
    check("remote: the pause key reaches the phone", fake.saw(r"asks: pause => paused", 6, since=fake.mark))
    check("remote: MPRIS says paused", wait(lambda: pc("status") == "Paused", 4))
    pc("play")
    check("remote: play reaches the phone", fake.saw(r"asks: play => playing", 6, since=fake.mark) and wait(lambda: pc("status") == "Playing", 4))
    mark = len(fake.lines)
    pc("position", "100")
    check("remote: a seek reaches the phone", fake.saw(r"asks: seek .*at 1:4\d", 6, since=mark))
    check("remote: MPRIS follows", wait(lambda: 99 < num(pc("position")) < 108, 5), pc("position"))
    mark = len(fake.lines)
    pc("volume", "0.216")
    check("remote: the volume reaches the phone (as its slider: 60%)", fake.saw(r"asks: volume .*vol 60%", 6, since=mark))
    fake.say("queue fakesong002 Second One - The Pretenders")
    time.sleep(1)
    mark = len(fake.lines)
    pc("next")
    check("remote: next reaches the phone", fake.saw(r"asks: next => playing Second One", 6, since=mark))
    check("remote: MPRIS shows the next song", wait(lambda: pc("metadata", "title") == "Second One", 6), pc("metadata", "title"))
    key("Escape")  # To the player.
    time.sleep(0.8)
    key("space")
    check("remote: the player's own keys go there too (Space pauses the phone)", fake.saw(r"asks: pause => paused", 6, since=mark))
    key("space")
    time.sleep(0.8)
    shot("05-player-remote")
    print(f"COST as a remote (player): {cpu(app.pid, 6):.1f}% of one core", flush=True)

    # ------------------------------------------------------------ the devices panel, and moving the music
    click(708, 40)
    time.sleep(0.7)
    shot("06-devices-remote")
    mark = len(fake.lines)
    click(1084, 651)  # "This computer": play here.
    check("play here: this computer plays the phone's song", wait(lambda: fake.saw(r"kinora-desktop\) playing Second One", 1, since=mark), 25) and pc("status") == "Playing", pc("metadata", "title"))
    check("play here: the phone is told to stop", fake.saw(r"asks: stop => paused", 8, since=mark))
    time.sleep(2.5)
    shot("07-player-here-again")
    click(708, 40)
    time.sleep(0.7)
    shot("08-devices-here")
    mark = len(fake.lines)
    click(1084, 745)  # The phone: play there.
    moved = fake.saw(r"asks: load (.*) => playing", 10, since=mark)
    check("play there: the phone loads this computer's song", moved, moved.group(1)[:60] if moved else "")
    check("play there: this computer lets go and is its remote", wait(lambda: pc("status") == "Playing" and "at" != "", 6) and wait(lambda: fake.saw(r"kinora-desktop\) paused ", 1, since=mark), 8))
    time.sleep(1)
    shot("09-devices-moved")
    key("Escape")

    mark = len(fake.lines)
    fake.say("transfer " + me[:8])
    check("the phone's transfer: this computer loads", fake.saw(r"did it \(load", 15))
    check("the phone's transfer: it plays here", wait(lambda: fake.saw(r"kinora-desktop\) playing ", 1, since=mark), 20) and pc("status") == "Playing")
    time.sleep(2)
    mark = len(fake.lines)
    fake.say("take " + me[:8])
    check("the phone takes it back: this computer is told to stop", fake.saw(r"did it \(stop", 10))
    check("the phone takes it back: this computer shows the phone's song again", wait(lambda: fake.saw(r"kinora-desktop\) paused ", 1, since=mark), 8))

    # ------------------------------------------------------------ continue from a device that left
    fake.say("play fakesong003 Left Behind - The Pretenders")
    time.sleep(1.5)
    fake.say("seek 75")
    time.sleep(1.5)
    fake.stop()
    click(70, 40)  # Back to the library.
    time.sleep(0.6)
    offered = wait(lambda: pc("metadata", "title") != "Left Behind", 10)
    time.sleep(1.5)
    shot("10-continue-from")
    check("the phone left: this computer is itself again", offered, pc("metadata", "title"))
    click(300, 118)
    check("continue: the song goes on here", wait(lambda: pc("status") == "Playing", 25), pc("metadata", "title"))
    check("continue: from where it was", wait(lambda: 74 < num(pc("position")) < 95, 10), pc("position"))
    time.sleep(1)
    shot("11-continued")
    pc("pause")

    # ------------------------------------------------------------ signing out
    key("comma", "ctrl")
    time.sleep(0.8)
    click(946, 232)
    check("sign out: the tokens are gone", wait(lambda: not os.path.exists(account), 8))
    time.sleep(0.6)
    shot("12-signed-out")
    check("no crash", app.poll() is None)
    log = open(OUT + "/app.log", errors="replace").read()
    check("no token in the app's log, to the end", secrets["access"] not in log and secrets["refresh"] not in log)
finally:
    if fake:
        fake.stop()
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
    # The sign-ins made for this run (the app's and the pretend phone's).
    if "keep" not in sys.argv[5:]:
        shutil.rmtree(work, ignore_errors=True)
    kinora = os.path.expanduser("~/vps/bin/kinora")
    if os.path.exists(kinora) and re.fullmatch(r"kd_test_\w+", ACCOUNT):
        done = subprocess.run([kinora, "psql"], input=f"delete from users where name='{ACCOUNT}';\n", capture_output=True, text=True)
        print(f"the test account {ACCOUNT}: {done.stdout.strip() or done.stderr.strip()}", flush=True)
    else:
        print(f"delete the test account yourself: echo \"delete from users where name='{ACCOUNT}';\" | ~/vps/bin/kinora psql", flush=True)
print(f"RESULT {sum(checks)}/{len(checks)} checks passed")
sys.exit(0 if all(checks) else 1)
