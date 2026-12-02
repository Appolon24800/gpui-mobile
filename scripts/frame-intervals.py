#!/usr/bin/env python3
"""Summarize frame intervals from the minimal example's `frame N I` logcat lines.

Feed it logcat output (any format whose message contains `frame <n> <ms>`),
for example:

    adb logcat -d -v threadtime -s gpui-minimal | python3 scripts/frame-intervals.py

The first rendered frame logs `frame 1 first +T ms since android_main` and is
reported separately. Intervals are milliseconds between successive renders of
the root view, so a steady 60 Hz run shows 16.67 and a dropped vsync 33.33.
`--start-frame` and `--end-frame` trim the run to the frames numbered in the
lines, bounds included.
"""

import argparse
import math
import re
from pathlib import Path
from statistics import mean, median

LINE = re.compile(r"frame (\d+) (first \+([\d.]+) ms|([\d.]+))")
NS = 1_000_000_000


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", nargs="*", type=Path, help="logcat files; stdin when none")
    parser.add_argument("--start-frame", type=int, help="first frame number to keep")
    parser.add_argument("--end-frame", type=int, help="last frame number to keep")
    parser.add_argument("--vsync-ms", type=float, default=1000 / 60,
                        help="display refresh interval for the miss count (default 60 Hz)")
    args = parser.parse_args()

    text = (
        "\n".join(path.read_text() for path in args.capture)
        if args.capture
        else __import__("sys").stdin.read()
    )
    first_ms = None
    intervals = {}
    frames = set()
    for match in LINE.finditer(text):
        number = int(match.group(1))
        if match.group(3) is not None:
            first_ms = float(match.group(3))
            frames.add(number)
            continue
        if number in intervals:
            continue
        frames.add(number)
        intervals[number] = float(match.group(4))

    keep = sorted(
        number for number in intervals
        if (args.start_frame is None or number >= args.start_frame)
        and (args.end_frame is None or number <= args.end_frame)
    )
    values = [intervals[number] for number in keep]
    missing = sum(1 for a, b in zip(keep, keep[1:]) if b != a + 1)
    print(f"Rendered frames: {len(frames)} (lines read from {len(frames) and 'the capture'})")
    if first_ms is not None:
        print(f"First frame since android_main (ms): {first_ms:.1f}")
    if not values:
        print("No intervals in range: the view rendered once or not at all")
        return
    values.sort()
    print(f"Intervals: {len(values)} (frames {keep[0]}..{keep[-1]}, {missing} gaps in numbering)")
    print(f"Mean interval (ms): {mean(values):.2f}")
    print(f"Median interval (ms): {median(values):.2f}")
    print(f"P95 interval (ms): {values[math.ceil(0.95 * len(values)) - 1]:.2f}")
    print(f"Longest interval (ms): {values[-1]:.2f}")
    late = [value for value in values if value > args.vsync_ms * 1.5]
    print(f"Intervals over 1.5 vsyncs ({args.vsync_ms * 1.5:.1f} ms): {len(late)}")
    if keep[-1] > keep[0]:
        span = sum(intervals[number] for number in keep)
        print(f"Mean frame rate over the run: {(len(values)) * 1000 / span:.2f} fps")


if __name__ == "__main__":
    main()
