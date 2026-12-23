# Unix sockets

Seen on the Mac we develop on (macOS 27.2.1, `26B131`, arm64), not on Big Sur and not on Darling, so nothing here has one of the usual tags. It is not known whether Big Sur `20G1443` does the same.

## `shutdown` does not always end another thread's `read`

- When `shutdown(SHUT_RDWR)` lands just as another thread starts a `read` on a duplicate of the same socket, it returns 0 but sometimes never wakes that `read`: 17 of 30,000 tries in a standalone C probe.
- It is far rarer for a `read` that is already waiting, but not impossible: we saw none in 16,605 tries after a 2 ms wait, and others measured 1 in 1.28 million after 200 µs (below).
- Nothing on our side ends the stuck `read`: a second `shutdown` fails with `ENOTCONN`, and `SO_RCVTIMEO` does not fire. Only the peer closing its end does.
- Waiting in `poll` on the socket and on a pipe, and closing the pipe's write end to stop the wait, with no `shutdown`, never hung (291,270 tries). The presenter of `sugarplum-layer-readback` ends its reader thread this way ([`presenter.rs`](../../crates/layer-readback/src/presenter.rs)).

Other projects report the same, by their own measurements and not ours: [fiber #1891](https://github.com/aakshintala/fiber/issues/1891), [bravebot #3634](https://github.com/brave/bravebot/issues/3634) (the 1 in 1.28 million, on Darwin 25.6.0) and [Sprite #79](https://github.com/HundredBillion/Sprite/issues/79). They also lost wakeups when the peer called `shutdown`, for both directions or only for writing, but none when the descriptors were closed instead, and none on Linux. We found no statement from Apple.

## `/dev/fd` can miss an open descriptor

While other processes read `/dev/fd` as well, `stat` of `/dev/fd/N` sometimes fails with `EBADF` for a descriptor that is open: about 1 in 40 with 12 processes at it, and never in 20,000 listings by one process alone. Trying again gave the right answer within 4 retries in 240,000 listings, so code that counts descriptors this way has to retry.
