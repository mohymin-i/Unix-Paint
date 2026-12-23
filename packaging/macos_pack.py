#!/usr/bin/env python3
"""Stand-ins for Apple's `lipo` and `iconutil`, so the macOS bundle can be built on Linux.

  macos_pack.py lipo OUT THIN...        join single-architecture Mach-O binaries into a universal one
  macos_pack.py icns OUT SIZE=PNG...    pack PNGs (e.g. 16=icon16.png) into an .icns file
"""
import os
import struct
import sys

# Mach-O 64-bit magic, read little-endian (both Apple targets are little-endian).
MH_MAGIC_64 = 0xFEEDFACF
FAT_MAGIC = 0xCAFEBABE
SLICE_ALIGN = 14  # 16 KiB, the arm64 page size; lipo uses the same for both architectures.


def lipo(out, thins):
    slices = []
    for path in thins:
        data = open(path, "rb").read()
        magic, cputype, cpusubtype = struct.unpack_from("<Iii", data)
        if magic != MH_MAGIC_64:
            sys.exit(f"{path}: not a 64-bit Mach-O file")
        slices.append((cputype, cpusubtype, data))
    if len({s[0] for s in slices}) != len(slices):
        sys.exit("each architecture can only appear once")
    align = 1 << SLICE_ALIGN
    header = struct.pack(">II", FAT_MAGIC, len(slices))
    offset = align  # the header always fits in the first aligned block
    entries, body = b"", b""
    for cputype, cpusubtype, data in slices:
        entries += struct.pack(">iiIII", cputype, cpusubtype, offset, len(data), SLICE_ALIGN)
        body += data + b"\0" * (-len(data) % align)
        offset += len(data) + (-len(data) % align)
    head = header + entries
    with open(out, "wb") as f:
        f.write(head + b"\0" * (align - len(head)) + body)
    os.chmod(out, 0o755)


# PNG-based icns entry types: (pixel size, type). Sizes 32, 64, 256, 512 appear twice
# because the @2x slot of one point size is the 1x slot of the next.
ICNS_TYPES = [
    (16, b"icp4"), (32, b"ic11"), (32, b"icp5"), (64, b"ic12"), (128, b"ic07"),
    (256, b"ic13"), (256, b"ic08"), (512, b"ic14"), (512, b"ic09"), (1024, b"ic10"),
]


def icns(out, specs):
    pngs = {}
    for spec in specs:
        size, path = spec.split("=", 1)
        data = open(path, "rb").read()
        if data[:8] != b"\x89PNG\r\n\x1a\n":
            sys.exit(f"{path}: not a PNG file")
        w, h = struct.unpack_from(">II", data, 16)
        if w != h or w != int(size):
            sys.exit(f"{path}: is {w}x{h}, expected {size}x{size}")
        pngs[int(size)] = data
    chunks = b""
    for size, kind in ICNS_TYPES:
        if size in pngs:
            chunks += kind + struct.pack(">I", 8 + len(pngs[size])) + pngs[size]
    with open(out, "wb") as f:
        f.write(b"icns" + struct.pack(">I", 8 + len(chunks)) + chunks)


if __name__ == "__main__":
    if len(sys.argv) < 4 or sys.argv[1] not in ("lipo", "icns"):
        sys.exit(__doc__)
    (lipo if sys.argv[1] == "lipo" else icns)(sys.argv[2], sys.argv[3:])
