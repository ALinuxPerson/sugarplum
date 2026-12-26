//! The requests about a connection's events.

use sugarplum_models::{EventMask, WindowId};
use sugarplum_skylight_protocol_base::body::OutOfLine;
use sugarplum_skylight_protocol_base::formats::region::{Region, Unestablished};
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

use super::EventCaptureOptions;
use crate::PressureConfiguration;

request! {
    /// `CoalesceEventsInMask` (29408): which events the server may coalesce for this connection, by its name.
    ///
    /// - **Reply:** a status.
    /// - **Samples:** 34, all with the mask `0x20000000`.
    ///
    /// The mask is not understood: nothing recorded shows that its bits are those of an [`EventMask`].
    #[derive(Copy)]
    CoalesceEventsInMask = 29408 -> () {
        /// The mask, not understood.
        mask: u32,
    }
}

request! {
    /// `ConnectionSetSpinning` (29582): whether the app has stopped responding.
    ///
    /// - **Reply:** a status, always 0.
    /// - **Samples:** none; the layout is from the stub.
    ///
    /// The server shows the wait cursor over the app's windows while it has.
    #[derive(Copy, Eq)]
    ConnectionSetSpinning = 29582 -> () {
        /// Whether it has.
        spinning: bool,
    }
}

request! {
    /// `SetPressureConfigurationOverride` (29592): what a trackpad with pressure sensing does while the app handles
    /// events.
    ///
    /// - **Request:** complex: the configuration is out of line.
    /// - **Reply:** none.
    /// - **Samples:** 8.
    #[derive(Eq)]
    SetPressureConfigurationOverride = 29592 -> () {
        /// Must be 0, else the server answers 1001 and changes nothing.
        reserved: u64,
        /// The configuration.
        configuration: PressureConfiguration as OutOfLine,
    }
}

request! {
    /// `GetPortStreamOutofline` (29317): fetch the connection's queued events, which WindowServer announced with a bare
    /// wakeup message on the connection's event port.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) whose out-of-line bytes are a
    ///   stream of records, events and connection notifications, in [`event_stream`](super::event_stream)'s format. An empty
    ///   stream is the answer for "nothing queued".
    /// - **Samples:** 1777, of which 841 had nothing to deliver. The others in `goal27-mig-paired-3` have 1 to 10
    ///   records and at most 1720 bytes.
    GetPortStreamOutofline = 29317 -> ArrayReply<Self>
}

request! {
    /// `SetKeyTranslationTable` (29426): the keyboard's translation table.
    ///
    /// - **Request:** complex, the table is out of line: its byte count.
    /// - **Reply:** none.
    /// - **Samples:** 17, each of 5032 bytes (`02 10 00 01 ec 00 00 00 08 ...`, the `uchr` data `UCKeyTranslate` reads,
    ///   in the first 4096 bytes the dump keeps).
    #[derive(Eq)]
    SetKeyTranslationTable = 29426 -> () {
        /// The table as sent.
        table: Vec<u8> as OutOfLine,
    }
}

request! {
    /// `SetBackgroundEventMaskAndShape` (29253): the events this connection wants wherever its windows are, and where on
    /// the screen it wants them.
    ///
    /// - **Client:** `SLSSetBackgroundEventMask`, which sets the mask alone, and `SLSSetBackgroundEventMaskAndShape`.
    /// - **Request:** complex, the shape is out of line: the mask, the shape's byte count and whether the shape is set.
    /// - **Reply:** none.
    /// - **Samples:** 88. 34 set a mask alone, 34 a shape, and 20 set a zero mask and no shape.
    #[derive(Eq)]
    SetBackgroundEventMaskAndShape = 29253 -> () {
        /// The events it wants. With an empty mask it gets none, and keeps its shape.
        mask: EventMask,
        /// The shape, if [`sets_shape`](Self::sets_shape); otherwise it is not looked at. A [null](Region::is_null) one
        /// leaves the connection without a shape. The recorded ones are the whole 1280x800 display, its left and right
        /// edges, and part of its top edge, one point wide: desktop points by the look of it, but with one display at the
        /// origin nothing rules out another unit.
        shape: Region<Unestablished> as OutOfLine,
        /// Whether the shape replaces the connection's. If not, the connection keeps the one it has.
        sets_shape: bool,
    }
}

request! {
    /// `SetEventCapture` (29255): send events to this connection, whatever window they are for.
    ///
    /// - **Reply:** none. The status is 1001 for a window that does not exist and 1014 while another connection has an
    ///   exclusive capture.
    /// - **Samples:** 1 in `goal27-mig-dock`. The app switcher sends it.
    #[derive(Copy, Eq)]
    SetEventCapture = 29255 -> () {
        /// A window, or 0 for none, as in the sample.
        wid: WindowId,
        /// The events, or none to end the capture. `0x3fc010fe` in the sample: everything of the mouse, the scroll wheel and
        /// tablets, modifier changes and the events 28 and 29, but no keys.
        mask: EventMask,
        /// How to capture them: 1 in the sample.
        options: EventCaptureOptions,
    }
}
