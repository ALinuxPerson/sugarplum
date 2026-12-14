# IOSurface and IOKit

Build: Big Sur `20G1443`, Intel `x86_64`.

## IOSurface client behavior

- `_iosConnectInitalize` looks up `IOSurfaceRoot` and, if it gets nothing, retries with `sleep(1)` up to 241 times. A missing service looks like an app that never draws. **[binary]** **[run]**
- `IOSurfaceRoot` is its own user client: opening it returns the service's port. Darling's `iokitd` dropped its only send right that way, fixed by [a patch](../../patches/darling/src/external/iokitd/0001-iosurfaceroot-keep-service-send-right.patch). **[run]**

## IOSurfaceRoot user client

From an in-process stub that was enough for Apple's WindowServer to allocate and composite surfaces (on `spike/apple-windowserver`, `harness/tools/windowserver-trace.c`). Selector names are our reading of the arguments. **[run]** **[inferred]**

| Selector | Seen | What the stub did |
| --- | --- | --- |
| `0x0` | Serialized property dictionary in | Create; returned a surface record |
| `0x1` | One scalar, the surface ID | Release |
| `0x2` | 12 bytes in, 3936 out | Lock: returned the record |
| `0x3` | 12 bytes in, 4 out | Unlock: returned the seed |
| `0x9` | 52 to 68 bytes in, 4 out | Returned a counter; meaning unknown |
| `0xd` | 24 bytes out | Limits |
| `0x20` | One scalar out | Returned 0 |
| `0x23` | Two scalars in, one out | Not implemented. `CGDisplayCreateImage` stalled on it |

- The `0xd` reply holds row and width alignment masks, maximum width, height and row bytes, and a 16-bit version that must be 1. **[inferred]**
- The surface record the framework accepted starts with the base address and a shared page pointer, then ID (`0x18`), allocation size (`0x1c`), width, height and row bytes (`0x20`–`0x28`), pixel format (`0x30`), bytes per element (`0x40`) and seed (`0x48`). **[run]** **[inferred]**
- Darling's `IOSurfaceRoot` rejects `0xd`. Big Sur's framework then logs a kext version mismatch and `IOSurfaceCreate` returns NULL. **[run]**

## GPU wrangler

- `GPUWranglerOpen` waits forever for the `AppleGPUWrangler` service. `GPUWranglerOpenWithTimeout` bounds the wait. **[binary]**
- A type 0 user client, then selector `0xa0000001` (a version word, `0x47570002`, echoed in place), then `0xa0000004` (wait for publish), satisfied the open. `0xa0000002` followed with 9148 bytes in and out, and accepted an unchanged buffer. **[run]**

## HID

- `IOHIDEventSystemOpen` waits on `com.apple.iohideventsystem`. Faking success lets startup continue, with no input. **[run]**
