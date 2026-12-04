#!/usr/bin/env python3
"""How smooth each rendered transition is, by its loudness (EBU R128 momentary).

    python3 -I dev/loudness.py FOLDER

FOLDER is what dev/mixes.sh wrote: NN-A-to-B.opus files, a summary.txt and
the app's own dev log (state/kinora-spike/dev.log). Each transition is timed
from when the incoming track is first heard (its "audible" line, plus its
unheard preroll, against the time the recording began); without the log, from
when it took over (the end of the mix, a rougher anchor). For each: the
outgoing level in the 10 s before, the deepest dip (a hole) and the biggest
rise over any 2 s (a slam), up to 30 s on. Rule zero (PLAN.md) wants dips within ~4-6 dB of the
level before, and rises under ~6 dB in 2 s (more only when the incoming drop
is that much louder than the outgoing outro).

Needs ffmpeg. Runs a few seconds a file.
"""

import re
import subprocess
import sys
from pathlib import Path


def momentary(path):
    """(seconds, LUFS) every 100 ms, from ffmpeg's ebur128 filter."""
    out = subprocess.run(
        ["ffmpeg", "-hide_banner", "-nostats", "-i", str(path), "-af", "ebur128=metadata=1,ametadata=print:key=lavfi.r128.M", "-f", "null", "-"],
        capture_output=True,
        text=True,
    ).stderr
    points, at = [], None
    for line in out.splitlines():
        found = re.search(r"pts_time:([\d.]+)", line)
        if found:
            at = float(found.group(1))
            continue
        found = re.search(r"lavfi\.r128\.M=(-?[\d.]+|-inf)", line)
        if found and at is not None and found.group(1) != "-inf":
            points.append((at, float(found.group(1))))
    return points


def score(points, took):
    before = sorted(m for t, m in points if took - 10 <= t < took)
    level = before[len(before) // 2] if before else float("nan")
    window = [(t, m) for t, m in points if took - 1 <= t <= took + 30]
    if not window:
        return None
    dip = min(window, key=lambda p: p[1])
    rise = (0.0, 0.0, 0.0, 0.0)
    for t, m in window:
        low = min(mm for tt, mm in points if t - 2 <= tt <= t)
        if m - low > rise[0]:
            rise = (m - low, t, low, m)
    return level, dip, rise


def seconds(clock):
    hours, minutes, rest = clock.split(":")
    return int(hours) * 3600 + int(minutes) * 60 + float(rest)


def main():
    folder = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    summary = (folder / "summary.txt").read_text() if (folder / "summary.txt").exists() else ""
    log = folder / "state" / "kinora-spike" / "dev.log"
    log = log.read_text() if log.exists() else ""
    took = {}
    for line in summary.splitlines():
        found = re.match(r"(\d+) (\S+) -> (\S+): (?:recorded from ([\d:.]+), )?.*took over (\d+(?:\.\d+)?) s into the file", line)
        if not found:
            continue
        number, _, incoming, began, over = found.groups()
        took[number] = float(over)
        heard = re.search(rf"^([\d:.]+) mix {re.escape(incoming)} audible .*?([\d.]+) s unheard first", log, re.M)
        if began and heard:
            took[number] = seconds(heard.group(1)) - seconds(began) + float(heard.group(2))
    print(f"{'transition':40} {'before':>7} {'dip':>13} {'2 s rise':>22}   (times from the incoming track first heard)")
    for path in sorted(folder.glob("*.opus")):
        number = path.name.split("-")[0]
        if number not in took:
            continue
        scored = score(momentary(path), took[number])
        if not scored:
            continue
        level, dip, rise = scored
        flags = []
        if dip[1] < level - 6:
            flags.append("HOLE")
        if rise[0] > 8:
            flags.append("SLAM")
        print(
            f"{path.stem[:40]:40} {level:7.1f} {dip[1]:6.1f} at {dip[0] - took[number]:+5.1f}"
            f" {rise[0]:5.1f} dB at {rise[1] - took[number]:+5.1f} ({rise[2]:.0f}->{rise[3]:.0f}) {' '.join(flags)}"
        )


if __name__ == "__main__":
    main()
