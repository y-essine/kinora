"""See dev/mixes.sh. Arguments: BINARY FOLDER SINK."""
import glob, json, os, re, shutil, signal, subprocess, sys, time

BIN, FOLDER, SINK = sys.argv[1:4]
NAME = "kqmixes"
ENERGY = os.environ.get("KQ_ENERGY", "smooth")
OUT = FOLDER + "/" + os.environ.get("KQ_MIXES", "mixes")
RT = f"/run/user/{os.getuid()}/kqm{os.getpid()}"
REAL_RT = f"/run/user/{os.getuid()}"
ids = [line.strip()[:11] for line in open(FOLDER + "/order.txt") if line.strip()]


def pc(*args):
    r = subprocess.run(["playerctl", "-p", NAME, *args], capture_output=True, text=True, timeout=5)
    return r.stdout.strip() if r.returncode == 0 else ""


def wait(condition, seconds):
    end = time.time() + seconds
    while time.time() < end:
        if condition():
            return True
        time.sleep(0.1)
    return False


shutil.rmtree(OUT, ignore_errors=True)
os.makedirs(OUT + "/config/kinora-qml")
os.makedirs(RT, mode=0o700)
json.dump({"volume": 0.8, "match_beats": True, "start_on_beat": True, "fade_bars": 8, "energy": ENERGY},
          open(OUT + "/config/kinora-qml/settings.json", "w"))
config = OUT + "/sway.cfg"
open(config, "w").write("output HEADLESS-1 resolution 1280x800 position 0 0\n")
base = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK", "KQ_NO_AUDIO")}
base.update(XDG_RUNTIME_DIR=RT, PIPEWIRE_RUNTIME_DIR=REAL_RT, PULSE_RUNTIME_PATH=REAL_RT + "/pulse", CC_PLACE="off",
            QT_QPA_PLATFORM="wayland", QT_NO_XDG_DESKTOP_PORTAL="1", KQ_LOCAL_TRACKS=FOLDER,
            KQ_AUDIO_DEVICE="pipewire/" + SINK, KQ_DJ_SEED=ids[0], KQ_TIMING="1",
            KQ_MPRIS_NAME="org.mpris.MediaPlayer2." + NAME, KQ_CACHE=OUT + "/cache",
            XDG_CONFIG_HOME=OUT + "/config", XDG_DATA_HOME=OUT + "/data",
            XDG_STATE_HOME=OUT + "/state")
sway = subprocess.Popen(["sway", "-c", config], env={**base, "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1"},
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
app = record = None
summary = []
try:
    wait(lambda: glob.glob(RT + "/wayland-*"), 10)
    display = [os.path.basename(x) for x in glob.glob(RT + "/wayland-*") if not x.endswith(".lock")][0]
    app = subprocess.Popen([BIN], env={**base, "WAYLAND_DISPLAY": display}, stdout=open(OUT + "/app.log", "w"),
                           stderr=subprocess.STDOUT, start_new_session=True)
    if not wait(lambda: pc("status") == "Playing", 30):
        sys.exit("the DJ did not start")
    for index, (a, b) in enumerate(zip(ids, ids[1:]), 1):
        if not wait(lambda: pc("metadata", "title") == a and pc("status") == "Playing", 120):
            summary.append(f"{index:02} {a} -> {b}: {a} never played")
            break
        time.sleep(6)  # Both tracks read in full meanwhile (bars, phrases, drops).
        length = float(pc("metadata", "mpris:length") or 0) / 1e6
        jump = max(0.0, length - 75.0)
        wav = f"{OUT}/{index:02}-{a}-to-{b}.wav"
        record = subprocess.Popen(["parecord", "-d", SINK + ".monitor", "--file-format=wav", "--channels=2", "--rate=48000", wav],
                                  env={**os.environ}, start_new_session=True)
        pc("position", f"{jump:.1f}")
        began = time.time()
        clock = time.strftime("%H:%M:%S", time.localtime(began)) + f".{int(began % 1 * 1000):03}"
        took = wait(lambda: pc("metadata", "title") == b, 90)
        time.sleep(14 if took else 0)
        os.killpg(record.pid, signal.SIGINT)
        record.wait(5)
        record = None
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", wav, "-c:a", "libopus", "-b:a", "128k", wav[:-4] + ".opus"])
        os.remove(wav)
        summary.append(f"{index:02} {a} -> {b}: recorded from {clock}, jumped to {jump:.0f} s of {length:.0f}; "
                       + (f"{b} took over {time.time() - began - 14:.0f} s into the file" if took else "no mix within 90 s"))
        print(summary[-1], flush=True)
finally:
    for proc in (record, app):
        if proc and proc.poll() is None:
            os.killpg(proc.pid, signal.SIGINT if proc is record else signal.SIGTERM)
            try:
                proc.wait(4)
            except subprocess.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
    sway.terminate()
    shutil.rmtree(RT, ignore_errors=True)
log = open(OUT + "/app.log").read() if os.path.exists(OUT + "/app.log") else ""
plans = [line for line in log.splitlines() if re.search(r"KQ_TIMING \S+ (mix|audible) ", line)]
open(OUT + "/summary.txt", "w").write("\n".join(summary + ["", "The engine's own notes:"] + plans) + "\n")
print("\n".join(plans))
