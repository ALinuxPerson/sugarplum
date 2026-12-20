#!/usr/bin/env python3
# Window list client for sugarplum-windowserver (stdlib only). Runs on the VM or anywhere that can reach the socket.
#
#   sugarplum-vm-window-list.py SOCKET NAME [--timeout S]
#
# Sends OP_WINDOW_LIST (113) with this process's pid and waits for the matching reply, ignoring other ops. NAME
# must be 1-23 bytes of [A-Za-z0-9._-], no leading dot, ending in .json; the compositor writes the list of every
# window, front to back (level, bounds, ordered_in, onscreen, tags, title), into its --screenshot-dir. Prints
# "window list ok N windows name=..." or "window list failed code=N" and exits 0 only on success. The file has the
# fields of the probe's `windows --detail`, see harness/macos-probe/window-diff.py. Exit codes: 0 ok, 1 compositor
# error, 2 usage, 3 timeout or socket error.
import argparse
import os
import re
import socket
import struct
import sys
import time

MAGIC = 0x41515541
OP_WINDOW_LIST = 113
FRAME = struct.Struct("<IIIIiiIIiI24s")
NAME_RE = re.compile(r"^[A-Za-z0-9_-][A-Za-z0-9._-]{0,18}\.json$")
ERRORS = {1: "invalid name", 5: "write failed"}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("socket")
    parser.add_argument("name")
    parser.add_argument("--timeout", type=float, default=10.0)
    args = parser.parse_args()
    if len(args.name.encode()) > 23 or not NAME_RE.match(args.name):
        print("window list: invalid name", file=sys.stderr)
        return 2
    seq = (os.getpid() * 7919 + int(time.time())) & 0x7FFFFFFF
    request = FRAME.pack(MAGIC, OP_WINDOW_LIST, 0, os.getpid(), 0, 0, 0, 0, 0, seq, args.name.encode())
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
                print("window list failed: connection closed", file=sys.stderr)
                return 3
            buf += chunk
            while len(buf) >= FRAME.size:
                magic, op, _wid, _pid, _x, _y, w, h, code, reply_seq, _text = FRAME.unpack(buf[: FRAME.size])
                buf = buf[FRAME.size :]
                if magic != MAGIC or op != OP_WINDOW_LIST or reply_seq != seq:
                    continue
                if code == 0:
                    print(f"window list ok {w} windows name={args.name}")
                    return 0
                print(f"window list failed code={code} ({ERRORS.get(code, 'unknown')}) name={args.name}")
                return 1
    except (socket.timeout, OSError) as error:
        print(f"window list failed: {error or 'timeout'}", file=sys.stderr)
        return 3
    finally:
        client.close()


if __name__ == "__main__":
    sys.exit(main())
