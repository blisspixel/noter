"""Compare full and incremental Noter output over real PTYs on Unix."""

import argparse
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile

from check_tui_pty import (
    FRAME_END,
    next_frame,
    pty,
    set_window_size,
    terminal_environment,
)

HIDE = b"\x1b[?25l"
HOME = b"\x1b[H"
POSITION = re.compile(rb"\x1b\[(\d+);(\d+)H")


def replay(data: bytes, screen: list[bytes]) -> tuple[tuple[bytes, ...], bytes]:
    """Replay whole-row writes, preserving every byte of styling and text."""

    if not data.endswith(FRAME_END):
        raise ValueError("Missing visible cursor")
    data = data.removesuffix(FRAME_END)
    if FRAME_END in data:
        raise ValueError("Multiple frames received for one step")
    start = data.rindex(HIDE)
    body = data[start + len(HIDE) :]
    cursor = body[body.rindex(b"\x1b[") :]
    if not POSITION.fullmatch(cursor):
        raise ValueError("Missing cursor position")
    body = body.removesuffix(cursor)
    if body.startswith(HOME):
        lines = body.removeprefix(HOME).split(b"\r\n")
        if len(lines) != len(screen):
            raise ValueError("Wrong row count")
        screen[:] = lines
    else:
        writes = list(POSITION.finditer(body))
        if body and (not writes or writes[0].start() != 0):
            raise ValueError("Expected absolute row placement")
        for index, match in enumerate(writes):
            row, col = map(int, match.groups())
            if col != 1 or not 1 <= row <= len(screen):
                raise ValueError("Invalid row placement")
            end = writes[index + 1].start() if index + 1 < len(writes) else len(body)
            screen[row - 1] = body[match.end() : end]
    return tuple(screen), cursor


def capture(binary: Path, cols: int, rows: int):
    with tempfile.TemporaryDirectory() as state:
        document = Path(state, "typing.txt")
        document.write_text(
            "".join(f"test row {n}\n" for n in range(200)), encoding="utf-8"
        )
        master, slave = pty.openpty()
        set_window_size(slave, cols, rows)
        screen = [b""] * rows
        process = subprocess.Popen(
            [binary, "--tui", document],
            stdin=slave,
            stdout=slave,
            stderr=slave,
            env=terminal_environment(state),
        )
        result = []
        try:
            for name, key, count in [
                ("start", b"", 1),
                ("type", b"a", 40),
                ("move", b"\x1b[B", rows - 5),
                ("scroll", b"\x1b[B", 20),
            ]:
                for _ in range(count):
                    if key:
                        os.write(master, key)
                    data = next_frame(master)
                    result.append((name, len(data), replay(data, screen)))
        finally:
            if process.poll() is None:
                process.terminate()
            process.wait(timeout=10)
            os.close(master)
            os.close(slave)
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    if pty is None:
        parser.error("This measurement requires Unix PTYs")
    for cols, rows in [(80, 24), (200, 60)]:
        old = capture(args.reference.resolve(), cols, rows)
        new = capture(args.candidate.resolve(), cols, rows)
        for i, (a, b) in enumerate(zip(old, new, strict=True)):
            if a[2] != b[2]:
                raise ValueError(f"{cols}x{rows} screen or cursor differs at frame {i}")
        for name in ["type", "move", "scroll"]:
            before, after = (
                [size for action, size, _ in run if action == name]
                for run in (old, new)
            )
            print(
                f"{cols}x{rows} {name} median bytes {median(before)} -> {median(after)}, total {sum(before)} -> {sum(after)}"
            )


if __name__ == "__main__":
    main()
