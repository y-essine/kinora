"""See dev/e2e.sh. Arguments: BINARY SEED OUT_DIR ACCOUNT_COMMAND."""
import glob, os, shutil, signal, subprocess, sys, time

BIN, SEED, OUT, ACCOUNT = sys.argv[1:5]
NAME = "kqe2e"
RT = f"/run/user/{os.getuid()}/kqe{os.getpid()}"  # Short: socket paths are limited.
TICK = os.sysconf("SC_CLK_TCK")
checks = []


def check(name, ok, detail=""):
    checks.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + (f": {detail}" if detail != "" else ""), flush=True)


def pc(*args, timeout=5):
    try:
        r = subprocess.run(["playerctl", "-p", NAME, *args], capture_output=True, text=True, timeout=timeout)
        return r.stdout.strip() if r.returncode == 0 else ""
    except subprocess.TimeoutExpired:
        return ""


def num(text, fallback=-1.0):
    try:
        return float(text)
    except ValueError:
        return fallback


def wait(condition, seconds):
    end = time.time() + seconds
    while time.time() < end:
        value = condition()
        if value:
            return value
        time.sleep(0.2)
    return None


def tree(root):
    ps = {}
    for d in glob.glob("/proc/[0-9]*"):
        try:
            s = open(d + "/stat").read()
            f = s[s.rindex(")") + 2:].split()
            ps[int(d[6:])] = (int(f[1]), int(f[3]), int(f[11]) + int(f[12]))
        except (OSError, ValueError):
            pass
    keep = {p for p, v in ps.items() if p == root or v[1] == root}
    while True:
        new = {p for p, v in ps.items() if v[0] in keep} - keep
        if not new:
            return {p: ps[p][2] for p in keep}
        keep |= new


def pss(pids):
    total = 0
    for p in pids:
        try:
            for line in open(f"/proc/{p}/smaps_rollup"):
                if line.startswith("Pss:"):
                    total += int(line.split()[1])
                    break
        except OSError:
            pass
    return total / 1024


def cost(root, seconds):
    before, started = tree(root), time.time()
    time.sleep(seconds)
    after, took = tree(root), time.time() - started
    return 100 * sum(v - before.get(k, 0) for k, v in after.items()) / TICK / took, pss(after)


os.makedirs(OUT, exist_ok=True)
os.makedirs(RT, mode=0o700)
config = OUT + "/sway.cfg"
with open(config, "w") as f:
    f.write("output HEADLESS-1 resolution 1280x800 position 0 0\ndefault_border none\nfocus_follows_mouse no\n")
base = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK")}
base.update(XDG_RUNTIME_DIR=RT, CC_PLACE="off", QT_QPA_PLATFORM="wayland", QT_FORCE_STDERR_LOGGING="1",
            QT_NO_XDG_DESKTOP_PORTAL="1", KQ_NO_AUDIO="1", KQ_DJ_SEED=SEED,
            KQ_MPRIS_NAME="org.mpris.MediaPlayer2." + NAME, KQ_CACHE=OUT + "/cache", KQ_ACCOUNT_CMD=ACCOUNT,
            XDG_CONFIG_HOME=OUT + "/config", XDG_DATA_HOME=OUT + "/data")
sway = subprocess.Popen(["sway", "-c", config], env={**base, "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1"},
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
app = None
try:
    display = wait(lambda: [os.path.basename(x) for x in glob.glob(RT + "/wayland-*") if not x.endswith(".lock")], 10)
    env = {**base, "WAYLAND_DISPLAY": display[0]}
    shot = lambda name: subprocess.run(["grim", "-o", "HEADLESS-1", f"{OUT}/{name}.png"], env=env, stderr=subprocess.DEVNULL)
    title = lambda: pc("metadata", "title")
    other_than = lambda known: (lambda now: now if now and now != known else None)(title())
    app = subprocess.Popen([BIN], env=env, stdout=open(OUT + "/app.log", "w"), stderr=subprocess.STDOUT, start_new_session=True)

    started = time.time()
    check("the DJ starts playing a real track", wait(lambda: pc("status") == "Playing", 70), f"{time.time() - started:.1f} s")
    first = title()
    check("MPRIS shows its title", first, first)
    check("MPRIS shows artist and artwork", pc("metadata", "artist") and pc("metadata", "mpris:artUrl"), pc("metadata", "artist"))
    length = num(pc("metadata", "mpris:length"), 0) / 1e6
    check("MPRIS shows its length", length > 30, f"{length:.0f} s")
    a = num(pc("position")); time.sleep(2); b = num(pc("position"))
    check("position advances", 1.5 < b - a < 2.6, f"{b - a:.2f} s in 2 s")
    time.sleep(2)
    shot("playing")
    cpu, ram = cost(app.pid, 8)
    print(f"COST playing: {cpu:.1f}% of one core, {ram:.0f} MB")

    pc("pause")
    check("pause", wait(lambda: pc("status") == "Paused", 4))
    p1 = num(pc("position")); time.sleep(1); p2 = num(pc("position"))
    check("position holds while paused", abs(p2 - p1) < 0.05, f"{abs(p2 - p1):.3f} s")
    cpu, _ = cost(app.pid, 5)
    print(f"COST paused: {cpu:.1f}% of one core")
    pc("play")
    check("play", wait(lambda: pc("status") == "Playing", 4))

    volume = pc("volume")
    pc("volume", "0.05")
    check("volume set from MPRIS", wait(lambda: abs(num(pc("volume")) - 0.05) < 0.002, 3), pc("volume"))
    pc("volume", volume)

    pc("position", "40")
    check("seek from MPRIS", wait(lambda: 39.5 < num(pc("position")) < 44, 8), pc("position"))

    time.sleep(10)  # The next track gets ready on the other deck.
    pc("next")
    time.sleep(1.5)
    shot("mixing")
    cpu, ram = cost(app.pid, 2.5)
    print(f"COST crossfade: {cpu:.1f}% of one core, {ram:.0f} MB")
    second = wait(lambda: other_than(first), 25)
    check("Next crossfades to another track", second, second)
    check("it keeps playing after the fade", wait(lambda: pc("status") == "Playing", 12))
    time.sleep(7)
    check("the title stays stable", title() == second, title())

    length = num(pc("metadata", "mpris:length"), 0) / 1e6
    pc("position", f"{max(1, length - 32):.1f}")
    third = wait(lambda: other_than(second), 45)
    check("the next track mixes in by itself at the end", third, third)
    check("still playing", wait(lambda: pc("status") == "Playing", 12))
    time.sleep(3)
    shot("after")
    check("no crash", app.poll() is None)
    pc("pause")
    time.sleep(1)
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
    if not os.environ.get("KQ_E2E_KEEP_CACHE"):  # Set it for a warm second run.
        shutil.rmtree(OUT + "/cache", ignore_errors=True)
print(f"RESULT {sum(checks)}/{len(checks)} checks passed")
sys.exit(0 if all(checks) else 1)
