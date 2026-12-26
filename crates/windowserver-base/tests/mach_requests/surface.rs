//! The surfaces of a window.

use euclid::{Rect, point2, size2};
use sugarplum_models::{
    BackingType, ConnectionId, ContextId, OrderMode, OrderPlace, PixelScale, SurfaceId, WindowId,
    WindowTags,
};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::surface::{
    AddSurface, BindSurface, OrderSurface, RemoveAllSurfaces, RemoveSurface, SetSurfaceOpacity,
    SetSurfaceResolution, ShapeSurfaceInline, SurfaceContent as Asked,
};
use sugarplum_skylight_protocol::window::CreateWindow;
use sugarplum_windowserver_base::SurfaceContent;
use sugarplum_windowserver_base::mach::MachWindowServer;

use crate::support::{
    NoPixels, ask, client_with_window, connect, retcode, server, window_region, word,
};

type Server = MachWindowServer<NoPixels>;

/// Another window of a client.
fn window(server: &mut Server, client: ConnectionId, pid: u32) -> WindowId {
    let create = CreateWindow {
        backing: BackingType::Buffered,
        shape: window_region(0, 0).cast_unit(),
        flags: 0,
        tags: WindowTags::default(),
        extra: 0,
    };
    WindowId(word(&ask(server, client, pid, 4, &create.encode()), 8))
}

#[test]
fn a_surface_is_kept_on_its_window_until_the_window_goes() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 30);
    let other = window(&mut server, client, 30);
    let added: Vec<_> = [wid, other, wid]
        .map(|wid| {
            let reply = ask(&mut server, client, 30, 5, &AddSurface { wid }.encode());
            assert_eq!((reply.len(), word(&reply, 8)), (40, 0));
            SurfaceId(word(&reply, 12))
        })
        .into();
    let [first, elsewhere, second] = added[..] else {
        unreachable!()
    };
    assert!(first != elsewhere && elsewhere != second, "{added:?}");

    let bounds = Rect::new(point2(-10, 20), size2(300, 200));
    let requests = [
        ShapeSurfaceInline {
            wid,
            surface: first,
            bounds,
            shape: None,
        }
        .encode(),
        SetSurfaceOpacity {
            wid,
            surface: first,
            opaque: true,
        }
        .encode(),
        BindSurface {
            wid,
            surface: first,
            content: Asked::LayerContext(ContextId(77)),
            flags: 0,
        }
        .encode(),
        OrderSurface {
            wid,
            surface: first,
            place: OrderMode::Place(OrderPlace::Above),
            relative: SurfaceId::NONE,
        }
        .encode(),
    ];
    for request in requests {
        assert_eq!(retcode(&ask(&mut server, client, 30, 5, &request)), 0);
    }
    let win = server.server().find_window(wid).unwrap();
    let [top, below] = win.surfaces() else {
        panic!("{:?}", win.surfaces())
    };
    assert_eq!((top.id(), below.id()), (first, second));
    assert_eq!((top.bounds, top.state.opaque), (bounds, true));
    assert_eq!(
        top.state.content,
        SurfaceContent::LayerContext(ContextId(77))
    );
    assert!(top.is_ordered_in() && !below.is_ordered_in());
    // The window list for debugging has them.
    let (list, _) = server.server().window_list();
    let listed = list["windows"].as_array().unwrap().iter();
    let listed = listed
        .filter(|win| win["number"] == wid.0)
        .map(|win| win["surfaces"][0]["content"].clone())
        .collect::<Vec<_>>();
    assert_eq!(listed, [serde_json::json!(["context", 77])]);

    let remove = RemoveSurface {
        wid,
        surface: first,
    };
    // A second time there is nothing to remove, which is no error.
    for _ in 0..2 {
        let reply = ask(&mut server, client, 30, 5, &remove.encode());
        assert_eq!(retcode(&reply), 0);
    }
    let left = |server: &Server, wid| server.server().find_window(wid).unwrap().surfaces().len();
    assert_eq!((left(&server, wid), left(&server, other)), (1, 1));
    let all = RemoveAllSurfaces { wid }.encode();
    assert_eq!(retcode(&ask(&mut server, client, 30, 5, &all)), 0);
    assert_eq!((left(&server, wid), left(&server, other)), (0, 1));
}

#[test]
fn a_surface_request_is_refused_as_on_big_sur() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 30);
    let stranger = connect(&mut server, 31, "com.apple.TextEdit");
    // Another connection of the owner's process is a stranger too.
    let sibling = connect(&mut server, 30, "com.apple.dock");
    let add = AddSurface { wid }.encode();
    for (client, pid) in [(stranger, 31), (sibling, 30)] {
        assert_eq!(retcode(&ask(&mut server, client, pid, 5, &add)), 1000);
    }
    let surface = SurfaceId(word(&ask(&mut server, client, 30, 5, &add), 12));
    let other = |kind| Asked::Other { kind, id: 7 };
    let bind = |surface, content| {
        BindSurface {
            wid,
            surface,
            content,
            flags: 0,
        }
        .encode()
    };
    for (request, status) in [
        (bind(surface, Asked::LayerContext(ContextId(7))), 0),
        (bind(SurfaceId(99), Asked::LayerContext(ContextId(7))), 1001),
        (bind(surface, Asked::Window(WindowId(999))), 1001),
        (bind(surface, other(Asked::REFUSED)), 1001),
        (bind(surface, other(5)), 0),
    ] {
        assert_eq!(retcode(&ask(&mut server, client, 30, 5, &request)), status);
    }
    let window = server.server().find_window(wid).unwrap();
    assert_eq!(
        window.surfaces()[0].state.content,
        SurfaceContent::LayerContext(ContextId(7)),
        "the requests after the first changed nothing"
    );
    for _ in 1..sugarplum_windowserver_base::mach::limits::MAX_SURFACES_PER_WINDOW {
        assert_eq!(retcode(&ask(&mut server, client, 30, 5, &add)), 0);
    }
    assert_eq!(retcode(&ask(&mut server, client, 30, 5, &add)), 1000);
}

#[test]
fn a_surface_keeps_a_resolution_from_1_to_16() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 30);
    let stranger = connect(&mut server, 31, "com.apple.TextEdit");
    let add = AddSurface { wid }.encode();
    let surface = SurfaceId(word(&ask(&mut server, client, 30, 5, &add), 12));
    let mut set = |client, pid, resolution| {
        let request = SetSurfaceResolution {
            wid,
            surface,
            resolution: PixelScale::new(resolution),
        };
        let reply = ask(&mut server, client, pid, 5, &request.encode());
        assert_eq!(retcode(&reply), 0, "{resolution}");
        let window = server.server().find_window(wid).unwrap();
        window.surfaces()[0].state.resolution.get()
    };
    assert_eq!(set(client, 30, 2.0), 2.0);
    for refused in [0.5, 16.5, -1.0, f64::NAN] {
        assert_eq!(set(client, 30, refused), 2.0, "{refused}");
    }
    assert_eq!(set(stranger, 31, 3.0), 2.0, "another app's window");
    assert_eq!(set(client, 30, 16.0), 16.0);
    assert_eq!(set(client, 30, 0.0), 1.0, "0 is for 1");
}
