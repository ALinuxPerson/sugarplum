//! Apple's connection-level routines (event coalescing, update batching, hot keys, connection properties, cursors,
//! show and hide requests, color spaces, the display-changed seed), answered from or stored in the server's state.

mod color_spaces;
mod cursors;
mod display_data;
mod displays;
mod events;
mod helpers;
mod hot_keys;
mod key_focus;
mod menu_bar;
mod properties;
mod session_dictionary;
mod show_hide;
mod spaces;
mod structural_regions;
mod updates;
mod window_lists;

use sugarplum_skylight_protocol::connection::{ConnectionCall, ConnectionReply};

use crate::Backings;
use crate::skylight::handler::{Cx, dispatch};
use crate::skylight::refusal::Refusal;

pub(super) fn connection_call<B: Backings>(
    call: ConnectionCall,
    cx: &mut Cx<'_, B>,
) -> Result<ConnectionReply, Refusal> {
    dispatch!(call, cx, ConnectionCall => ConnectionReply {
        // These need no connection of the sender's, so their handlers do not ask for one with [`Cx::app`]. Most are served on
        // the session port, which a process also uses on a socket that has no connection yet.
        ColorSpace,
        RegisterColorSpace,
        SetHotKeyEnabled,
        HotKeyEnabled,
        ShowCursor,
        ObscureCursor,
        Accelerator,
        DisplayService,
        OnScreenCount,
        WindowList,
        HotKeyRepresentation,
        HotKeyValue,
        HotKeyValues,
        Spaces,
        SpacesForWindows,
        SessionDictionary,
        // The handlers of all the others begin with [`Cx::app`].
        DisableUpdate,
        ReenableUpdate,
        HotKey,
        SetHotKey,
        RemoveHotKey,
        WaitCursor,
        PressureConfiguration,
        SeedValid,
        CompleteService,
        ShowHide,
        KeyFocus,
        StealKeyFocus,
        ReleaseKeyFocus,
        InterruptMenuBar,
        EnsureSpace,
        Dequeue,
        CursorRegistered,
        RegisterCursor,
        GetProperty,
        EventStream,
        DisplayDataPort,
        RefreshTiming,
        PresetCount,
        ThermallyLimited,
        DisplayInfo,
        ReserveRegions,
        AddRegion,
        RemoveRegion,
        TrackingForceConfig,
        KeyTable,
        BackgroundMask,
        SetProperty,
        AuxConnection,
        RegisterKey,
        ExitKeyMode,
        EventCapture,
        CursorScale,
        Coalesce,
        Spinning,
        SetCursor,
        HotKeyMode,
        RegionEventMask,
        RegionClipped,
        RegionShape,
        TrackingEnabled,
    })
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{ConnectionId, Pid, SymbolicHotKey};
    use sugarplum_skylight_protocol::connection::{
        ConnectionSetSpinning, GetCursorScale, GetOnScreenWindowCount, IsSymbolicHotKeyEnabled,
    };
    use sugarplum_skylight_protocol::message::MigError;
    use sugarplum_skylight_protocol::routine::RequestMessage;

    use crate::WindowServer;
    use crate::skylight::request::tests::{NoPixels, ask, code, retcode, sender, server};

    #[test]
    fn a_sender_without_a_connection_is_refused_all_but_the_routines_that_need_none() {
        fn status<R: RequestMessage>(
            server: &mut WindowServer<NoPixels>,
            client: ConnectionId,
            request: &R,
        ) -> i32 {
            retcode(&ask(server, client, sender(700, 1), request))
        }
        let mut server = server();
        let client = server.connect().unwrap();
        // Its process is known, which the check before the handlers asks for.
        assert!(server.register(client, Pid(700)));
        let refused = code(MigError::BadArguments);
        let stored = ConnectionSetSpinning { spinning: true };
        assert_eq!(status(&mut server, client, &stored), refused);
        // Nothing of the connection is in this answer.
        assert_eq!(status(&mut server, client, &GetCursorScale), refused);

        let cid = ConnectionId(0);
        let count = GetOnScreenWindowCount { cid };
        assert_eq!(status(&mut server, client, &count), 0);
        let hot_key = SymbolicHotKey(0xa4);
        let enabled = IsSymbolicHotKeyEnabled { hot_key };
        assert_eq!(status(&mut server, client, &enabled), 0);
    }
}
