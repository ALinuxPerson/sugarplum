#!/usr/bin/env python3
# Synthetic IPC client for a4d-windowserver (stdlib only): one 320x200 window with four coloured quadrants.
#
#   aqua-vm-test-window.py SOCKET [--seconds S] [--log FILE]
#
# Uses its own pid and wid 1. Writes /tmp/aqua-win-<pid>-1.shm (ARGB8888, red top left, green top right,
# blue bottom left, yellow bottom right), then sends OP_CREATE at (200,150), OP_TITLE "A4D Test", OP_ORDER
# arg0=1 and OP_FLUSH (arg0 = stride). Logs every received OP_POINTER_* / OP_KEYBOARD_KEY / OP_APP_ACTIVATE as
# a timestamped line to stdout and FILE, for example
#   12:00:01.234 OP_POINTER_BUTTON wid=1 x=360 y=250 code=0x110 pressed=1
#   12:00:01.300 OP_KEYBOARD_KEY wid=1 x=360 y=250 code=38 pressed=1
# Removes the shm file and exits on timeout (default 120 s), SIGTERM or SIGINT.
import argparse
import datetime
import os
import select
import signal
import socket
import struct
import sys
import time

MAGIC = 0x41515541
FRAME = struct.Struct("<IIIIiiIIiI24s")
OP_CREATE, OP_ORDER, OP_TITLE, OP_FLUSH = 1, 4, 5, 6
OP_NAMES = {100: "OP_POINTER_MOTION", 101: "OP_POINTER_BUTTON", 102: "OP_KEYBOARD_KEY", 103: "OP_APP_ACTIVATE"}
WIDTH, HEIGHT, WID = 320, 200, 1
POS = (200, 150)
COLORS = {  # (B, G, R, A) bytes of an opaque ARGB8888 little-endian pixel
    (0, 0): (0, 0, 255, 255),
    (1, 0): (0, 255, 0, 255),
    (0, 1): (255, 0, 0, 255),
    (1, 1): (0, 255, 255, 255),
}


def pattern():
    rows = []
    for y in range(HEIGHT):
        row = b"".join(bytes(COLORS[(int(x >= WIDTH // 2), int(y >= HEIGHT // 2))]) for x in range(WIDTH))
        rows.append(row)
    return b"".join(rows)


def frame(op, pid, x=0, y=0, w=0, h=0, arg0=0, seq=0, text=b""):
    return FRAME.pack(MAGIC, op, WID, pid, x, y, w, h, arg0, seq, text)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("socket")
    parser.add_argument("--seconds", type=float, default=120.0)
    parser.add_argument("--log")
    args = parser.parse_args()
    pid = os.getpid()
    log = open(args.log, "a", buffering=1) if args.log else None

    def say(message):
        line = f"{datetime.datetime.now().strftime('%H:%M:%S.%f')[:-3]} {message}"
        print(line, flush=True)
        if log:
            log.write(line + "\n")

    shm = f"/tmp/aqua-win-{pid}-{WID}.shm"
    stop = []
    signal.signal(signal.SIGTERM, lambda *_: stop.append("SIGTERM"))
    signal.signal(signal.SIGINT, lambda *_: stop.append("SIGINT"))
    with open(shm, "wb") as backing:
        backing.write(pattern())
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        client.connect(args.socket)
        say(f"test window pid={pid} shm={shm}")
        client.sendall(frame(OP_CREATE, pid, POS[0], POS[1], WIDTH, HEIGHT))
        client.sendall(frame(OP_TITLE, pid, text=b"A4D Test"))
        client.sendall(frame(OP_ORDER, pid, arg0=1))
        client.sendall(frame(OP_FLUSH, pid, POS[0], POS[1], WIDTH, HEIGHT, WIDTH * 4, 1))
        say("flush sent")
        end = time.monotonic() + args.seconds
        buf = b""
        while not stop and time.monotonic() < end:
            ready, _, _ = select.select([client], [], [], 0.2)
            if not ready:
                continue
            chunk = client.recv(4096)
            if not chunk:
                say("compositor closed the connection")
                break
            buf += chunk
            while len(buf) >= FRAME.size:
                magic, op, wid, _pid, x, y, w, _h, arg0, _seq, _text = FRAME.unpack(buf[: FRAME.size])
                buf = buf[FRAME.size :]
                if magic != MAGIC or op not in OP_NAMES:
                    continue
                if op == 101:
                    say(f"{OP_NAMES[op]} wid={wid} x={x} y={y} code={w:#x} pressed={arg0}")
                elif op == 102:
                    say(f"{OP_NAMES[op]} wid={wid} x={x} y={y} code={w} pressed={arg0}")
                elif op == 103:
                    say(f"{OP_NAMES[op]} active={arg0}")
                else:
                    say(f"{OP_NAMES[op]} wid={wid} x={x} y={y}")
        say(f"exiting reason={stop[0] if stop else 'timeout'}")
    finally:
        client.close()
        try:
            os.unlink(shm)
        except FileNotFoundError:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
