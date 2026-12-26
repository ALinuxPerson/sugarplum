//! Big Sur WindowServer's Mach (MIG) protocol: message layouts, the server's routine table, request
//! validation, and typed requests and replies for the routines that are decoded so far.
//!
//! The parts are crates of their own, one for each group of routines and `sugarplum-skylight-protocol-base` for what they
//! share. This crate has them all under the names below and adds [`request`], so what needs more than one group depends
//! on this one.
//!
//! Apple's SkyLight talks to WindowServer with MIG messages: a request id picks a routine, and the stub in
//! WindowServer checks the request's size and shape before it runs. This crate has no I/O and no state.
//!
//! - [`message`]: the layout of a forwarded Mach message (header, descriptors, NDR record), a builder for
//!   one, and the 36-byte MIG error reply.
//! - [`body`]: the fields of a message body: a reader that follows the stubs' rules and the matching methods of the
//!   message builder, and the codecs that lay out a request's fields.
//! - [`fields`] and [`replies`]: the types of fields and the replies that several of the groups below use.
//! - [`routine`]: the 656 routines of the Big Sur `20G1443` server (generated from
//!   `config/skylight-mig/20G1443.tsv`), which port kind serves which subsystem, and the generic size and
//!   shape check every stub makes.
//! - [`handshake`]: the typed requests and replies of the connection handshake, with their layouts.
//! - [`session`]: the typed session-port routines (notification interests, applications, the front process, the Dock's place,
//!   devices, and the questions answered from state).
//! - [`displays`]: the typed questions about the displays, and the seed of their configuration. [`displays::display_state`]
//!   is the state of the displays `GetDisplaySystemState` returns.
//! - [`shmem`]: the routines that return the shared pages Apple's client maps.
//! - [`window`]: the typed window routines (creation, shape, level, tags, properties, ordering, window lists).
//! - [`menu_bar`]: the typed routines about the menu bar: `SetMenuBars`, an app's own, and the questions about the bar.
//! - [`connection`]: the typed connection-level routines (events, hot keys, cursors, structural regions, properties,
//!   color spaces). [`connection::event_stream`] is the event stream `GetPortStreamOutofline` returns (events
//!   and notifications as typed records).
//! - [`spaces`]: the typed routines about Spaces and managed displays, and the list of a Space's windows.
//! - [`status_bar`]: the typed questions about the status items in the menu bar.
//! - [`transaction`]: `TransactionCommitAsync` and the packed list of operations in it.
//! - [`surface`]: the routines of a window's surfaces, the layers of a window that show something of their own.
//! - [`backing`]: the routines of a window's backing (the memory a client draws into, and what it flushes).
//! - [`formats`]: the data formats that messages of several of these groups carry:
//!   - [`formats::plist`]: [`Plist`](formats::plist::Plist), the bytes of a binary property list, read and written by the
//!     `plist` crate within a size limit.
//!   - [`formats::region`]: the serialized region format and a typed [`Region`](formats::region::Region).
//! - [`request`]: [`request::decode`], which validates a request and returns it typed.
//!
//! Sample counts in the documentation of a routine are requests in the four recordings together (`goal27-mig-paired`, `-2`,
//! `-3` and `-nohost`) unless it names another one; `tests/recordings.rs` prints them per routine and
//! `harness/macos-probe/mig-samples.py --list` lists them.
//!
//! How the messages reach the server (ports become handles, out-of-line memory a blob) is the relay's
//! envelope, in `sugarplum-ipc`. The message layouts here are the envelope's payload.

#![forbid(unsafe_code)]

pub use sugarplum_models::{MessageId, WindowId};
pub use sugarplum_skylight_protocol_backing as backing;
pub use sugarplum_skylight_protocol_base::{body, fields, formats, message, replies, routine};
pub use sugarplum_skylight_protocol_connection as connection;
pub use sugarplum_skylight_protocol_displays as displays;
pub use sugarplum_skylight_protocol_handshake as handshake;
pub use sugarplum_skylight_protocol_menu_bar as menu_bar;
pub use sugarplum_skylight_protocol_session as session;
pub use sugarplum_skylight_protocol_shmem as shmem;
pub use sugarplum_skylight_protocol_spaces as spaces;
pub use sugarplum_skylight_protocol_status_bar as status_bar;
pub use sugarplum_skylight_protocol_surface as surface;
pub use sugarplum_skylight_protocol_transaction as transaction;
pub use sugarplum_skylight_protocol_window as window;

pub mod request;
