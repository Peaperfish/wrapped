#!/usr/bin/env python3
"""Normalize Wrapped brand master assets and generate platform icons.

Normal usage (reproducible from committed masters in assets/branding/):
    python3 scripts/generate-icons.py

Re-import from raw source PNGs into assets/branding/ and regenerate all outputs:
    python3 scripts/generate-icons.py --import-sources ~/Downloads/wrapped-branding

Pure Python 3 standard library only (no Pillow or third-party packages required).
Uses premultiplied-alpha resampling so transparent edges never pick up halo noise.
On macOS, invokes /usr/bin/iconutil to build dashboard/icons/icon.icns; on other
platforms, writes a standards-compliant multi-resolution ICNS directly.
"""

from __future__ import annotations

import argparse
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BRAND_DIR = ROOT / "assets" / "branding"
DASHBOARD_ICONS = ROOT / "dashboard" / "icons"
MACOS_TRAY_DIR = ROOT / "crates" / "collector" / "assets" / "macos"
WINDOWS_TRAY_DIR = ROOT / "crates" / "collector" / "assets" / "windows"
UI_ASSETS_DIR = ROOT / "dashboard" / "ui" / "src" / "assets"
UI_PUBLIC_DIR = ROOT / "dashboard" / "ui" / "public"

# Canonical master dimensions
MARK_W, MARK_H = 1024, 720
MARK_TARGET_W = 960
APP_SIZE = 1024
WINDOWS_APP_TARGET = 960  # 32 px (3.125%) margin on 1024x1024 for crisp Windows scaling

# Raw source filenames in --import-sources
RAW_SOURCES = {
    "logo-dark.png": "Full-colour Dark backgrounds.png",
    "logo-light.png": "Full-colour Light backgrounds.png",
    "logo-monochrome.png": "Simplified monochrome.png",
    "macos-app-icon.png": "macOS app icon.png",
    "windows-app-icon.png": "Windows app icon.png",
}


class RgbaImage:
    """Simple 8-bit RGBA image stored as a flat bytearray (row-major)."""

    __slots__ = ("width", "height", "data")

    def __init__(self, width: int, height: int, data: bytearray | None = None) -> None:
        self.width = width
        self.height = height
        if data is None:
            self.data = bytearray(width * height * 4)
        else:
            if len(data) != width * height * 4:
                raise ValueError("RGBA buffer length mismatch")
            self.data = data

    def copy(self) -> "RgbaImage":
        return RgbaImage(self.width, self.height, bytearray(self.data))


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def read_png(path: Path) -> RgbaImage:
    raw_file = path.read_bytes()
    if raw_file[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path}: not a PNG file")
    pos = 8
    w = h = 0
    idat = bytearray()
    while pos < len(raw_file):
        length = struct.unpack(">I", raw_file[pos : pos + 4])[0]
        ctype = raw_file[pos + 4 : pos + 8]
        chunk = raw_file[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            w, h, bit_depth, color_type, comp, flt, interlace = struct.unpack(
                ">IIBBBBB", chunk
            )
            if bit_depth != 8 or color_type != 6 or comp != 0 or flt != 0 or interlace != 0:
                raise ValueError(
                    f"{path}: expected 8-bit non-interlaced RGBA PNG, got "
                    f"depth={bit_depth} type={color_type} interlace={interlace}"
                )
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break

    raw = zlib.decompress(bytes(idat))
    stride = w * 4
    out = bytearray(w * h * 4)
    prev = bytes(stride)
    src_idx = 0
    for y in range(h):
        ftype = raw[src_idx]
        src_idx += 1
        row = bytearray(raw[src_idx : src_idx + stride])
        src_idx += stride
        if ftype == 1:
            for i in range(4, stride):
                row[i] = (row[i] + row[i - 4]) & 0xFF
        elif ftype == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif ftype == 3:
            for i in range(stride):
                a = row[i - 4] if i >= 4 else 0
                row[i] = (row[i] + ((a + prev[i]) >> 1)) & 0xFF
        elif ftype == 4:
            for i in range(stride):
                a = row[i - 4] if i >= 4 else 0
                b = prev[i]
                c = prev[i - 4] if i >= 4 else 0
                row[i] = (row[i] + _paeth(a, b, c)) & 0xFF
        elif ftype != 0:
            raise ValueError(f"{path}: unsupported PNG filter {ftype}")
        out[y * stride : (y + 1) * stride] = row
        prev = row
    return RgbaImage(w, h, out)


def _png_chunk(ctype: bytes, payload: bytes) -> bytes:
    crc = zlib.crc32(ctype)
    crc = zlib.crc32(payload, crc) & 0xFFFFFFFF
    return struct.pack(">I", len(payload)) + ctype + payload + struct.pack(">I", crc)


def encode_png(img: RgbaImage) -> bytes:
    """Encode an RgbaImage as an optimized 8-bit RGBA PNG (zeroing RGB where alpha==0)."""
    w, h, data = img.width, img.height, img.data
    stride = w * 4
    # Use PNG Sub filter (type 1) or Up filter (type 2) per row by minimum sum of abs deltas.
    raw = bytearray()
    prev = bytes(stride)
    for y in range(h):
        row = bytearray(data[y * stride : (y + 1) * stride])
        # Guarantee zeroed RGB on fully transparent pixels for clean compression & zero halo.
        for i in range(0, stride, 4):
            if row[i + 3] == 0:
                row[i] = 0
                row[i + 1] = 0
                row[i + 2] = 0
        # Evaluate None (0), Sub (1), Up (2) quickly
        sub = bytearray(stride)
        up = bytearray(stride)
        s0 = s1 = s2 = 0
        for i in range(stride):
            v = row[i]
            s0 += v if v < 128 else 256 - v
            a = row[i - 4] if i >= 4 else 0
            d1 = (v - a) & 0xFF
            sub[i] = d1
            s1 += d1 if d1 < 128 else 256 - d1
            d2 = (v - prev[i]) & 0xFF
            up[i] = d2
            s2 += d2 if d2 < 128 else 256 - d2
        if s1 <= s0 and s1 <= s2:
            raw.append(1)
            raw.extend(sub)
        elif s2 <= s0:
            raw.append(2)
            raw.extend(up)
        else:
            raw.append(0)
            raw.extend(row)
        prev = row

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    compressed = zlib.compress(bytes(raw), level=9)
    return (
        b"\x89PNG\r\n\x1a\n"
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"IDAT", compressed)
        + _png_chunk(b"IEND", b"")
    )


def write_png(path: Path, img: RgbaImage) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(encode_png(img))


def clean_alpha_noise(img: RgbaImage, min_alpha: int = 6) -> RgbaImage:
    """Remove low-alpha background-removal residue and zero RGB on transparent pixels."""
    out = img.copy()
    d = out.data
    for i in range(0, len(d), 4):
        if d[i + 3] < min_alpha:
            d[i] = 0
            d[i + 1] = 0
            d[i + 2] = 0
            d[i + 3] = 0
    return out


def recolor_monochrome(img: RgbaImage, r: int, g: int, b: int) -> RgbaImage:
    """Keep exact alpha silhouette and set every visible pixel to a uniform solid RGB."""
    out = img.copy()
    d = out.data
    for i in range(0, len(d), 4):
        if d[i + 3] > 0:
            d[i] = r
            d[i + 1] = g
            d[i + 2] = b
        else:
            d[i] = 0
            d[i + 1] = 0
            d[i + 2] = 0
    return out


def alpha_bbox(img: RgbaImage, threshold: int = 8) -> tuple[int, int, int, int]:
    """Return inclusive (minx, miny, maxx, maxy) of pixels with alpha >= threshold."""
    w, h, d = img.width, img.height, img.data
    minx, miny, maxx, maxy = w, h, -1, -1
    for y in range(h):
        row_off = y * w * 4
        for x in range(w):
            if d[row_off + x * 4 + 3] >= threshold:
                if x < minx:
                    minx = x
                if x > maxx:
                    maxx = x
                if y < miny:
                    miny = y
                if y > maxy:
                    maxy = y
    if maxx < minx:
        raise ValueError("image has no visible pixels")
    return minx, miny, maxx, maxy


def crop(img: RgbaImage, x0: int, y0: int, x1: int, y1: int) -> RgbaImage:
    """Crop inclusive (x0, y0) .. (x1, y1)."""
    cw = x1 - x0 + 1
    ch = y1 - y0 + 1
    out = RgbaImage(cw, ch)
    src_stride = img.width * 4
    dst_stride = cw * 4
    for y in range(ch):
        so = (y0 + y) * src_stride + x0 * 4
        do = y * dst_stride
        out.data[do : do + dst_stride] = img.data[so : so + dst_stride]
    return out


def _lanczos(x: float, a: float = 3.0) -> float:
    if x == 0.0:
        return 1.0
    ax = abs(x)
    if ax >= a:
        return 0.0
    px = math.pi * x
    return (math.sin(px) / px) * (math.sin(px / a) / (px / a))


def _resample_weights(src_len: int, dst_len: int, a: float = 3.0) -> list[list[tuple[int, float]]]:
    scale = src_len / dst_len
    support = a * max(1.0, scale)
    inv_scale = 1.0 / max(1.0, scale)
    table: list[list[tuple[int, float]]] = []
    for dst in range(dst_len):
        center = (dst + 0.5) * scale - 0.5
        left = max(0, int(math.floor(center - support)))
        right = min(src_len - 1, int(math.ceil(center + support)))
        entries: list[tuple[int, float]] = []
        total = 0.0
        for src in range(left, right + 1):
            w = _lanczos((src - center) * inv_scale, a)
            if w != 0.0:
                entries.append((src, w))
                total += w
        if total != 0.0:
            inv_t = 1.0 / total
            entries = [(idx, wt * inv_t) for idx, wt in entries]
        table.append(entries)
    return table


def _box_halve(img: RgbaImage) -> RgbaImage:
    """Fast exact 2x premultiplied-alpha box downsample (halves even dimensions)."""
    w2 = img.width // 2
    h2 = img.height // 2
    out = RgbaImage(w2, h2)
    sd = img.data
    dd = out.data
    s_stride = img.width * 4
    for y in range(h2):
        r0 = (y * 2) * s_stride
        r1 = r0 + s_stride
        do = y * w2 * 4
        for x in range(w2):
            i0 = r0 + x * 8
            i1 = i0 + 4
            i2 = r1 + x * 8
            i3 = i2 + 4
            a0, a1, a2, a3 = sd[i0 + 3], sd[i1 + 3], sd[i2 + 3], sd[i3 + 3]
            asum = a0 + a1 + a2 + a3
            if asum == 0:
                continue
            r = (sd[i0] * a0 + sd[i1] * a1 + sd[i2] * a2 + sd[i3] * a3 + (asum >> 1)) // asum
            g = (
                sd[i0 + 1] * a0
                + sd[i1 + 1] * a1
                + sd[i2 + 1] * a2
                + sd[i3 + 1] * a3
                + (asum >> 1)
            ) // asum
            b = (
                sd[i0 + 2] * a0
                + sd[i1 + 2] * a1
                + sd[i2 + 2] * a2
                + sd[i3 + 2] * a3
                + (asum >> 1)
            ) // asum
            a = (asum + 2) >> 2
            oi = do + x * 4
            dd[oi] = r if r <= 255 else 255
            dd[oi + 1] = g if g <= 255 else 255
            dd[oi + 2] = b if b <= 255 else 255
            dd[oi + 3] = a if a <= 255 else 255
    return out


def resize_rgba(img: RgbaImage, dst_w: int, dst_h: int) -> RgbaImage:
    """High-quality separable premultiplied-alpha Lanczos-3 resize."""
    if img.width == dst_w and img.height == dst_h:
        return img.copy()

    # Pre-halve cleanly while source is > 2.5x destination (fast + anti-aliased)
    cur = img
    while cur.width >= dst_w * 2 and cur.height >= dst_h * 2 and cur.width % 2 == 0 and cur.height % 2 == 0:
        cur = _box_halve(cur)
        if cur.width == dst_w and cur.height == dst_h:
            return cur

    sw, sh = cur.width, cur.height
    sd = cur.data

    # Horizontal pass -> float premultiplied buffer (dst_w x sh x 4)
    wx = _resample_weights(sw, dst_w)
    tmp = [0.0] * (dst_w * sh * 4)
    for y in range(sh):
        srow = y * sw * 4
        trow = y * dst_w * 4
        for dx in range(dst_w):
            pr = pg = pb = pa = 0.0
            for sx, wt in wx[dx]:
                si = srow + sx * 4
                a = sd[si + 3]
                if a:
                    af = a * (1.0 / 255.0)
                    wa = wt * af
                    pr += sd[si] * wa
                    pg += sd[si + 1] * wa
                    pb += sd[si + 2] * wa
                    pa += wa
            ti = trow + dx * 4
            tmp[ti] = pr
            tmp[ti + 1] = pg
            tmp[ti + 2] = pb
            tmp[ti + 3] = pa

    # Vertical pass -> un-premultiplied 8-bit RGBA
    wy = _resample_weights(sh, dst_h)
    out = RgbaImage(dst_w, dst_h)
    dd = out.data
    t_stride = dst_w * 4
    for dy in range(dst_h):
        drow = dy * t_stride
        weights = wy[dy]
        for dx in range(dst_w):
            pr = pg = pb = pa = 0.0
            dx4 = dx * 4
            for sy, wt in weights:
                ti = sy * t_stride + dx4
                pr += tmp[ti] * wt
                pg += tmp[ti + 1] * wt
                pb += tmp[ti + 2] * wt
                pa += tmp[ti + 3] * wt
            di = drow + dx4
            if pa <= 0.00196:  # < 0.5 / 255
                continue
            a_clamped = 1.0 if pa > 1.0 else pa
            inv_a = 1.0 / pa
            r = int(round(pr * inv_a))
            g = int(round(pg * inv_a))
            b = int(round(pb * inv_a))
            a = int(round(a_clamped * 255.0))
            dd[di] = 0 if r < 0 else (255 if r > 255 else r)
            dd[di + 1] = 0 if g < 0 else (255 if g > 255 else g)
            dd[di + 2] = 0 if b < 0 else (255 if b > 255 else b)
            dd[di + 3] = 0 if a < 0 else (255 if a > 255 else a)
    return out


def composite_centered(fg: RgbaImage, canvas_w: int, canvas_h: int) -> RgbaImage:
    """Place fg centered on a transparent canvas_w x canvas_h image."""
    out = RgbaImage(canvas_w, canvas_h)
    ox = (canvas_w - fg.width) // 2
    oy = (canvas_h - fg.height) // 2
    fg_stride = fg.width * 4
    out_stride = canvas_w * 4
    for y in range(fg.height):
        dy = oy + y
        if dy < 0 or dy >= canvas_h:
            continue
        so = y * fg_stride
        do = dy * out_stride + ox * 4
        out.data[do : do + fg_stride] = fg.data[so : so + fg_stride]
    return out


def fit_in_box(img: RgbaImage, canvas_w: int, canvas_h: int, max_w: int, max_h: int) -> RgbaImage:
    """Trim img to its visible bbox, scale to fit inside max_w x max_h, and center."""
    x0, y0, x1, y1 = alpha_bbox(img, threshold=8)
    trimmed = crop(img, x0, y0, x1, y1)
    scale = min(max_w / trimmed.width, max_h / trimmed.height)
    tw = max(1, int(round(trimmed.width * scale)))
    th = max(1, int(round(trimmed.height * scale)))
    resized = resize_rgba(trimmed, tw, th)
    return composite_centered(resized, canvas_w, canvas_h)


def encode_ico_dib(img: RgbaImage) -> bytes:
    """Encode an RgbaImage as a 32-bit BGRA ICO DIB (BITMAPINFOHEADER + XOR + AND)."""
    w, h, d = img.width, img.height, img.data
    # BITMAPINFOHEADER: height is 2*h (XOR + AND masks)
    header = struct.pack(
        "<IIIHHIIIIII",
        40,  # biSize
        w,  # biWidth
        h * 2,  # biHeight
        1,  # biPlanes
        32,  # biBitCount
        0,  # biCompression (BI_RGB)
        w * h * 4,  # biSizeImage
        0,
        0,
        0,
        0,
    )
    xor_buf = bytearray(w * h * 4)
    and_stride = ((w + 31) // 32) * 4
    and_buf = bytearray(and_stride * h)
    for y in range(h):
        sy = h - 1 - y  # bottom-up
        srow = sy * w * 4
        drow = y * w * 4
        arow = y * and_stride
        for x in range(w):
            si = srow + x * 4
            di = drow + x * 4
            a = d[si + 3]
            xor_buf[di] = d[si + 2]  # B
            xor_buf[di + 1] = d[si + 1]  # G
            xor_buf[di + 2] = d[si]  # R
            xor_buf[di + 3] = a  # A
            if a == 0:
                and_buf[arow + (x >> 3)] |= 0x80 >> (x & 7)
    return header + bytes(xor_buf) + bytes(and_buf)


def write_ico(path: Path, frames: list[RgbaImage]) -> None:
    """Write a multi-resolution Windows ICO (32-bit DIB for <=128, PNG for 256)."""
    blobs: list[tuple[int, int, bytes]] = []
    for img in frames:
        if img.width >= 256 or img.height >= 256:
            blob = encode_png(img)
        else:
            blob = encode_ico_dib(img)
        blobs.append((img.width, img.height, blob))

    header = struct.pack("<HHH", 0, 1, len(blobs))
    offset = 6 + 16 * len(blobs)
    entries = bytearray()
    for w, h, blob in blobs:
        entries.extend(
            struct.pack(
                "<BBBBHHII",
                0 if w >= 256 else w,
                0 if h >= 256 else h,
                0,  # color count
                0,  # reserved
                1,  # planes
                32,  # bpp
                len(blob),
                offset,
            )
        )
        offset += len(blob)

    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("wb") as f:
        f.write(header)
        f.write(entries)
        for _, _, blob in blobs:
            f.write(blob)


def write_icns(path: Path, master: RgbaImage) -> None:
    """Write a multi-resolution macOS ICNS using iconutil on macOS or direct ICNS fallback."""
    sizes = [16, 32, 64, 128, 256, 512, 1024]
    rendered = {s: resize_rgba(master, s, s) for s in sizes}
    path.parent.mkdir(parents=True, exist_ok=True)

    iconutil = shutil.which("iconutil")
    if sys.platform == "darwin" and iconutil:
        with tempfile.TemporaryDirectory(prefix="wrapped-icns-") as tmp:
            iconset = Path(tmp) / "Wrapped.iconset"
            iconset.mkdir()
            mapping = {
                "icon_16x16.png": 16,
                "icon_16x16@2x.png": 32,
                "icon_32x32.png": 32,
                "icon_32x32@2x.png": 64,
                "icon_128x128.png": 128,
                "icon_128x128@2x.png": 256,
                "icon_256x256.png": 256,
                "icon_256x256@2x.png": 512,
                "icon_512x512.png": 512,
                "icon_512x512@2x.png": 1024,
            }
            for fname, sz in mapping.items():
                write_png(iconset / fname, rendered[sz])
            subprocess.run(
                [iconutil, "-c", "icns", str(iconset), "-o", str(path)],
                check=True,
            )
            return

    # Cross-platform fallback: PNG-based Apple ICNS chunks
    chunks = bytearray()
    ostypes = [
        (b"icp4", 16),
        (b"ic11", 32),
        (b"icp5", 32),
        (b"ic12", 64),
        (b"ic07", 128),
        (b"ic13", 256),
        (b"ic08", 256),
        (b"ic14", 512),
        (b"ic09", 512),
        (b"ic10", 1024),
    ]
    for tag, sz in ostypes:
        png = encode_png(rendered[sz])
        chunks.extend(tag + struct.pack(">I", len(png) + 8) + png)
    path.write_bytes(b"icns" + struct.pack(">I", len(chunks) + 8) + bytes(chunks))


def import_raw_sources(src_dir: Path) -> None:
    """Clean and normalize the raw 2048x2048 brand exports into assets/branding/."""
    BRAND_DIR.mkdir(parents=True, exist_ok=True)
    for out_name, src_name in RAW_SOURCES.items():
        src_path = src_dir / src_name
        if not src_path.is_file():
            raise FileNotFoundError(f"missing source asset: {src_path}")
        raw = clean_alpha_noise(read_png(src_path), min_alpha=6)

        if out_name in ("logo-dark.png", "logo-light.png"):
            norm = fit_in_box(raw, MARK_W, MARK_H, MARK_TARGET_W, MARK_H - 64)
        elif out_name == "logo-monochrome.png":
            mono = recolor_monochrome(raw, 0, 0, 0)
            norm = fit_in_box(mono, MARK_W, MARK_H, MARK_TARGET_W, MARK_H - 64)
            norm = recolor_monochrome(norm, 0, 0, 0)
        elif out_name == "macos-app-icon.png":
            # Exact 2:1 clean downscale preserves the designer's centered squircle padding
            # (854x854 on 1024x1024, 83.4% fill) with zero stray outer pixels.
            norm = resize_rgba(raw, APP_SIZE, APP_SIZE)
        elif out_name == "windows-app-icon.png":
            # Normalize Windows rounded-square icon to 960x960 inside 1024x1024 (3.125% margin)
            # so small Explorer/taskbar icons at 16/24/32 px stay crisp and properly weighted.
            norm = fit_in_box(raw, APP_SIZE, APP_SIZE, WINDOWS_APP_TARGET, WINDOWS_APP_TARGET)
        else:
            raise AssertionError(out_name)

        out_path = BRAND_DIR / out_name
        write_png(out_path, norm)
        print(f"normalized {out_path.relative_to(ROOT)} ({norm.width}x{norm.height}, {out_path.stat().st_size} B)")


def generate_all() -> None:
    """Generate every platform icon and UI asset from committed assets/branding/ masters."""
    macos_master = read_png(BRAND_DIR / "macos-app-icon.png")
    windows_master = read_png(BRAND_DIR / "windows-app-icon.png")
    mono_master = read_png(BRAND_DIR / "logo-monochrome.png")
    dark_master = read_png(BRAND_DIR / "logo-dark.png")
    light_master = read_png(BRAND_DIR / "logo-light.png")

    # 1. macOS & Tauri icons (dashboard/icons/)
    write_icns(DASHBOARD_ICONS / "icon.icns", macos_master)
    for fname, sz in [
        ("32x32.png", 32),
        ("128x128.png", 128),
        ("128x128@2x.png", 256),
        ("icon.png", 512),
    ]:
        write_png(DASHBOARD_ICONS / fname, resize_rgba(macos_master, sz, sz))

    # 2. Multi-resolution Windows ICO (dashboard/icons/icon.ico)
    ico_sizes = [16, 24, 32, 48, 64, 128, 256]
    ico_frames = [resize_rgba(windows_master, s, s) for s in ico_sizes]
    write_ico(DASHBOARD_ICONS / "icon.ico", ico_frames)

    # 3. macOS menu bar template images (22x18 pt logical: 22x18 @1x, 44x36 @2x)
    # Using a 22x18 pt canvas keeps the 1.47:1 folded-ribbon W at ~13.6 pt tall,
    # matching standard macOS menu bar glyphs without clipping.
    mb_1x = recolor_monochrome(fit_in_box(mono_master, 22, 18, 20, 14), 0, 0, 0)
    mb_2x = recolor_monochrome(fit_in_box(mono_master, 44, 36, 40, 28), 0, 0, 0)
    write_png(MACOS_TRAY_DIR / "menubar-template.png", mb_1x)
    write_png(MACOS_TRAY_DIR / "menubar-template@2x.png", mb_2x)

    # 4. Windows system tray monochrome icons (dark ink for light taskbar, white for dark taskbar)
    # Exact 16, 24, and 32 px variants for 100%, 150%, and 200% DPI scaling.
    for sz, inner in [(16, 16), (24, 22), (32, 30)]:
        base = fit_in_box(mono_master, sz, sz, inner, inner)
        write_png(WINDOWS_TRAY_DIR / f"tray-light-{sz}.png", recolor_monochrome(base, 0, 0, 0))
        write_png(WINDOWS_TRAY_DIR / f"tray-dark-{sz}.png", recolor_monochrome(base, 255, 255, 255))

    # 5. Dashboard UI compact full-colour marks (128x90, crisp at >4x Retina for 18px header)
    write_png(UI_ASSETS_DIR / "brand-dark.png", resize_rgba(dark_master, 128, 90))
    write_png(UI_ASSETS_DIR / "brand-light.png", resize_rgba(light_master, 128, 90))
    write_png(UI_PUBLIC_DIR / "favicon.png", resize_rgba(macos_master, 32, 32))

    # Report sizes
    outputs = [
        DASHBOARD_ICONS / "icon.icns",
        DASHBOARD_ICONS / "icon.ico",
        DASHBOARD_ICONS / "icon.png",
        DASHBOARD_ICONS / "128x128@2x.png",
        DASHBOARD_ICONS / "128x128.png",
        DASHBOARD_ICONS / "32x32.png",
        MACOS_TRAY_DIR / "menubar-template.png",
        MACOS_TRAY_DIR / "menubar-template@2x.png",
        WINDOWS_TRAY_DIR / "tray-light-16.png",
        WINDOWS_TRAY_DIR / "tray-light-24.png",
        WINDOWS_TRAY_DIR / "tray-light-32.png",
        WINDOWS_TRAY_DIR / "tray-dark-16.png",
        WINDOWS_TRAY_DIR / "tray-dark-24.png",
        WINDOWS_TRAY_DIR / "tray-dark-32.png",
        UI_ASSETS_DIR / "brand-dark.png",
        UI_ASSETS_DIR / "brand-light.png",
        UI_PUBLIC_DIR / "favicon.png",
    ]
    for p in outputs:
        print(f"generated  {p.relative_to(ROOT)} ({p.stat().st_size} B)")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--import-sources",
        type=Path,
        help="Directory containing the raw exported brand PNGs to normalize into assets/branding/",
    )
    args = parser.parse_args()
    if args.import_sources is not None:
        import_raw_sources(args.import_sources.expanduser().resolve())
    generate_all()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
