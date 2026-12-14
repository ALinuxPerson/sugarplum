#!/usr/bin/env python3
# Screenshot client for sugarplum-windowserver (stdlib only). Runs on the VM or anywhere that can reach the socket.
#
#   sugarplum-vm-screenshot.py SOCKET NAME [--cursor] [--output] [--timeout S]
#
# Sends OP_SCREENSHOT (105) with this process's pid and waits for the matching reply, ignoring other ops
# such as OP_KEYBOARD_LAYOUT. NAME must be 1-23 bytes of [A-Za-z0-9._-], no leading dot, ending in .png; the
# compositor writes it into its --screenshot-dir. --cursor draws the cursor (desktop mode), --output captures
# the scanout buffer including letterbox (drm backend only). Prints "screenshot ok WxH" or
# "screenshot failed code=N" and exits 0 only on success. Exit codes: 0 ok, 1 compositor error, 2 usage, 3 timeout or socket error.
import argparse
import os
import re
import socket
import struct
import sys
import time

MAGIC = 0x41515541
OP_SCREENSHOT = 105
FRAME = struct.Struct("<IIIIiiIIiI24s")
FLAG_CURSOR = 1
FLAG_OUTPUT = 2
NAME_RE = re.compile(r"^[A-Za-z0-9_-][A-Za-z0-9._-]{0,18}\.png$")
ERRORS = {1: "invalid name", 2: "unsupported mode", 3: "session inactive", 4: "render failed", 5: "write failed"}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("socket")
    parser.add_argument("name")
    parser.add_argument("--cursor", action="store_true")
    parser.add_argument("--output", action="store_true")
    parser.add_argument("--timeout", type=float, default=10.0)
    args = parser.parse_args()
    if len(args.name.encode()) > 23 or not NAME_RE.match(args.name):
        print("screenshot: invalid name", file=sys.stderr)
        return 2
    flags = (FLAG_CURSOR if args.cursor else 0) | (FLAG_OUTPUT if args.output else 0)
    seq = (os.getpid() * 7919 + int(time.time())) & 0x7FFFFFFF
    request = FRAME.pack(MAGIC, OP_SCREENSHOT, 0, os.getpid(), 0, 0, 0, 0, flags, seq, args.name.encode())
    deadline = time.monotonic() + args.timeout
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        client.settimeout(args.timeout)
        client.connect(args.socket)
        client.sendall(request)
        buf = b""
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise socket.timeout
            client.settimeout(remaining)
            chunk = client.recv(4096)
            if not chunk:
                print("screenshot failed: connection closed", file=sys.stderr)
                return 3
            buf += chunk
            while len(buf) >= FRAME.size:
                magic, op, _wid, _pid, _x, _y, w, h, code, reply_seq, _text = FRAME.unpack(buf[: FRAME.size])
                buf = buf[FRAME.size :]
                if magic != MAGIC or op != OP_SCREENSHOT or reply_seq != seq:
                    continue
                if code == 0:
                    print(f"screenshot ok {w}x{h} name={args.name}")
                    return 0
                print(f"screenshot failed code={code} ({ERRORS.get(code, 'unknown')}) name={args.name}")
                return 1
    except (socket.timeout, OSError) as error:
        print(f"screenshot failed: {error or 'timeout'}", file=sys.stderr)
        return 3
    finally:
        client.close()


if __name__ == "__main__":
    sys.exit(main())
