"""Measures how tightly a real mix holds two tracks' beats and bars together,
silently. See dev/phase.sh. Arguments: BINARY OUT_DIR SINK.

Two click tracks (dev/phase.sh makes them): A ticks at 1 kHz at 120 BPM, B at
3.5 kHz at 124 BPM, bar starts louder. The app plays them through a null sink
that is recorded; the clicks of each track are found in their own band and
B's are compared with A's while both play."""
import glob, json, os, shutil, signal, subprocess, sys, time

import numpy as np
import scipy.signal as ss
import soundfile as sf

BIN, OUT, SINK = sys.argv[1:4]
NAME = "kqphase"
RT = f"/run/user/{os.getuid()}/kqp{os.getpid()}"
REAL_RT = f"/run/user/{os.getuid()}"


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


os.makedirs(RT, mode=0o700)
os.makedirs(OUT + "/config/kinora-qml", exist_ok=True)
json.dump({"volume": 0.8, "crossfade": 6.0, "match_beats": True, "start_on_beat": False, **({"fade_bars": int(os.environ["KQ_PHASE_FADE_BARS"])} if os.environ.get("KQ_PHASE_FADE_BARS") else {})},
          open(OUT + "/config/kinora-qml/settings.json", "w"))
shutil.rmtree(OUT + "/cache", ignore_errors=True)
config = OUT + "/sway.cfg"
open(config, "w").write("output HEADLESS-1 resolution 1280x800 position 0 0\n")
base = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK", "KQ_NO_AUDIO")}
base.update(XDG_RUNTIME_DIR=RT, PIPEWIRE_RUNTIME_DIR=REAL_RT, PULSE_RUNTIME_PATH=REAL_RT + "/pulse", CC_PLACE="off",
            QT_QPA_PLATFORM="wayland", QT_NO_XDG_DESKTOP_PORTAL="1", KQ_LOCAL_TRACKS=OUT + "/tracks",
            KQ_AUDIO_DEVICE="pipewire/" + SINK, KQ_DJ_SEED="aaaaaaaaaaa", KQ_TIMING="1",
            KQ_MPRIS_NAME="org.mpris.MediaPlayer2." + NAME, KQ_CACHE=OUT + "/cache",
            XDG_CONFIG_HOME=OUT + "/config", XDG_DATA_HOME=OUT + "/data")
sway = subprocess.Popen(["sway", "-c", config], env={**base, "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1"},
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
record = app = None
wav = OUT + "/mix.wav"
try:
    wait(lambda: glob.glob(RT + "/wayland-*"), 10)
    display = [os.path.basename(x) for x in glob.glob(RT + "/wayland-*") if not x.endswith(".lock")][0]
    record = subprocess.Popen(["parecord", "-d", SINK + ".monitor", "--file-format=wav", "--channels=1", "--rate=48000", wav],
                              env={**os.environ}, start_new_session=True)
    app = subprocess.Popen([BIN], env={**base, "WAYLAND_DISPLAY": display}, stdout=open(OUT + "/app.log", "w"),
                           stderr=subprocess.STDOUT, start_new_session=True)
    if not wait(lambda: pc("status") == "Playing", 30):
        sys.exit("the DJ did not start")
    time.sleep(12)  # The whole of B is read meanwhile (bars, phrases).
    pc("position", "72")
    started = time.time()
    if not wait(lambda: pc("metadata", "title").startswith("Late"), 40):
        print("no mix to B")
    time.sleep(10)
    print(f"mixed {time.time() - started:.1f} s after the seek")
finally:
    for proc in (app, record):
        if proc and proc.poll() is None:
            os.killpg(proc.pid, signal.SIGINT if proc is record else signal.SIGTERM)
            try:
                proc.wait(4)
            except subprocess.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
    sway.terminate()
    shutil.rmtree(RT, ignore_errors=True)

y, sr = sf.read(wav)
y = y.mean(1) if y.ndim > 1 else y


def clicks(centre):
    band = ss.sosfiltfilt(ss.butter(4, [centre * 0.8, centre * 1.25], "bandpass", fs=sr, output="sos"), y)
    env = np.abs(ss.hilbert(band))
    env = ss.sosfiltfilt(ss.butter(2, 400, "lowpass", fs=sr, output="sos"), env)
    peaks, props = ss.find_peaks(env, height=env.max() * 0.03, distance=int(0.3 * sr))
    # Onset: where the envelope first reaches half its peak, before the peak.
    onsets = []
    for p in peaks:
        start = p
        while start > 0 and env[start] > env[p] * 0.5:
            start -= 1
        onsets.append(start / sr)
    return np.array(onsets), env[peaks]


a, a_level = clicks(1000)
b, b_level = clicks(3500)
both = [(t, lv) for t, lv in zip(b, b_level) if a.size and np.min(np.abs(a - t)) < 0.25]
if not both:
    sys.exit("no stretch where both play")
offsets = np.array([t - a[np.argmin(np.abs(a - t))] for t, _ in both]) * 1000
print(f"B clicks heard with A: {len(both)} (of {len(b)} B, {len(a)} A)")
print(f"beat offset B-A ms: median {np.median(offsets):+.1f}, mean |off| {np.mean(np.abs(offsets)):.1f}, "
      f"worst {offsets[np.argmax(np.abs(offsets))]:+.1f}, first five {np.round(offsets[:5], 1).tolist()}")
# Over time (seconds from the first shared click): offset and whether each
# click is a bar start (louder than its neighbours) in A and in B.
def bar_starts(times, levels):
    out = set()
    for k in range(len(times)):
        near = [levels[j] for j in (k - 1, k + 1, k + 2, k - 2) if 0 <= j < len(times)]
        if near and levels[k] > 1.35 * np.median(near):
            out.add(k)
    return out
a_bars = {round(a[k], 2) for k in bar_starts(a, a_level)}
t0 = both[0][0]
b_times = np.array([t for t, _ in both])
b_idx = [int(np.argmin(np.abs(b - t))) for t in b_times]
b_bar = bar_starts(b, b_level)
rows, on, bars_b = [], 0, 0
for t, off, k in zip(b_times, offsets, b_idx):
    is_b_bar = k in b_bar
    is_a_bar = any(abs(t - x) < 0.06 for x in a_bars)
    bars_b += is_b_bar
    on += is_b_bar and is_a_bar
    rows.append(f"{t - t0:5.2f}s {off:+6.1f}ms{' B-bar' if is_b_bar else ''}{' A-bar' if is_a_bar else ''}")
print("\n".join(rows))
print(f"B bar starts during the mix: {bars_b}, on A's bar starts: {on}")
