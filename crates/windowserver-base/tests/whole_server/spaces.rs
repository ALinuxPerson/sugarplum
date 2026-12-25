//! Spaces, which every client shares.

use sugarplum_models::{
    DisplayId, DisplayUuid, Seq, SpaceId, SpaceLevel, SpaceMask, SpaceOwner, SpaceType,
};
use sugarplum_protocol::spaces::{self, Error as SpaceError};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};

use crate::support::{Client, Server, connect, server};

fn exchange_space<T: spaces::ReplyValue>(
    server: &mut Server,
    client: Client,
    request: spaces::Request,
) -> Result<T, SpaceError> {
    let payload = spaces::encode(&request).unwrap();
    let header = Header {
        pid: client.pid,
        seq: Seq(43),
    };
    let message = ClientMessage::Spaces {
        len: payload.len() as u32,
    };
    let delivery = server
        .handle(client.id, header, message, &payload)
        .deliveries
        .pop()
        .expect("a reply");
    let ServerMessage::SpacesReply { seq, status, len } = delivery.message else {
        panic!("expected a Spaces reply, got {:?}", delivery.message);
    };
    assert_eq!((seq, delivery.pid), (Seq(43), client.pid));
    assert_eq!(len as usize, delivery.payload.len());
    status?;
    spaces::decode(&delivery.payload)
}

#[test]
fn clients_share_spaces_and_see_updates_from_other_clients() {
    use spaces::{ManagedDisplay as Layout, Request::*};

    let mut server = server();
    let (a, a_connected) = connect(&mut server, 10);
    let (b, b_connected) = connect(&mut server, 20);
    assert_ne!(a_connected.connection, b_connected.connection);

    let space: SpaceId = exchange_space(&mut server, a, Create(SpaceType::System)).unwrap();
    let ids: Vec<SpaceId> =
        exchange_space(&mut server, b, List(SpaceMask::from_bits_retain(7))).unwrap();
    assert_eq!(ids, [SpaceId::USER, space]);

    let name = "Shared Space 🪟".repeat(100);
    let set_name = SetName {
        space,
        name: Some(name.clone()),
    };
    assert_eq!(exchange_space(&mut server, b, set_name), Ok(()));
    assert_eq!(exchange_space(&mut server, a, Name(space)), Ok(Some(name)));
    let level = SpaceLevel(-3);
    assert_eq!(
        exchange_space(&mut server, a, SetLevel { space, level }),
        Ok(())
    );
    assert_eq!(exchange_space(&mut server, b, Level(space)), Ok(level));
    let owner = SpaceOwner(42);
    assert_eq!(
        exchange_space(&mut server, a, AddOwner { space, owner }),
        Ok(())
    );
    assert_eq!(
        exchange_space(&mut server, b, Owners(space)),
        Ok(vec![owner])
    );

    let fullscreen: SpaceId =
        exchange_space(&mut server, b, Create(SpaceType::Fullscreen)).unwrap();
    let layout: Layout = exchange_space(&mut server, a, ManagedDisplay).unwrap();
    assert_eq!(
        layout
            .spaces
            .iter()
            .map(|record| record.id)
            .collect::<Vec<_>>(),
        [SpaceId::USER, fullscreen]
    );
    let set_current = SetCurrent {
        display: layout.identifier,
        space: fullscreen,
    };
    assert_eq!(exchange_space(&mut server, b, set_current), Ok(()));
    let updated: Layout = exchange_space(&mut server, a, ManagedDisplay).unwrap();
    assert_eq!(updated.current, layout.spaces[1]);

    let _ = server.disconnect(a.id);
    assert_eq!(
        exchange_space(&mut server, b, List(SpaceMask::from_bits_retain(7))),
        Ok(vec![SpaceId::USER, space, fullscreen])
    );
    assert_eq!(exchange_space(&mut server, b, Destroy(space)), Ok(()));
    assert_eq!(
        exchange_space::<()>(&mut server, b, Destroy(space)),
        Err(SpaceError::UnknownSpace)
    );
    assert_eq!(exchange_space(&mut server, b, Destroy(fullscreen)), Ok(()));
    assert_eq!(exchange_space(&mut server, b, Current), Ok(SpaceId::USER));
}

#[test]
fn the_managed_display_has_a_current_space_and_spaces_have_types() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let display = DisplayUuid::of(DisplayId::MAIN);
    let fullscreen: SpaceId = exchange_space(
        &mut server,
        a,
        spaces::Request::Create(SpaceType::Fullscreen),
    )
    .unwrap();
    assert_eq!(server.space_type(SpaceId::USER), Some(SpaceType::User));
    assert_eq!(server.space_type(fullscreen), Some(SpaceType::Fullscreen));
    assert_eq!(server.space_type(SpaceId(99)), None);
    for (named, space) in [
        (DisplayUuid::MAIN, Some(SpaceId::USER)),
        (display, Some(SpaceId::USER)),
        (DisplayUuid::of(DisplayId(7)), None),
    ] {
        assert_eq!(server.current_space(named), space, "{named}");
    }
    let switch = spaces::Request::SetCurrent {
        display,
        space: fullscreen,
    };
    exchange_space::<()>(&mut server, a, switch).unwrap();
    assert_eq!(server.current_space(DisplayUuid::MAIN), Some(fullscreen));
}
