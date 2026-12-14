# RunningBoard

Build: Big Sur `20G1443`, Intel `x86_64`. Service: `com.apple.runningboard`.

Everything here was learned by writing [a replacement](../../harness/shims/sugarplum-runningboardd.m) that Apple's Dock and `launchservicesd` accept. It shows what clients accept, not all that Apple's daemon sends. **[run]**

## Encoding

- A request is an XPC dictionary with `rbs_selector` (an Objective-C selector name) and `rbs_argument_0`, …
- A reply puts its result in `return-value`, or an error in `__RBSXPCError__`.
- Objects are XPC dictionaries with a `bsx_class` name and their ivars as keys.
- Objects that need `NSCoding` go in a secure keyed archive stored as `bsx_archive` in the enclosing dictionary, and are referenced by `bsx_index`.
- A message with no selector is a wake-up, not a request.

## Messages

| Selector | Use |
| --- | --- |
| `handshakeWithRequest:` | First message. Returns an `RBSHandshakeResponse` with the caller's process handle |
| `acquireAssertionWithDescriptor:error:` | Returns an `RBSAssertionIdentifier` |
| `async_invalidateAssertionWithIdentifier:` | One way |
| `executeLaunchRequest:identifier:error:` | Launch an app. Returns an `RBSProcessHandle` |
| `void_subscribeToProcessStateChangesWithConfiguration:error:` | Start a monitor |
| `async_unsubscribeFromProcessStateChangesWithIdentifier:` | Stop it |
| `async_observedProcessExitEvents:completion:` | Server to client: a watched process exited |

## Launch requests

The request's `_context` names the app with `_beforeTranslocationBundlePath`, `_bundleIdentifier` or `__overrideExecutablePath`, plus `_arguments`, `__additionalEnvironment`, `_identity` and `_attributes`.

A process handle carries the PID, identity, bundle and a `BSAuditToken`.
