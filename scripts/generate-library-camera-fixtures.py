"""Generate the camera-sized, privacy-safe Library speed fixture (no source pixels).

Only configured approved fixture roots may supply binary EXIF seeds. Their names,
metadata and paths are never logged. Output contains deterministic synthetic pixels.
Python requires Pillow and NumPy. The output marker makes cleanup/consumption explicit.
"""
from __future__ import annotations

import argparse
import io
import json
import os
from pathlib import Path
import struct
import sys
import time
import tomllib

import numpy as np
from PIL import Image

W, H, COUNT = 8192, 5464, 78
MARKER = ".falcon-generated-measure45"


def approved_seeds() -> list[bytes]:
    config = Path(__file__).resolve().parents[1] / "falcon/.cargo/config.toml"
    configured = tomllib.loads(config.read_text(encoding="utf-8")).get("env", {})
    seeds = []
    for key in ("FALCON_PHOTO_TEST_DIR", "FALCON_STANDARD_TESTKIT"):
        value = os.environ.get(key) or os.environ.get(key + "_WINDOWS") or configured.get(key + "_WINDOWS")
        if isinstance(value, dict):
            value = value.get("value")
        if not value or not Path(value).is_dir():
            continue
        for item in sorted(Path(value).iterdir()):
            if item.suffix.lower() not in (".jpg", ".jpeg") or not item.is_file():
                continue
            if getattr(item.stat(), "st_file_attributes", 0) & (0x1000 | 0x40000 | 0x400000):
                continue
            with item.open("rb") as handle:
                data = handle.read(2 * 1024 * 1024)
            at = 2
            while at + 4 <= len(data) and data[at] == 255:
                code = data[at + 1]
                if code in (0xDA, 0xD9):
                    break
                length = int.from_bytes(data[at + 2:at + 4], "big")
                if length < 2:
                    break
                body = data[at + 4:at + 2 + length]
                if code == 0xE1 and body.startswith(b"Exif\0\0"):
                    # Avoid editor-authored previews; every seed is validated before use.
                    try:
                        with Image.open(io.BytesIO(data)) as image:
                            software = str(image.getexif().get(305, "")).lower()
                        if not any(s in software for s in ("adobe", "photoshop", "lightroom", "falcon")):
                            seeds.append(body[6:])
                    except Exception:
                        pass
                    break
                at += 2 + length
            if len(seeds) == 3:
                return seeds
    return seeds


def jpeg(image: Image.Image, quality: int = 92) -> bytes:
    output = io.BytesIO()
    image.save(output, "JPEG", quality=quality, subsampling=0)
    return output.getvalue()


def sanitize_tiff(seed: bytes, row: int, preserve_generated_preview: bool = False) -> bytes:
    """Retain directory locations/counts/types and bounded numeric values only.

    Start from zeros rather than removing selected strings: unreachable data, old
    thumbnails, maker notes, unknown blobs, GPS values and all text cannot survive. For an
    existing generated file only, its reachable IFD1 preview is already synthetic.
    Offsets and total length stay unchanged, preserving the benchmark's read shape.
    """
    data = bytearray(len(seed))
    order = "<" if seed[:2] == b"II" else ">"
    u16 = lambda at: struct.unpack_from(order + "H", seed, at)[0]
    u32 = lambda at: struct.unpack_from(order + "I", seed, at)[0]
    data[:8] = seed[:8]
    seen = set()
    sizes = {1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 7: 1, 8: 2, 9: 4, 10: 8, 11: 4, 12: 8, 13: 4}
    numeric = {3, 4, 5, 8, 9, 10, 11, 12, 13}
    stamp = f"2026:06:{1 + row % 28:02d} 12:00:00".encode() + b"\0"

    def directory(at: int, thumbnail: bool = False, gps: bool = False):
        if at in seen or at < 8 or at + 2 > len(seed):
            return
        seen.add(at)
        count = u16(at)
        end = at + 2 + count * 12
        if end + 4 > len(seed):
            return
        data[at:at + 2] = seed[at:at + 2]
        preview_at = preview_len = None
        for i in range(count):
            p = at + 2 + i * 12
            tag, kind, n = u16(p), u16(p + 2), u32(p + 4)
            length = n * sizes.get(kind, 1)
            offset = p + 8 if length <= 4 else u32(p + 8)
            data[p:p + 8] = seed[p:p + 8]
            if length > 4:
                data[p + 8:p + 12] = seed[p + 8:p + 12]
            bounded = offset <= len(seed) and length <= len(seed) - offset
            if bounded and not gps and (kind in numeric or kind == 1 and n <= 16):
                data[offset:offset + length] = seed[offset:offset + length]
            elif bounded and kind == 2 and tag in (0x132, 0x9003, 0x9004) and n >= 20:
                data[offset:offset + 20] = stamp
            if tag in (0x8769, 0x8825, 0xA005) and kind in (4, 13):
                directory(u32(p + 8), gps=tag == 0x8825)
            elif tag == 0x14A and kind in (4, 13) and bounded:
                for j in range(n):
                    directory(u32(offset + j * 4))
            if tag == 0x201 and kind == 4:
                preview_at = u32(p + 8)
            elif tag == 0x202 and kind == 4:
                preview_len = u32(p + 8)
        data[end:end + 4] = seed[end:end + 4]
        if thumbnail and preserve_generated_preview and preview_at is not None and preview_len is not None:
            if preview_at + preview_len <= len(seed):
                data[preview_at:preview_at + preview_len] = seed[preview_at:preview_at + preview_len]
        following = u32(end)
        if following:
            directory(following, True)
    directory(u32(4))
    return bytes(data)


def exif(seed: bytes | None, small: bytes, row: int) -> bytes:
    data = bytearray(sanitize_tiff(seed, row) if seed else b"II*\0\x08\0\0\0\0\0\0\0\0\0")
    order = "<" if data[:2] == b"II" else ">"
    u16 = lambda at: struct.unpack_from(order + "H", data, at)[0]
    u32 = lambda at: struct.unpack_from(order + "I", data, at)[0]
    put = lambda at, value: struct.pack_into(order + "I", data, at, value)
    first = u32(4)
    seen = set()

    def patch(at: int):
        if at in seen or at + 2 > len(data):
            return
        seen.add(at)
        count = u16(at)
        for i in range(count):
            p = at + 2 + i * 12
            if p + 12 > len(data):
                return
            tag, kind, n = u16(p), u16(p + 2), u32(p + 4)
            if tag in (0x8769, 0x8825) and kind == 4:
                patch(u32(p + 8))
            elif tag in (0x132, 0x9003, 0x9004) and kind == 2 and n >= 20:
                offset = u32(p + 8)
                if offset + n <= len(data):
                    stamp = f"2026:06:{1 + row % 28:02d} 12:00:00".encode() + b"\0"
                    data[offset:offset + n] = stamp + bytes(n - 20)
            elif tag in (0x100, 0xA002, 0x101, 0xA003, 0x112):
                value = 1 if tag == 0x112 else W if tag in (0x100, 0xA002) else H
                if kind == 3:
                    struct.pack_into(order + "H", data, p + 8, value)
                elif kind == 4:
                    put(p + 8, value)
    patch(first)
    # Replace the seed's thumbnail directory, preserving the real camera's EXIF structure.
    thumb_ifd = len(data)
    put(first + 2 + u16(first) * 12, thumb_ifd)
    small_at = thumb_ifd + 2 + 3 * 12 + 4
    data += struct.pack(order + "H", 3)
    for tag, kind, value in ((0x103, 3, 6), (0x201, 4, small_at), (0x202, 4, len(small))):
        data += struct.pack(order + "HHI", tag, kind, 1)
        data += struct.pack(order + ("H" if kind == 3 else "I"), value) + (b"\0\0" if kind == 3 else b"")
    data += bytes(4) + small
    body = b"Exif\0\0" + data
    if len(body) > 65533:
        return exif(None, small, row)
    return b"\xff\xe1" + struct.pack(">H", len(body) + 2) + body


def camera_jpeg(main: bytes, seed: bytes | None, small: bytes, preview: bytes, row: int) -> bytes:
    app1 = exif(seed, small, row)
    # MPF TIFF base starts eight bytes after the APP2 marker. Entry 0 is the main image.
    mpf_at = 2 + len(app1)
    index_at = 8 + 2 + 2 * 12 + 4
    tiff = b"II*\0" + struct.pack("<I", 8) + struct.pack("<H", 2)
    tiff += struct.pack("<HHII", 0xB001, 4, 1, 2)
    tiff += struct.pack("<HHII", 0xB002, 7, 32, index_at) + bytes(4)
    main_len = len(main) + len(app1) + 4 + 4 + len(tiff) + 32
    tiff += struct.pack("<IIIHH", 0x20030000, main_len, 0, 0, 0)
    tiff += struct.pack("<IIIHH", 0x00010001, len(preview), main_len - (mpf_at + 8), 0, 0)
    body = b"MPF\0" + tiff
    return main[:2] + app1 + b"\xff\xe2" + struct.pack(">H", len(body) + 2) + body + main[2:] + preview


def raw_container(preview: bytes, row: int) -> bytes:
    # A synthetic TIFF RAW container: pairing/header work is real; sensor developing is out of scope.
    stamp = f"2026:06:{1 + row % 28:02d} 12:00:00".encode() + b"\0"
    n = 8
    exif_at = 8 + 2 + n * 12 + 4
    start = exif_at + 2 + 12 + 4
    entries = [(0x100, 4, W), (0x101, 4, H), (0x103, 3, 6), (0x112, 3, 1),
               (0x132, 2, start), (0x201, 4, start + len(stamp)), (0x202, 4, len(preview)),
               (0x8769, 4, exif_at)]
    out = b"II*\0\x08\0\0\0" + struct.pack("<H", n)
    for tag, kind, value in entries:
        out += struct.pack("<HHI", tag, kind, len(stamp) if kind == 2 else 1)
        out += struct.pack("<H", value) + bytes(2) if kind == 3 else struct.pack("<I", value)
    exif_ifd = struct.pack("<HHHII", 1, 0x9003, 2, len(stamp), start) + bytes(4)
    return out + bytes(4) + exif_ifd + stamp + preview + bytes(20 * 1024 * 1024)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, required=True)
    args = parser.parse_args()
    root = args.root.resolve()
    if root.exists():
        raise RuntimeError("fixture root already exists; choose a new generated root")
    root.mkdir(parents=True)
    (root / MARKER).write_text("generated measure45 fixture; no original pixels\n")
    for child in ("single", "paired"):
        (root / child).mkdir()
    seeds = approved_seeds()
    start = time.monotonic()
    sizes = []
    for row in range(COUNT):
        rng = np.random.default_rng(45000 + row)
        # Several frequency bands plus fine grain keep compressed size/decode cost camera-like.
        coarse = rng.integers(0, 256, (342, 512, 3), dtype=np.uint8)
        base = np.asarray(Image.fromarray(coarse).resize((W, H), Image.Resampling.BICUBIC)).astype(np.int16)
        fine = rng.integers(-25, 26, (H, W, 1), dtype=np.int16)
        base = np.clip(base + fine, 0, 255).astype(np.uint8)
        image = Image.fromarray(base)
        small = jpeg(image.resize((160, 107), Image.Resampling.LANCZOS), 80)
        preview = jpeg(image.resize((1620, 1080), Image.Resampling.LANCZOS), 90)
        output = camera_jpeg(jpeg(image), seeds[row % len(seeds)] if seeds else None, small, preview, row)
        sizes.append(len(output))
        name = f"{row:04d}"
        (root / "single" / (name + ".jpg")).write_bytes(output)
        os.link(root / "single" / (name + ".jpg"), root / "paired" / (name + ".jpg"))
        (root / "paired" / (name + ".cr2")).write_bytes(raw_container(preview, row))
        if (row + 1) % 13 == 0:
            print(json.dumps({"generated": row + 1, "elapsed_s": round(time.monotonic() - start, 2)}), flush=True)
    summary = {"photos": COUNT, "single_files": COUNT, "paired_files": COUNT * 2,
               "dimensions": [W, H], "preview_dimensions": [1620, 1080], "seed_blocks": len(seeds),
               "jpeg_bytes_min": min(sizes), "jpeg_bytes_max": max(sizes), "jpeg_bytes_total": sum(sizes),
               "paired_raw": "synthetic TIFF metadata/preview plus 20MiB sensor stand-in; no RAW developing",
               "os_cache": "warm_after_write; no cache flush", "elapsed_s": round(time.monotonic() - start, 2)}
    (root / "summary.json").write_text(json.dumps(summary, indent=2))
    print(json.dumps(summary), flush=True)


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        # Exception text can include a private source path; print only the class.
        print("fixture generation failed: " + type(error).__name__, file=sys.stderr)
        raise SystemExit(1)
