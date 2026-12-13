#!/usr/bin/env python3
"""List image paths in the pinned Big Sur x86_64 cache for Finder diagnostics."""
import struct
from pathlib import Path
from uuid import UUID

cache = Path(__file__).resolve().parents[1] / "media/20G1443/dyld/dyld_shared_cache_x86_64"
with cache.open("rb") as source:
    source.seek(88)
    if UUID(bytes=source.read(16)) != UUID("189a6052-c484-3fd5-80ef-60e6747735c8"):
        raise SystemExit("Unexpected cache UUID")
    source.seek(24)
    offset, count = struct.unpack("<II", source.read(8))
    for index in range(count):
        source.seek(offset + index * 32 + 24)
        source.seek(struct.unpack("<I", source.read(4))[0])
        path, end, _ = source.read(1024).partition(b"\0")
        if not end:
            raise SystemExit("Unterminated cache path")
        print(path.decode())
