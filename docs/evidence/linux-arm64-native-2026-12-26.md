# Linux ARM64 recovery and Wayland checks, 2026-12-26

Source commit `b304e1a3f676d6aef097b7a7387ab459c154c1f6`, tree
`118eef3e15e63ebb4537b2d395fa2ee8ef36f4b2`. This was a locked source build
of beta.2.6 with screenshot QA enabled. There is no Linux ARM64 release
archive in this candidate. The host ran Linux 7.3.8-26-omarchy on aarch64,
with Rust 1.101.0, local persistent Btrfs, uid 1000 and strace 7.3.
The fixtures used a private directory in a separate checkout.

```sh
umask 077
mkdir -p .agent
export TMPDIR="$PWD/.agent" CARGO_TARGET_DIR="$PWD/.agent/target"
cargo build --release --locked --features screenshot-qa -j 5
sha256sum .agent/target/release/noter
python3 -B scripts/generate_m5_corpus.py --scale full --output .agent/corpus
sha256sum .agent/corpus/prose-51200kib.txt
```

The binary SHA-256 was
`3bdf4401c15d928728cc61bf834784426831464e0277d71f20f47fec72bb27ac`.
Keep raw traces private. They can contain local paths and display data.
The replay below expects a local copy of strace at `.agent/strace`.

## Live recovery redirection on Btrfs (#50)

**Passed.** A static link control completed the existing hangup and restore
test. After another session drew its first frame, the fixture replaced
the link used by both XDG_DATA_HOME and HOME with a link to a second
writable directory. The process exited 0 on PTY hangup. Its original
records directory retained device 56, inode 5724020 and mode 0700. One
190-byte record remained there with mode 0600. A fresh launch against
the original directory offered recovery. Save As produced the exact
35-byte draft, SHA-256
`c93f2c4cb4b6facccaefe107eca796cfbdf9fc20ce777dc2b458aac786fb8fcf`.

The replacement directory (device 56, inode 5723985, mode 0700) still
contained only its 16-byte control (inode 5724067, mode 0600, SHA-256
`23ff50c0c83c7077e9e419f5c2f4b2fad51c2356ec4d9a820379fdb8173ce1fb`).
Only the Python driver referenced the resolved replacement path in the
per-process file traces. The first two harness attempts checked the
new file too early and then waited for the wrong save message. Both
files subsequently matched the draft hash. The final run waited for
the Linux sync receipt before reading.

This tests one post-binding redirection on owner-controlled local storage.
It leaves other swap points, changes of identity, power loss, synchronized
and remote storage open.

Save the following as `.agent/rebind.py` and run from the checkout root.

```sh
PYTHONPATH=scripts .agent/strace -ff -yy -e trace=%file -o .agent/final.trace python3 -Bu .agent/rebind.py
```

```python
import hashlib, os, pty, subprocess, tempfile
from pathlib import Path
import check_tui_pty as p

root = Path(tempfile.mkdtemp()).resolve()
binary = str(Path(".agent/target/release/noter").resolve())
a, b, link = [root / n for n in ("a", "b", "link")]
for folder in (a, b):
    folder.mkdir(mode=0o700)
link.symlink_to(a)
p.check_hangup_recovery(binary, str(link))
print("static control passed")
sentinel = b / "sentinel"
sentinel.write_bytes(b"writable control")
assert sentinel.read_bytes() == b"writable control"

def facts(path):
    s = path.stat()
    return s.st_dev, s.st_ino, oct(s.st_mode & 0o777), s.st_size, hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None

def inventory():
    return {str(x.relative_to(b)): facts(x) for x in [b, *b.rglob("*")]}

def launch(state):
    master, slave = pty.openpty()
    p.set_window_size(slave, 120, 24)
    proc = subprocess.Popen([binary, "--tui"], cwd=root, stdin=slave,
        stdout=slave, stderr=slave, env=p.terminal_environment(str(state)),
        start_new_session=True)
    os.close(slave)
    return master, proc

before = inventory()
print(root, before)
draft = b"An unsaved draft after redirection."
m, child = launch(link)
frame = p.next_frame(m)
assert p.FRAME_END in frame and b"Recovery is off" not in frame
records = a / "noter/recovery/records"
original = facts(records)
(root / "new").symlink_to(b)
os.replace(root / "new", link)
assert link.samefile(b) and not link.samefile(a)
os.write(m, draft)
assert draft in p.read_until(m, draft)
os.close(m)
print("hangup", child.wait(timeout=10))
print("records", original, facts(records), [(x.name, facts(x)) for x in records.iterdir()])
assert facts(records)[:3] == original[:3]
print("after", inventory())
assert before == inventory()
m, child = launch(a)
offer = b"(r)estore, (d)iscard, (l)ater. Unsaved text from Untitled"
assert offer in p.read_until(m, offer)
os.write(m, b"r")
assert draft in p.read_until(m, draft)
os.write(m, b"\x0f")
assert b"Save As:" in p.read_until(m, b"Save As:")
os.write(m, b"restored.txt\r")
assert b"synced to disk" in p.read_until(m, b"synced to disk")
p.wait_for_document(m, root / "restored.txt", draft.decode())
os.write(m, b"\x18")
p.read_until(m, b"\x1b[?1049l")
assert child.wait(timeout=10) == 0
os.close(m)
assert (root / "restored.txt").read_bytes() == draft and before == inventory()
print("PASS", facts(root / "restored.txt"))
```

## Headless Wayland startup and size refusal (#51, #53)

**Passed at both scales.** Sway 1.12 reported a single 1920×1080 headless
output with logical sizes 1920×1080 at 100% and 1280×720 at 150%.
XWayland was disabled. Both fixed-size 1200×760 QA captures showed
the English Markdown demo through its last paragraph. Each startup
trace recorded two AF_UNIX sockets. The private Wayland connection
succeeded, and the private session bus connection returned ENOENT.
Neither startup opened an Internet socket.

Separate ordinary GUI launches showed an empty Untitled editor and
a legible rejection of 52,428,800 UTF-8 bytes with the 8 MiB limit.
The message wrapped onto two lines at 150%. The M5 prose SHA-256
was `34e72c44e1b7950316145ed13f7a0e80f2d2539e2d45d4811692775595c79ddf`
before and after both launches. The driver terminated the disposable
GUI processes after capturing the output. The network traces cover the
demo only. These checks leave real desktop services, hardware presentation,
interactive editing, IME, accessibility and the full RC matrix open.

| Capture | SHA-256 |
| --- | --- |
| Demo 100% | `7d33a36ec64caee6373ed78e1888e8bac5779331d6f1155364a6114fa41cdac1` |
| Demo 150% | `0a0e7f3d4ba221197a229e01391e54300ba1a1d1b326f1bd68f8909efa04b3f8` |
| Refusal 100% | `59a6b1268fdeb0cf429b0933c65e042ccc262432e350e57ebb887ff14233b52c` |
| Refusal 150% | `c2b55f80a1dd7a268d17804430acfeb0ab5116970e24ac7bb2135f408e20ab62` |

Save the following as `.agent/way` and launch with
`env -i PATH=/usr/bin:/bin LANG=C.UTF-8 bash .agent/way run`.
The empty environment and private socket checks isolate the compositor.
Inspect the PNGs, output JSON and socket families in the new scratch
directory printed by the script. The traces and screenshots remained
local under `.agent/w.N0GS`. The final recovery log and file traces
remained under `.agent/final.log` and `.agent/final.trace.*`.

```bash
set -euo pipefail
umask 077
d=$(mktemp -d "$PWD/.agent/w.XXXX")
echo "$d"
export HOME=$d/h XDG_DATA_HOME=$d/h/data XDG_RUNTIME_DIR=$d/r TMPDIR=$d
mkdir "$HOME" "$XDG_RUNTIME_DIR"
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_RENDERER=pixman LIBGL_ALWAYS_SOFTWARE=1
printf 'output * mode 1920x1080\nxwayland disable\n' > "$d/config"
sway -c "$d/config" >"$d/sway.log" 2>&1 &
pid=$!
app=
trap 'if [[ -n "$app" ]]; then kill "$app" || true; fi; kill "$pid" || true; wait "$pid" || true' EXIT
for i in {1..100}; do
  WAYLAND_DISPLAY=$(find "$d/r" -type s -name 'wayland-*' -printf '%f\n' | head -1)
  SWAYSOCK=$(find "$d/r" -type s -name 'sway-ipc*' | head -1)
  if [[ -S "$d/r/$WAYLAND_DISPLAY" && -S "$SWAYSOCK" ]]; then break; fi
  sleep .1
done
export WAYLAND_DISPLAY SWAYSOCK
test -S "$d/r/$WAYLAND_DISPLAY" && test -S "$SWAYSOCK" || { cat "$d/sway.log"; exit 1; }
bin=.agent/target/release/noter
for scale in 1 1.5; do
  swaymsg output HEADLESS-1 scale "$scale"
  sleep .3
  swaymsg -t get_outputs > "$d/outputs-$scale.json"
  jq -e --argjson s "$scale" '.[]|select(.name=="HEADLESS-1" and .scale==$s)|.rect' "$d/outputs-$scale.json"
  if [[ "$1" == probe ]]; then continue; fi
  timeout 45 .agent/strace -f -e trace=%network -o "$d/net-$scale" "$bin" --theme dark --view markdown --screenshot "$d/demo-$scale.png" docs/assets/noter-demo.md
  file "$d/demo-$scale.png"
  grep 'socket(' "$d/net-$scale" |cut -c1-120 || true
  "$bin" --gui .agent/corpus/prose-51200kib.txt >"$d/app-$scale.log" 2>&1 &
  app=$!
  sleep 4
  swaymsg -t get_tree > "$d/tree-$scale.json"
  grim "$d/refuse-$scale.png"
  kill "$app"; wait "$app" || true; app=
  sha256sum .agent/corpus/prose-51200kib.txt
done
```
