//! The named properties of a connection, and the application it belongs to.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    GetConnectionProperty, SetAuxConn, SetConnectionProperty,
};
use sugarplum_skylight_protocol::replies::ArrayReply;

use crate::Backings;
use crate::limits::{MAX_CONNECTION_PROPERTIES, MAX_CONNECTION_PROPERTY_BYTES};
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;

/// The connection named is the sender's own.
impl Handler for GetConnectionProperty {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let client = cx.client;
        let app = cx.app()?;
        if self.cid != client {
            return Err(Reason::OtherConnection(self.cid).with(ReturnCode::CG_FAILURE));
        }
        let value = app.properties.get(&self.name).cloned();
        Ok(ArrayReply::new(value.unwrap_or_default()))
    }
}

/// On the sender's own connection.
impl Handler for SetConnectionProperty {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let client = cx.client;
        let app = cx.app()?;
        if self.cid != client {
            return Err(Reason::OtherConnection(self.cid).with(ReturnCode::CG_FAILURE));
        }
        if self.plist.len() > MAX_CONNECTION_PROPERTY_BYTES {
            return Err(Reason::Limit("connection property bytes").with(ReturnCode::CG_FAILURE));
        }
        if !app.properties.contains_key(&self.key)
            && app.properties.len() >= MAX_CONNECTION_PROPERTIES
        {
            return Err(Reason::Limit("connection properties").with(ReturnCode::CG_FAILURE));
        }
        app.properties.insert(self.key, self.plist);
        Ok(())
    }
}

/// Another connection is part of the sender's application, such as Dock's second one.
impl Handler for SetAuxConn {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let Self { psn, cid } = self;
        if cx.server.connections.application(psn).is_none() {
            return Err(Reason::NoProcess(psn).with(ReturnCode::PROC_NOT_FOUND));
        }
        if cx.server.application_of(cx.client) != Some(psn) {
            return Err(Reason::OtherProcess(psn).with(ReturnCode::CG_INVALID_CONNECTION));
        }
        let aux = cx.server.connections.app_mut(cid);
        let aux = aux.ok_or(Reason::NoConnection(cid).with(ReturnCode::CG_INVALID_CONNECTION))?;
        if aux.psn().is_some_and(|other| other != psn) {
            return Err(Reason::ConnectionOfOtherProcess { cid, psn }
                .with(ReturnCode::CG_INVALID_OPERATION));
        }
        aux.auxiliary_of = Some(psn);
        Ok(())
    }
}
