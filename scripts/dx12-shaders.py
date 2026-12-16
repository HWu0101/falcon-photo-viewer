"""Run the real Windows startup on a desktop that never becomes visible."""

import argparse
import ctypes as c
from ctypes import wintypes as w
from functools import lru_cache
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import time
import uuid
import zlib


class Startup(c.Structure):
    _fields_ = [("size", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR),
                ("title", w.LPWSTR), ("geometry", w.DWORD * 7), ("flags", w.DWORD),
                ("show", w.WORD), ("reserved_size", w.WORD), ("reserved_ptr", c.c_void_p),
                ("stdio", w.HANDLE * 3)]


class Process(c.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE),
                ("pid", w.DWORD), ("tid", w.DWORD)]


def private_launch(exe, photo, env, observe):
    kernel = c.WinDLL("kernel32", use_last_error=True)
    user = c.WinDLL("user32", use_last_error=True)
    user.CreateDesktopW.restype = w.HANDLE
    user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, c.c_void_p, w.DWORD, w.DWORD, c.c_void_p]
    user.CloseDesktop.argtypes = [w.HANDLE]
    kernel.CreateProcessW.argtypes = [w.LPCWSTR, w.LPWSTR, c.c_void_p, c.c_void_p, w.BOOL,
                                      w.DWORD, c.c_void_p, w.LPCWSTR, c.POINTER(Startup), c.POINTER(Process)]
    kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
    kernel.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
    kernel.CloseHandle.argtypes = [w.HANDLE]
    name = "shader-" + uuid.uuid4().hex
    desktop = user.CreateDesktopW(name, None, None, 0, 0x1ff, None)
    if not desktop:
        raise c.WinError(c.get_last_error())
    proc = Process()
    try:
        startup = Startup(size=c.sizeof(Startup), desktop=name)
        arguments = [str(exe)] if photo is None else [str(exe), str(photo)]
        command = c.create_unicode_buffer(subprocess.list2cmdline(arguments))
        block = c.create_unicode_buffer("\0".join(f"{k}={v}" for k, v in sorted(env.items())) + "\0")
        if not kernel.CreateProcessW(str(exe), command, None, None, False, 0x400 | 0x08000000,
                                     block, str(exe.parent), c.byref(startup), c.byref(proc)):
            raise c.WinError(c.get_last_error())
        deadline = time.monotonic() + 120
        while time.monotonic() < deadline:
            if observe(proc.pid):
                return
            if kernel.WaitForSingleObject(proc.process, 100) == 0:
                raise RuntimeError("The private startup exits before the requested present.")
        raise RuntimeError("The private startup does not reach the requested present within 120 seconds.")
    finally:
        if proc.process:
            # The probe owns the process and all its files. Stop after its last observation.
            kernel.TerminateProcess(proc.process, 0)
            kernel.WaitForSingleObject(proc.process, 10000)
            kernel.CloseHandle(proc.thread)
            kernel.CloseHandle(proc.process)
        user.CloseDesktop(desktop)


def generated_photo(path):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    row = bytes([0]) + bytes(range(256)) * 3
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 256, 128, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(row * 128)) + chunk(b"IEND", b""))


def startup(source, root, look, *, scale=None, capture=False, shipped=None, returning=False, empty=False):
    root.mkdir()
    exe = root / "falcon.exe"
    shutil.copyfile(source, exe)
    if shipped is not None:
        (root / NAME).write_bytes(shipped)
    profile = root / "local" / "Falcon"
    profile.mkdir(parents=True)
    settings = {"diagnostic_logging": True, "last_dir": ""}
    if returning:
        settings.update(onboarding_shown=True, guide_seen_feature="99.0")
    (profile / "settings.json").write_text(json.dumps(settings))
    (profile / "glass-trial.json").write_text(json.dumps({"rev": 4, "on": look != "legacy"}))
    photos = root / "samples"
    photos.mkdir()
    photo = photos / "sample.png"
    generated_photo(photo)
    env = {k: v for k, v in os.environ.items() if not k.startswith(("FALCON_", "WGPU_", "SLINT_"))}
    env.update(LOCALAPPDATA=str(profile.parent), TEMP=str(root), TMP=str(root),
               WGPU_BACKEND="dx12", WGPU_DX12_COMPILER="fxc", FALCON_PACKAGE_SHADER_PROBE=look)
    if scale:
        env["SLINT_SCALE_FACTOR"] = scale
    if capture:
        env["FALCON_PACKAGE_SHADER_OUTPUT"] = str(root / "stages.bin")
    marker = "boot: first present" if look == "legacy" else "boot: first full-glass present"
    if empty:
        # Without a picture there can be no full-glass scene. Include the draws until idle.
        marker = "tick: idle"
    last_boot = []
    def observe(pid):
        for log in (root / "falcon.log", profile / f"falcon-{pid}.log"):
            if log.exists():
                lines = log.read_text(encoding="utf-8", errors="replace").splitlines()
                last_boot[:] = [line for line in lines if "boot:" in line][-5:]
                present = next((i for i, line in enumerate(lines) if "boot: first present" in line), None)
                stop = next((i for i, line in enumerate(lines) if present is not None and i >= present and marker in line), None)
                if stop is not None:
                    lines = lines[:stop + 1]
                    compiled = [line for line in lines if "shader probe:" in line]
                    if not compiled and shipped is None:
                        raise ValueError("The probe reaches no DirectX compiler calls.")
                    if shipped is not None:
                        if compiled:
                            raise ValueError(f"{look} still compiles {len(compiled)} stages: {compiled[0]}")
                        if not any("boot: shipped shaders present=yes" in line and "reason=ok" in line for line in lines):
                            raise ValueError("The renderer does not accept the packaged FXC stages.")
                    for line in lines:
                        if any(tag in line for tag in ("shader probe:", "boot: glass preparation", "boot: shipped shaders", "boot: first")):
                            print(look, line)
                    return True
        return False
    try:
        private_launch(exe, None if empty else photo, env, observe)
    except (OSError, RuntimeError) as error:
        raise RuntimeError(f"{look}: {error}\n" + "\n".join(last_boot)) from error
    finally:
        exe.unlink(missing_ok=True)


NAME = "falcon-dx12.shaders"
VERSION = 2
HEADER = struct.Struct("<8sIII32s32s4H32s")


@lru_cache(maxsize=16)
def producer(path):
    """Read the SHA-256 and fixed file version of the DLL used by the capture process."""
    version = c.WinDLL("version", use_last_error=True)
    version.GetFileVersionInfoSizeW.argtypes = [w.LPCWSTR, c.POINTER(w.DWORD)]
    version.GetFileVersionInfoW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, c.c_void_p]
    version.VerQueryValueW.argtypes = [c.c_void_p, w.LPCWSTR, c.POINTER(c.c_void_p), c.POINTER(w.UINT)]
    size = version.GetFileVersionInfoSizeW(path, None)
    if not size:
        raise c.WinError(c.get_last_error())
    data = c.create_string_buffer(size)
    info, length = c.c_void_p(), w.UINT()
    if not version.GetFileVersionInfoW(path, 0, size, data):
        raise c.WinError(c.get_last_error())
    if not version.VerQueryValueW(data, "\\", c.byref(info), c.byref(length)) or length.value < 16:
        raise ValueError("The packaging compiler has no fixed file version.")
    signature, _, high, low = struct.unpack("<4I", c.string_at(info, 16))
    if signature != 0xfeef04bd:
        raise ValueError("Invalid packaging compiler file version.")
    with open(path, "rb") as library:
        digest = hashlib.file_digest(library, "sha256").digest()
    return digest, (high >> 16, high & 0xffff, low >> 16, low & 0xffff)


def records(payload, capture=False):
    result = {}
    compiler = None
    offset = 0
    while offset < len(payload):
        if capture:
            if len(payload) - offset < 4:
                raise ValueError("Truncated capture path.")
            units, = struct.unpack_from("<I", payload, offset)
            offset += 4
            if not 0 < units <= 32768 or len(payload) - offset < units * 2:
                raise ValueError("Invalid capture path.")
            identity = producer(payload[offset:offset + units * 2].decode("utf-16-le", "surrogatepass"))
            offset += units * 2
            if compiler is not None and compiler != identity:
                raise ValueError("The captures use different compilers.")
            compiler = identity
        if len(payload) - offset < 36:
            raise ValueError("Truncated shader record.")
        key = payload[offset:offset + 32]
        size, = struct.unpack_from("<I", payload, offset + 32)
        offset += 36
        code = payload[offset:offset + size]
        if len(code) != size or not code.startswith(b"DXBC"):
            raise ValueError("Invalid shader bytecode.")
        if key in result and result[key] != code:
            raise ValueError("Two compiler results disagree for one shader request.")
        result[key] = code
        offset += size
    return result, compiler


def table(exe, entries, compiler):
    if not entries:
        raise ValueError("The DirectX 12 run captures no FXC stages.")
    payload = b"".join(k + struct.pack("<I", len(v)) + v for k, v in sorted(entries.items()))
    with exe.open("rb") as f:
        identity = hashlib.file_digest(f, "sha256").digest()
    dll_digest, file_version = compiler
    return HEADER.pack(b"FALCONFX", VERSION, len(entries), len(payload),
                       identity, dll_digest, *file_version, hashlib.sha256(payload).digest()) + payload


def check_header(exe, data):
    if len(data) < HEADER.size:
        raise ValueError("The shader file is truncated.")
    entries, _ = records(data[HEADER.size:])
    header = HEADER.unpack_from(data)
    if table(exe, entries, (header[5], header[6:10])) != data:
        raise ValueError("The shader file is damaged or belongs to a different executable.")
    return len(entries)


def package(mode, exe, root):
    path = exe.with_name(NAME)
    if mode == "check" and not path.is_file():
        raise ValueError(f"The package is missing {NAME}.")
    cases = [(look, scale, False, False) for look in ("glass", "legacy")
             for scale in ("1", "1.25", "1.5", "1.75", "2")]
    cases.extend([("photo", "1", False, False), ("glass", "1", True, False),
                  ("legacy", "1", True, False), ("glass", None, False, True),
                  ("legacy", None, False, True)])
    if mode == "make":
        combined = bytearray()
        for i, (look, scale, returning, empty) in enumerate(cases):
            work = root / f"capture-{i}"
            startup(exe, work, look, scale=scale, returning=returning, empty=empty, capture=True)
            combined.extend((work / "stages.bin").read_bytes())
        data = table(exe, *records(bytes(combined), capture=True))
    else:
        data = path.read_bytes()
    count = check_header(exe, data)
    for i, (look, scale, returning, empty) in enumerate(cases):
        startup(exe, root / f"check-{i}", look, scale=scale, returning=returning, empty=empty, shipped=data)
    if mode == "make":
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
            tmp = Path(f.name)
            try:
                f.write(data)
                f.close()
                tmp.replace(path)
            finally:
                tmp.unlink(missing_ok=True)
    print(f"The package has {count} verified shader stages in {len(data)} bytes.")


def proof(source, root):
    """Each row gets a new process, device, table and memory cache."""
    reference = root / "frames"
    def draw(case, data=None, *, capture=False, changed=False, save=False):
        work = root / case
        work.mkdir()
        exe = work / "stage_look.exe"
        shutil.copyfile(source, exe)
        if data is not None:
            (work / NAME).write_bytes(data)
        env = {k: v for k, v in os.environ.items() if not k.startswith(("FALCON_", "WGPU_", "SLINT_"))}
        env.update(FALCON_SHADER_PROOF="1", LOCALAPPDATA=str(work))
        env["FALCON_LOOK_LANE_OUT" if save else "FALCON_LOOK_LANE_REF"] = str(reference)
        if capture:
            env["FALCON_PACKAGE_SHADER_OUTPUT"] = str(work / "stages.bin")
        if changed:
            env["FALCON_SHADER_CHANGED"] = "1"
        result = subprocess.run([exe], cwd=work, env=env, stdout=subprocess.PIPE,
                                text=True, timeout=120, creationflags=subprocess.CREATE_NO_WINDOW)
        counts = re.search(r"shader proof: compiled=(\d+) shipped=(\d+)", result.stdout)
        if result.returncode or not counts:
            raise ValueError(f"{case}: hardware proof fails ({result.returncode}).")
        print(case, counts[0])
        return tuple(map(int, counts.groups()))

    cold, hits = draw("absent", capture=True, save=True)
    if not cold or hits:
        raise ValueError("Absent data must use the compiler for every stage.")
    data = table(source, *records((root / "absent/stages.bin").read_bytes(), capture=True))
    damaged = data[:-1] + bytes([data[-1] ^ 1])
    old_layout = data[:8] + struct.pack("<I", 1) + data[12:84] + data[92:]
    other_exe = data[:20] + bytes(32) + data[52:]
    other_compiler = data[:52] + bytes(32) + struct.pack("<4H", 1, 2, 3, 4) + data[92:]
    try:
        check_header(source, other_exe)
    except ValueError as error:
        if "different executable" not in str(error):
            raise
    else:
        raise ValueError("The packaging check accepts a different executable digest.")
    for name, blob, expected in [
        ("shipped", data, (0, cold)),
        ("truncated", data[:-1], (cold, 0)),
        ("damaged", damaged, (cold, 0)),
        ("version", old_layout, (cold, 0)),
        ("executable", other_exe, (0, cold)),
        ("compiler", other_compiler, (0, cold)),
    ]:
        if draw(name, blob) != expected:
            raise ValueError(f"{name}: unexpected source of compiled stages.")
    if draw("changed-reference", changed=True) != (cold, 0):
        raise ValueError("The changed reference must use the compiler.")
    if draw("changed", data, changed=True) != (1, cold - 1):
        raise ValueError("Only the one-character change should compile.")
    first = (root / "absent/request.hlsl").read_bytes()
    second = (root / "changed/request.hlsl").read_bytes()
    if len(first) != len(second) or sum(a != b for a, b in zip(first, second)) != 1:
        raise ValueError("The two generated HLSL requests must differ by one character.")
    if (root / "changed/pixel.rgba").read_bytes() != (root / "changed-reference/pixel.rgba").read_bytes():
        raise ValueError("The changed shader draws a different pixel from its runtime reference.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["inventory", "make", "check", "proof"])
    parser.add_argument("exe", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="dx12-shaders-") as temporary:
        exe = args.exe.resolve(strict=True)
        if args.mode == "inventory":
            for look in ("glass", "legacy", "photo"):
                startup(exe, Path(temporary) / look, look)
        elif args.mode == "proof":
            proof(exe, Path(temporary))
        else:
            package(args.mode, exe, Path(temporary))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError) as error:
        raise SystemExit(f"Shader package failed: {error}") from None
