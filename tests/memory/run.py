#!/usr/bin/python3 -I
# Copyright (C) 2026 Coolbuster10. Added 2026-12-29. SPDX-License-Identifier: GPL-3.0-or-later
"""Fails if Ayuz uses too much memory, or if memory does not come back.

Runs the release build with our extension in a private, invisible GNOME session, inside a sandbox (bwrap)
without the real touchpad, keyboard, fans, settings, buses or network. About a minute. Needs gnome-shell, bwrap and cc.

    cargo build --release && tests/memory/run.py
"""
import json, os, shutil, struct, subprocess, sys, tempfile, time

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))
WINDOW, BACKGROUND = f"{REPO}/target/release/ayuz", f"{REPO}/target/release/ayuz-background"
# MB. PSS is the memory of a process with its part of what it shares; graphics memory is not in it.
WINDOW_LIMIT, BACKGROUND_LIMIT = 150, 30
GROWTH_WINDOW, GROWTH_BACKGROUND, GROWTH_DESKTOP = 5, 1, 8
SWIPES, OPENINGS, ROUNDS = 1000, 50, 50

if len(sys.argv) == 1:
    for program in (WINDOW, BACKGROUND):
        if not os.path.exists(program): sys.exit(f"{program} is missing. Run: cargo build --release")
    with tempfile.TemporaryDirectory(prefix="ayuz-memory-") as shared:
        subprocess.run(["cc", "-shared", "-fPIC", "-O2", "-Wall", "-o", f"{shared}/touchpad.so", f"{REPO}/tests/memory/fake_touchpad.c", "-ldl"], check=True)
        gpu = [f"/dev/dri/{n}" for n in os.listdir("/dev/dri") if n.startswith("renderD")] if os.path.isdir("/dev/dri") else []
        sys.exit(subprocess.run([
            "bwrap", "--ro-bind", "/", "/", "--dev", "/dev", *(a for d in gpu for a in ("--dev-bind", d, d)), "--proc", "/proc",
            "--tmpfs", "/tmp", "--tmpfs", "/run/user", "--tmpfs", "/run/dbus", "--ro-bind", REPO, "/tmp/repo", "--bind", shared, "/tmp/shared", "--tmpfs", "/home",
            "--dir", REPO, "--ro-bind", REPO, REPO, "--unshare-pid", "--unshare-net", "--die-with-parent", "--clearenv", "--setenv", "PATH", "/usr/bin", "--setenv", "HOME", "/tmp/home",
            "--setenv", "XDG_RUNTIME_DIR", "/tmp/runtime", "--setenv", "XDG_CURRENT_DESKTOP", "GNOME", "--setenv", "LANG", "C.UTF-8", "--chdir", "/tmp",
            "sh", "-c", 'mkdir -m 700 /tmp/runtime /tmp/home; exec dbus-run-session -- "$@" 2>/tmp/shared/log', "sh", sys.executable, "-I", os.path.realpath(__file__), "inside"], timeout=300).returncode)

sys.stderr = sys.stdout
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION); failed = []; quiet = {"stdout": subprocess.DEVNULL, "stderr": open("/tmp/shared/programs", "a")}


def js(code):
    ok, answer = bus.call_sync("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "Eval", GLib.Variant("(s)", (code,)), None, 0, 8000, None).unpack()
    if not ok: raise RuntimeError(answer)
    return json.loads(answer) if answer else None


def wait(condition, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        try:
            if condition(): return
        except (GLib.Error, RuntimeError): pass
        time.sleep(0.03)
    print("FAILED: the session or the window did not start\n" + open("/tmp/shared/log").read()[-1500:] + open("/tmp/shared/programs").read()[-1500:]); sys.exit(1)


def memory(process):
    """(own, PSS, graphics) in MB"""
    size = {k: int(v.split()[0]) / 1024 for k, v in (line.split(":") for line in open(f"/proc/{process.pid}/smaps_rollup").read().splitlines()[1:])}
    clients = {}
    for name in os.listdir(f"/proc/{process.pid}/fdinfo"):
        try: info = dict(line.split(":", 1) for line in open(f"/proc/{process.pid}/fdinfo/{name}").read().splitlines() if ":" in line)
        except OSError: continue
        if "drm-client-id" in info: clients[info["drm-client-id"]] = sum(int(v.split()[0]) / 1024 for k, v in info.items() if k.startswith("drm-resident-"))
    return size["Pss_Anon"], size["Pss"], sum(clients.values())


def show(m): return f"{m[1]:.0f} MB + {m[2]:.0f} MB graphics"


def check(name, ok, detail):
    print(f"{'ok  ' if ok else 'FAIL'} {name}: {detail}", flush=True)
    if not ok: failed.append(name)


def desktop():
    for _ in range(3): js("imports.system.gc(); 1"); time.sleep(0.2)
    return memory(shell)


def touch(*events):
    now = time.time(); os.write(pad, b"".join(struct.pack("qqHHi", int(now), int(now % 1 * 1e6), *e) for e in (*events, (0, 0, 0))))


def swipe(x, y, dx, dy):
    touch((3, 57, 1), (3, 0, x), (3, 1, y), (1, 330, 1), (1, 325, 1))
    for i in range(1, 16): time.sleep(0.0012); touch((3, 0, x + dx * i // 15), (3, 1, y + dy * i // 15))
    touch((3, 57, -1), (1, 330, 0), (1, 325, 0))


def open_window():
    process = subprocess.Popen([WINDOW], **quiet); wait(lambda: js("global.get_window_actors().length") == 1); return process


def close_window(process): js("global.get_window_actors()[0].meta_window.delete(global.get_current_time()); 1"); process.wait(5); wait(lambda: js("global.get_window_actors().length") == 0)  # it fades out


def visit_all_pages():
    for key in ["Down"] * 9 + ["Up"] * 9: js(f"K.notify_keyval(0, C.KEY_{key}, 1); K.notify_keyval(0, C.KEY_{key}, 0); 1"); time.sleep(0.012)


os.makedirs("/tmp/home/.config/ayuz-vivobook"); settings = "/tmp/home/.config/ayuz-vivobook/config.json"; shutil.copy(f"{REPO}/tests/memory/config.json", settings)
os.makedirs("/dev/input"); os.mkfifo("/dev/input/event5"); pad = os.open("/dev/input/event5", os.O_RDWR)
subprocess.run([WINDOW, "--install-gnome-extension"], check=True, **quiet)
# GNOME Shell wants a system bus. This one has nobody on it.
open("/tmp/system.conf", "w").write('<busconfig><type>session</type><listen>unix:path=/tmp/system-bus</listen><policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>')
system_bus = subprocess.Popen(["dbus-daemon", "--nofork", "--config-file=/tmp/system.conf"], **quiet); os.environ["DBUS_SYSTEM_BUS_ADDRESS"] = "unix:path=/tmp/system-bus"
while not os.path.exists("/tmp/system-bus"): time.sleep(0.02)
shell = subprocess.Popen(["gnome-shell", "--headless", "--unsafe-mode", "--virtual-monitor", "1920x1200", "--wayland-display", "wayland-test"], **quiet)
wait(lambda: js("Main.layoutManager._startingUp === false")); os.environ["WAYLAND_DISPLAY"] = "wayland-test"
js("globalThis.C = imports.gi.Clutter; globalThis.K = global.stage.context.get_backend().get_default_seat().create_virtual_device(C.InputDeviceType.KEYBOARD_DEVICE); Main.overview.hide(); 1"); time.sleep(1)

background = subprocess.Popen([BACKGROUND], **quiet)
check("nothing turned on", background.wait(10) == 0, "the background part ends by itself")
config = json.load(open(settings)); config["profiles"][0]["input_gestures_active"] = True; json.dump(config, open(settings, "w"))
background = subprocess.Popen([BACKGROUND], env=dict(os.environ, LD_PRELOAD="/tmp/shared/touchpad.so"), **quiet); time.sleep(1)

# Swipes: volume at the left edge, brightness at the right, seeking at the top.
def swipes(n):
    for i in range(n // 4): swipe(60, 2200, 0, -900); swipe(60, 1300, 0, 900); swipe(3940, 2000, 0, -700); swipe(1200, 30, 1200, 0)
    time.sleep(0.5)


swipes(SWIPES // 5); before, shell_before = memory(background), desktop(); swipes(SWIPES); after, shell_after = memory(background), desktop()
check("the background part was awake", int(open(f"/proc/{background.pid}/stat").read().rsplit(")", 1)[1].split()[11]) > 0, "it saw the swipes")
check(f"background part, at most {BACKGROUND_LIMIT} MB", after[1] + after[2] <= BACKGROUND_LIMIT, show(after))
check(f"background part after {SWIPES} swipes", after[0] - before[0] <= GROWTH_BACKGROUND, f"{after[0] - before[0]:+.1f} MB")
check(f"GNOME with our extension after {SWIPES} swipes", shell_after[0] - shell_before[0] <= GROWTH_DESKTOP, f"{shell_after[0] - shell_before[0]:+.1f} MB")

for _ in range(OPENINGS // 5): close_window(open_window())
shell_before = desktop(); ended = True
for _ in range(OPENINGS): window = open_window(); time.sleep(0.1); close_window(window); ended = ended and window.returncode == 0
shell_after = desktop()
check(f"window opened and closed {OPENINGS} times", ended and not subprocess.run(["pgrep", "-fx", WINDOW], **quiet).returncode == 0, "its process ended every time")
check("GNOME after that", shell_after[0] - shell_before[0] <= GROWTH_DESKTOP, f"{shell_after[0] - shell_before[0]:+.1f} MB")

window = open_window(); time.sleep(1.5); opened = memory(window); js("K.notify_keyval(0, C.KEY_Tab, 1); K.notify_keyval(0, C.KEY_Tab, 0); 1")
for _ in range(3): visit_all_pages()
time.sleep(1); once = memory(window)
for _ in range(ROUNDS): visit_all_pages()
time.sleep(1); often = memory(window)
check("all pages were opened", once[0] > opened[0], f"{show(opened)} -> {show(once)}")
check(f"window, at most {WINDOW_LIMIT} MB", often[1] <= WINDOW_LIMIT, show(often))
check(f"every page {ROUNDS} times", often[0] - once[0] <= GROWTH_WINDOW, f"{often[0] - once[0]:+.1f} MB")
close_window(window); check("after closing", window.returncode == 0 and background.poll() is None, f"window 0 MB, background part {show(memory(background))}")

for process in (background, shell, system_bus): process.terminate()
print("All within the limits." if not failed else f"FAILED: {', '.join(failed)}"); sys.exit(bool(failed))
