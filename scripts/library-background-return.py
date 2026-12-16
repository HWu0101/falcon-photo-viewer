"""The real falcon.exe on a desktop that never becomes visible, driven by posted window messages.

Made for the hunt of 26 November 2026 (Library tiles that never arrived on a USB disk: `visible_lane.rs`,
`shared_thumb.rs`, pitfalls "A lock held across a rayon wait"). It starts a COPY of the executable in a run folder (the
app logs beside its executable) with a scratch profile, on a private desktop, and drives it with posted pointer
messages; it captures the window and prints only log lines that carry no file names.

Two switches of the app belong to it (both of the FALCON_DEBUG_* family, unset in normal use):
- FALCON_DEBUG_FRONT=<file> (background_memory.rs): Windows names no foreground window on a private desktop, so "is
  Falcon in front" is answered from this file (the `seam:1|0|-` step writes it).
- FALCON_DEBUG_LIBRARY_DRIVE=usb|disk|card|share|unknown (read_scheduler.rs): the Library's reads take that drive
  class's request order whatever drive the folder is on (no class has a limit on reads at once since 27 November 2026;
  when this rig was written `usb` meant two readers, which is what made the stall of that day show).

Usage: python -I scripts/library-background-return.py --exe <falcon.exe> --root <scratch run folder> --backend dx12|vulkan
                             [--photos <folder>] [--pick N] [--env K=V ...] [--set key=json ...] -- step step ...
Turbo: --set mode=0 --set modes_migrated_v1=true. The Library opens by a hover and then a click on its button in the
title bar (`move:X,34 sleep:0.4 click:X,34`); X depends on the path pill's width, so take a `shot` first and look.

Steps (in order):
  boot            wait for "boot: first present" (120 s)
  sleep:S         wait S seconds
  win             print the window's client size and DPI
  fg              print what GetForegroundWindow says on the private desktop (falcon / other / none)
  click:X,Y       left click at client physical pixels
  move:X,Y        pointer move
  wheel:X,Y,N     N wheel notches (negative = towards the person = down the roll)
  key:VK          a key down and up (virtual key code, decimal)
  seam:1|0|-      write the "is Falcon in front" file: 1, 0 or remove
  log             print the new safe log lines since the last `log`
  waitlog:TEXT:S  wait up to S seconds for a log line containing TEXT (prints yes/no)
  shot:NAME       PrintWindow the window into <root>/NAME.png (prints whether it worked)
  size:W,H        SetWindowPos the client area to about W x H physical px
  max / restore   ShowWindow maximize / restore
  min             ShowWindow minimize (frames stop; the release starts at once)
  touch:N         N rounds of "modified now" over every file of the photos folder (the folder watcher's events)
  cover:1|0       a topmost window over the whole private desktop, or its removal (it does NOT stop the frames there)
  off:1|0         the window moved wholly off every screen, or back
  front:falcon|other  SetForegroundWindow (it fails on a private desktop: kept to show that)
Names of photos and folders are never printed: log lines are filtered and paths are cut out.
"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import threading
import time
import uuid
import zlib

user = c.WinDLL("user32", use_last_error=True)
kernel = c.WinDLL("kernel32", use_last_error=True)
gdi = c.WinDLL("gdi32", use_last_error=True)


class Startup(c.Structure):
    _fields_ = [("size", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR),
                ("geometry", w.DWORD * 7), ("flags", w.DWORD), ("show", w.WORD), ("reserved_size", w.WORD),
                ("reserved_ptr", c.c_void_p), ("stdio", w.HANDLE * 3)]


class Process(c.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


user.CreateDesktopW.restype = w.HANDLE
user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, c.c_void_p, w.DWORD, w.DWORD, c.c_void_p]
user.CloseDesktop.argtypes = [w.HANDLE]
user.SetThreadDesktop.argtypes = [w.HANDLE]
kernel.CreateProcessW.argtypes = [w.LPCWSTR, w.LPWSTR, c.c_void_p, c.c_void_p, w.BOOL, w.DWORD, c.c_void_p,
                                  w.LPCWSTR, c.POINTER(Startup), c.POINTER(Process)]
kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
kernel.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
kernel.CloseHandle.argtypes = [w.HANDLE]
ENUM = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
user.EnumWindows.argtypes = [ENUM, w.LPARAM]
user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
user.IsWindowVisible.argtypes = [w.HWND]
user.GetClientRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
user.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.GetForegroundWindow.restype = w.HWND
user.SetForegroundWindow.argtypes = [w.HWND]
user.CreateWindowExW.restype = w.HWND
user.CreateWindowExW.argtypes = [w.DWORD, w.LPCWSTR, w.LPCWSTR, w.DWORD, c.c_int, c.c_int, c.c_int, c.c_int,
                                 w.HWND, w.HANDLE, w.HANDLE, c.c_void_p]
user.ShowWindow.argtypes = [w.HWND, c.c_int]
user.SetWindowPos.argtypes = [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]
user.PeekMessageW.argtypes = [c.c_void_p, w.HWND, w.UINT, w.UINT, w.UINT]
user.DispatchMessageW.argtypes = [c.c_void_p]
user.GetDC.restype = w.HANDLE
user.GetDC.argtypes = [w.HWND]
user.ReleaseDC.argtypes = [w.HWND, w.HANDLE]
user.PrintWindow.argtypes = [w.HWND, w.HANDLE, w.UINT]
user.ClientToScreen.argtypes = [w.HWND, c.POINTER(w.POINT)]
gdi.CreateCompatibleDC.restype = w.HANDLE
gdi.CreateCompatibleDC.argtypes = [w.HANDLE]
gdi.CreateCompatibleBitmap.restype = w.HANDLE
gdi.CreateCompatibleBitmap.argtypes = [w.HANDLE, c.c_int, c.c_int]
gdi.SelectObject.restype = w.HANDLE
gdi.SelectObject.argtypes = [w.HANDLE, w.HANDLE]
gdi.GetDIBits.argtypes = [w.HANDLE, w.HANDLE, w.UINT, w.UINT, c.c_void_p, c.c_void_p, w.UINT]
gdi.DeleteObject.argtypes = [w.HANDLE]
gdi.DeleteDC.argtypes = [w.HANDLE]

T0 = time.monotonic()


def say(text):
    print(f"[{time.monotonic() - T0:7.2f}] {text}", flush=True)


SAFE = ("background:", "library:", "memory:", "upload staging:", "tick:", "boot: backend", "boot: first",
        "dbg:", "frame", "perf:", "panic", "PANIC", "device", "roll:", "gpu:", "out of memory")
NAMEISH = re.compile(r"\.(jpe?g|arw|cr[23]|nef|raf|dng|heic|heif|png|tiff?|webp|gif|bmp|jxl|orf|rw2|xmp)", re.I)
PATHISH = re.compile(r"[A-Za-z]:[\\/][^\s\"']*(?:\s[^\s\"':]+)*")


def safe_lines(lines):
    out = []
    for line in lines:
        body = line.split("] ", 1)[-1]
        if any(body.startswith(p) or (p in ("panic", "PANIC", "out of memory") and p in body) for p in SAFE):
            line = PATHISH.sub("<path>", line)
            if NAMEISH.search(line):
                continue
            if len(line) > 420:
                line = line[:420] + " ..."
            out.append(line)
    return out


class Run:
    def __init__(self, args):
        self.args = args
        self.root = Path(args.root)
        self.root.mkdir(parents=True, exist_ok=True)
        self.profile = self.root / "local" / "Falcon"
        self.profile.mkdir(parents=True, exist_ok=True)
        self.seam = self.root / "front.txt"
        self.hwnd = None
        self.other = None
        self.read_to = 0
        self.proc = Process()
        self.desktop = None

    def log_path(self):
        # The app logs beside its executable; while another Falcon runs on the machine it is a second instance and
        # logs to falcon-<pid>.log in its profile folder instead.
        for p in (self.root / "falcon.log", self.profile / f"falcon-{self.proc.pid}.log"):
            if p.exists():
                return p
        return None

    def log_lines(self):
        p = self.log_path()
        if not p:
            return []
        return p.read_text(encoding="utf-8", errors="replace").splitlines()

    def launch(self):
        a = self.args
        settings = {"diagnostic_logging": True, "last_dir": "", "onboarding_shown": True, "guide_seen_feature": "99.0"}
        for item in a.set or []:
            k, v = item.split("=", 1)
            settings[k] = json.loads(v)
        (self.profile / "settings.json").write_text(json.dumps(settings))
        # A newer version "already run" in this scratch profile: the update prompt (photos open in the owner's
        # installed copy) is never offered, so nothing here can touch the owner's file associations.
        (self.profile / "versions-run").mkdir(exist_ok=True)
        (self.profile / "versions-run" / "99.0.0").write_bytes(b"")
        photo = None
        if a.photos:
            kinds = (".jpg", ".jpeg", ".arw", ".cr3", ".nef", ".raf", ".dng", ".heic", ".png", ".tif", ".tiff", ".webp")
            files = sorted(p for p in Path(a.photos).iterdir() if p.is_file() and p.suffix.lower() in kinds)
            say(f"photos folder: {len(files)} photo files at its top level")
            photo = files[min(a.pick, len(files) - 1)]
        env = {k: v for k, v in os.environ.items() if not k.startswith(("FALCON_", "WGPU_", "SLINT_"))}
        env.update(LOCALAPPDATA=str(self.profile.parent), WGPU_BACKEND=a.backend, FALCON_DEBUG_FRONT=str(self.seam))
        for item in a.env or []:
            k, v = item.split("=", 1)
            env[k] = v
        name = "falcon-unseen-" + uuid.uuid4().hex
        self.desktop = user.CreateDesktopW(name, None, None, 0, 0x1ff, None)
        if not self.desktop:
            raise c.WinError(c.get_last_error())
        import shutil
        exe = self.root / "falcon.exe"
        if not exe.exists() or exe.stat().st_mtime < Path(a.exe).stat().st_mtime:
            shutil.copy2(a.exe, exe)
        (self.root / "falcon.log").unlink(missing_ok=True)
        startup = Startup(size=c.sizeof(Startup), desktop=name)
        arguments = [str(exe)] if photo is None else [str(exe), str(photo)]
        command = c.create_unicode_buffer(subprocess.list2cmdline(arguments))
        block = c.create_unicode_buffer("\0".join(f"{k}={v}" for k, v in sorted(env.items())) + "\0")
        if not kernel.CreateProcessW(str(exe), command, None, None, False, 0x400 | 0x08000000, block,
                                     str(self.root), c.byref(startup), c.byref(self.proc)):
            raise c.WinError(c.get_last_error())
        say(f"started pid {self.proc.pid} on a private desktop, backend {a.backend}")

    def alive(self):
        return kernel.WaitForSingleObject(self.proc.process, 0) != 0

    def stop(self):
        if self.proc.process:
            if self.hwnd and self.alive():
                user.PostMessageW(self.hwnd, 0x0010, 0, 0)  # WM_CLOSE: the app's own quit (saves, ends its threads)
                if kernel.WaitForSingleObject(self.proc.process, 8000) != 0:
                    say("the app did not close on WM_CLOSE within 8 s: ended by its handle")
            kernel.TerminateProcess(self.proc.process, 0)
            kernel.WaitForSingleObject(self.proc.process, 10000)
            kernel.CloseHandle(self.proc.thread)
            kernel.CloseHandle(self.proc.process)
        if self.desktop:
            user.CloseDesktop(self.desktop)

    # everything below runs on the driver thread, which lives on the private desktop
    def find_window(self):
        best = []

        def each(hwnd, _):
            pid = w.DWORD()
            user.GetWindowThreadProcessId(hwnd, c.byref(pid))
            if pid.value == self.proc.pid and user.IsWindowVisible(hwnd):
                r = w.RECT()
                user.GetClientRect(hwnd, c.byref(r))
                best.append((r.right * r.bottom, hwnd))
            return True

        user.EnumWindows(ENUM(each), 0)
        if best:
            self.hwnd = max(best)[1]
        return self.hwnd

    def pump(self):
        msg = (c.c_byte * 64)()
        while user.PeekMessageW(msg, None, 0, 0, 1):
            user.DispatchMessageW(msg)

    def step(self, s):
        name, _, rest = s.partition(":")
        if name == "boot":
            end = time.monotonic() + 120
            while time.monotonic() < end:
                if any("boot: first present" in line for line in self.log_lines()):
                    break
                if not self.alive():
                    say("the app ended before its first present")
                    return False
                time.sleep(0.2)
            else:
                say("no first present within 120 s")
                return False
            for _ in range(50):
                if self.find_window():
                    break
                time.sleep(0.1)
            say(f"booted; window {'found' if self.hwnd else 'NOT found'}")
        elif name == "sleep":
            end = time.monotonic() + float(rest)
            while time.monotonic() < end:
                self.pump()
                time.sleep(0.05)
        elif name == "win":
            r = w.RECT()
            user.GetClientRect(self.hwnd, c.byref(r))
            try:
                dpi = user.GetDpiForWindow(self.hwnd)
            except Exception:
                dpi = 0
            say(f"client {r.right}x{r.bottom} dpi {dpi}")
        elif name == "fg":
            f = user.GetForegroundWindow()
            say("foreground: " + ("none" if not f else "falcon" if f == self.hwnd else "other"))
        elif name in ("click", "move"):
            x, y = (int(v) for v in rest.split(","))
            lp = (y << 16) | (x & 0xFFFF)
            user.PostMessageW(self.hwnd, 0x0200, 0, lp)
            if name == "click":
                time.sleep(0.05)
                user.PostMessageW(self.hwnd, 0x0201, 1, lp)
                time.sleep(0.05)
                user.PostMessageW(self.hwnd, 0x0202, 0, lp)
        elif name == "wheel":
            x, y, n = (int(v) for v in rest.split(","))
            lp = (y << 16) | (x & 0xFFFF)
            user.PostMessageW(self.hwnd, 0x0200, 0, lp)
            p = w.POINT(x, y)
            user.ClientToScreen(self.hwnd, c.byref(p))
            slp = ((p.y & 0xFFFF) << 16) | (p.x & 0xFFFF)
            for _ in range(abs(n)):
                delta = 120 if n > 0 else -120
                user.PostMessageW(self.hwnd, 0x020A, (delta & 0xFFFF) << 16, slp)
                time.sleep(0.03)
        elif name == "key":
            vk = int(rest)
            user.PostMessageW(self.hwnd, 0x0100, vk, 1)
            time.sleep(0.03)
            user.PostMessageW(self.hwnd, 0x0101, vk, 0xC0000001)
        elif name == "front":
            if rest == "other":
                if not self.other:
                    self.other = user.CreateWindowExW(0, "STATIC", "falcon-unseen other", 0x10CF0000, 50, 50, 400, 300,
                                                      None, None, None, None)
                ok = user.SetForegroundWindow(self.other)
            else:
                ok = user.SetForegroundWindow(self.hwnd)
            self.pump()
            say(f"front:{rest} -> SetForegroundWindow says {bool(ok)}")
        elif name == "seam":
            if rest == "-":
                self.seam.unlink(missing_ok=True)
            else:
                self.seam.write_text(rest)
            say(f"seam file: {rest}")
        elif name == "log":
            lines = self.log_lines()
            for line in safe_lines(lines[self.read_to:]):
                print("    " + line, flush=True)
            self.read_to = len(lines)
        elif name == "waitlog":
            text, _, secs = rest.rpartition(":")
            end = time.monotonic() + float(secs)
            found = False
            while time.monotonic() < end and not found:
                found = any(text in line for line in self.log_lines())
                if not found:
                    self.pump()
                    time.sleep(0.1)
            say(f"waitlog '{text}': {'yes' if found else 'NO'}")
        elif name == "shot":
            self.shot(rest)
        elif name == "size":
            x, y = (int(v) for v in rest.split(","))
            cr, wr = w.RECT(), w.RECT()
            user.GetClientRect(self.hwnd, c.byref(cr))
            user.GetWindowRect(self.hwnd, c.byref(wr))
            dw, dh = (wr.right - wr.left) - cr.right, (wr.bottom - wr.top) - cr.bottom
            user.SetWindowPos(self.hwnd, None, 0, 0, x + dw, y + dh, 0x0002 | 0x0004 | 0x0010)
        elif name == "cover":
            # a topmost window over the whole screen of this private desktop (or its removal)
            if rest == "1":
                if not getattr(self, "cover", None):
                    self.cover = user.CreateWindowExW(0x00000008, "STATIC", "falcon-unseen cover", 0x90000000, -200, -200,
                                                      9000, 6000, None, None, None, None)
                user.ShowWindow(self.cover, 4)
                user.SetWindowPos(self.cover, c.c_void_p(-1), -200, -200, 9000, 6000, 0x0010 | 0x0040)
            elif getattr(self, "cover", None):
                user.ShowWindow(self.cover, 0)
            self.pump()
            say(f"cover: {rest}")
        elif name == "off":
            # the window moved wholly off every screen (1) or back to 100,100 (0): no part of it is visible
            if rest == "1":
                user.SetWindowPos(self.hwnd, None, -20000, -20000, 0, 0, 0x0001 | 0x0004 | 0x0010)
            else:
                user.SetWindowPos(self.hwnd, None, 100, 100, 0, 0, 0x0001 | 0x0004 | 0x0010)
            say(f"off screen: {rest}")
        elif name == "touch":
            # N rounds of "set the modified time to now" over every photo of the folder (the watcher's events)
            files = [p for p in Path(self.args.photos).iterdir() if p.is_file()]
            for _ in range(int(rest)):
                for f in files:
                    os.utime(f, None)
            say(f"touched {len(files)} files x {rest}")
        elif name == "min":
            user.ShowWindow(self.hwnd, 6)
        elif name == "max":
            user.ShowWindow(self.hwnd, 3)
        elif name == "restore":
            user.ShowWindow(self.hwnd, 9)
        else:
            say(f"unknown step {s}")
        if not self.alive():
            say("THE APP ENDED")
            return False
        return True

    def shot(self, name):
        r = w.RECT()
        user.GetClientRect(self.hwnd, c.byref(r))
        wd, ht = r.right, r.bottom
        dc = user.GetDC(self.hwnd)
        mem = gdi.CreateCompatibleDC(dc)
        bmp = gdi.CreateCompatibleBitmap(dc, wd, ht)
        old = gdi.SelectObject(mem, bmp)
        ok = user.PrintWindow(self.hwnd, mem, 3)  # client only | render full content
        gdi.SelectObject(mem, old)
        header = struct.pack("<IiiHHIIiiII", 40, wd, -ht, 1, 32, 0, 0, 0, 0, 0, 0)
        buf = c.create_string_buffer(wd * ht * 4)
        got = gdi.GetDIBits(mem, bmp, 0, ht, buf, header, 0)
        gdi.DeleteObject(bmp)
        gdi.DeleteDC(mem)
        user.ReleaseDC(self.hwnd, dc)
        raw = bytearray()
        row = wd * 4
        data = buf.raw
        nonblack = 0
        for y in range(ht):
            line = bytearray(data[y * row:(y + 1) * row])
            line[0::4], line[2::4] = line[2::4], line[0::4]
            line[3::4] = b"\xff" * wd
            if y % 16 == 0:
                nonblack += sum(1 for i in range(0, row, 64) if line[i] > 24 or line[i + 1] > 24 or line[i + 2] > 24)
            raw += b"\x00" + line

        def chunk(tag, d):
            return struct.pack(">I", len(d)) + tag + d + struct.pack(">I", zlib.crc32(tag + d))

        png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", wd, ht, 8, 6, 0, 0, 0))
               + chunk(b"IDAT", zlib.compress(bytes(raw), 3)) + chunk(b"IEND", b""))
        (self.root / f"{name}.png").write_bytes(png)
        say(f"shot {name}: PrintWindow {bool(ok)}, rows {got}, {wd}x{ht}, sampled non-black points {nonblack}")


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    try:
        user.SetProcessDpiAwarenessContext(c.c_void_p(-4))  # per monitor, so sizes and captures are real pixels
    except Exception:
        pass
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--root", required=True)
    ap.add_argument("--backend", default="dx12")
    ap.add_argument("--photos")
    ap.add_argument("--pick", type=int, default=0)
    ap.add_argument("--env", action="append")
    ap.add_argument("--set", action="append")
    ap.add_argument("steps", nargs="*")
    args = ap.parse_args()
    run = Run(args)
    run.launch()
    result = {}

    def drive():
        if not user.SetThreadDesktop(run.desktop):
            say(f"SetThreadDesktop failed: {c.get_last_error()}")
            return
        for s in args.steps:
            if not run.step(s):
                break
        result["done"] = True

    t = threading.Thread(target=drive)
    t.start()
    try:
        t.join()
    finally:
        # a last look at the log, then the app is ended (always, whatever the printing does)
        try:
            lines = run.log_lines()
            for line in safe_lines(lines[run.read_to:]):
                print("    " + line, flush=True)
        finally:
            run.stop()
            say("ended")


if __name__ == "__main__":
    main()
