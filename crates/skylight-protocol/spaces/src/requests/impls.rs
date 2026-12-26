//! What the property lists of the Space requests say.

use sugarplum_models::{Pid, SpaceType};
use sugarplum_skylight_protocol_base::formats::plist::Value;

use super::{SetPreferencesForWorkspaces, SpaceCreate};
use crate::{NewSpace, NewSpaceType, SpaceCreateOptions};

impl SpaceCreate {
    /// The Space to make, which is what the attributes say where the server takes it, and its defaults for the rest:
    /// attributes that do not read are none.
    ///
    /// `wsid` and the keys of a full-screen Space, which are in no sample, are not read.
    #[must_use]
    pub fn new_space(&self) -> NewSpace {
        use NewSpaceType::{Known, Other};

        let attributes = self.attributes.read();
        let entry = |key| attributes.as_ref()?.as_dictionary()?.get(key);
        let connection = Known(SpaceType::Connection);
        let asked = entry("type")
            .and_then(Value::as_signed_integer)
            .map_or(connection, |number| NewSpaceType::from(number as i32));
        // The types that only the server's own Spaces have. No sample has 1.
        let managed = matches!(
            asked,
            Known(SpaceType::User | SpaceType::System | SpaceType::Fullscreen) | Other(1)
        );
        let kind = match (
            self.options.contains(SpaceCreateOptions::CONNECTION),
            managed,
        ) {
            (true, true) => connection,
            (true, false) | (false, true) => asked,
            (false, false) => Known(SpaceType::User),
        };
        let pid = |value: &Value| u32::try_from(value.as_unsigned_integer()?).ok().map(Pid);
        NewSpace {
            kind,
            identifier: entry("uuid")
                .and_then(Value::as_string)
                .unwrap_or_default()
                .to_owned(),
            pids: entry("pid")
                .and_then(Value::as_array)
                .map(|pids| pids.iter().filter_map(pid).collect())
                .unwrap_or_default(),
        }
    }
}

impl SetPreferencesForWorkspaces {
    /// `WorkspaceSwitchOnAppActivation`: whether activating an app switches to a Space with its windows. `None` if it is not
    /// given.
    #[must_use]
    pub fn switches_on_activation(&self) -> Option<bool> {
        self.preferences
            .read()?
            .as_dictionary()?
            .get("WorkspaceSwitchOnAppActivation")?
            .as_boolean()
    }
}
