//! Spaces, which every client shares.

use sugarplum_models::{DisplayId, DisplayUuid, SpaceId, SpaceMask, SpaceType};

use crate::support::{connect, server};

#[test]
fn a_connections_space_is_there_for_all_until_the_connection_closes() {
    let mut server = server();
    let maker = connect(&mut server, 10);
    let all = SpaceMask::ALL;
    let made = server.create_connection_space(
        maker.id,
        SpaceType::Fullscreen,
        "Full".to_string(),
        &[maker.pid],
    );
    let space = made.expect("a Space");
    assert_eq!(server.space_type(space), Some(SpaceType::Fullscreen));
    assert_eq!(server.space_name(space), Some("Full"));
    assert_eq!(server.space_type(SpaceId::USER), Some(SpaceType::User));
    assert_eq!(server.space_type(SpaceId(99)), None);
    assert!(server.spaces(all).contains(&space));
    // It is not the one the display shows.
    for (named, current) in [
        (DisplayUuid::MAIN, Some(SpaceId::USER)),
        (DisplayUuid::of(DisplayId::MAIN), Some(SpaceId::USER)),
        (DisplayUuid::of(DisplayId(7)), None),
    ] {
        assert_eq!(server.current_space(named), current, "{named}");
    }
    let _ = server.disconnect(maker.id);
    assert_eq!(server.space_type(space), None);
    assert_eq!(server.spaces(all), [SpaceId::USER]);
}
