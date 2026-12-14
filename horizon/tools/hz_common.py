"""Shared helpers for the 1.19.4 -> 26.3 converters (stdlib only, Python 3.9+).

Scripts run with `python3 -I`, which leaves this folder off sys.path, so each
script inserts its own folder before importing this module.
"""
import json
import os
import shutil
import struct
import zlib

TOOLS = os.path.dirname(os.path.abspath(__file__))
HORIZON = os.path.dirname(TOOLS)
ROOT = os.path.dirname(HORIZON)
SRC = os.path.join(ROOT, "src", "main", "resources")
JAVA = os.path.join(ROOT, "src", "main", "java")
MOD = "dndclasses"

# Block and item ids vanilla renamed between 1.19.4 and 26.3. A data file or
# model naming the old id fails to load.
RENAMED_IDS = {
    "minecraft:grass": "minecraft:short_grass",  # 1.20.3
    "minecraft:scute": "minecraft:turtle_scute",  # 1.20.5
    "minecraft:chain": "minecraft:iron_chain",  # 26.x (copper chains)
}


def rel(path):
    return os.path.relpath(path, ROOT)


def walk(top):
    """Every file under `top`, sorted, as paths relative to `top` (with '/')."""
    out = []
    for dirpath, dirnames, filenames in os.walk(top):
        dirnames.sort()
        for f in sorted(filenames):
            if f == ".DS_Store":
                continue
            p = os.path.join(dirpath, f)
            out.append(os.path.relpath(p, top).replace(os.sep, "/"))
    return sorted(out)


def load(path):
    with open(path, "rb") as fh:
        data = fh.read()
    if data.startswith(b"\xef\xbb\xbf"):
        data = data[3:]
    return json.loads(data.decode("utf-8"))


def dump(path, obj):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(json.dumps(obj, indent=2, ensure_ascii=False))
        fh.write("\n")


def copy(src, dst):
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    shutil.copyfile(src, dst)


def wipe(path):
    if os.path.isdir(path):
        shutil.rmtree(path)
    elif os.path.exists(path):
        os.remove(path)


def renamed_ids(v):
    """`v` with every string that is a renamed vanilla id set to its new name."""
    if isinstance(v, str):
        return RENAMED_IDS.get(v, v)
    if isinstance(v, list):
        return [renamed_ids(x) for x in v]
    if isinstance(v, dict):
        return {k: renamed_ids(x) for k, x in v.items()}
    return v


def png_size(path):
    with open(path, "rb") as fh:
        head = fh.read(24)
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    return struct.unpack(">II", head[16:24])


def write_png(path, width, height, rows):
    """Writes an 8-bit RGBA PNG; `rows` is a list of `height` lists of (r, g, b, a)."""
    raw = bytearray()
    for row in rows:
        raw.append(0)
        for r, g, b, a in row:
            raw.extend((r, g, b, a))

    def chunk(kind, data):
        c = struct.pack(">I", len(data)) + kind + data
        return c + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(bytes(raw), 9))
    png += chunk(b"IEND", b"")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as fh:
        fh.write(png)
