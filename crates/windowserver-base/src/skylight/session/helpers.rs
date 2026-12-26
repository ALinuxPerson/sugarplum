//! The statuses of the session-level routines that are Carbon's.

use sugarplum_models::ReturnCode;

pub(super) const PROC_NOT_FOUND: ReturnCode = ReturnCode::PROC_NOT_FOUND;
pub(super) const PARAM_ERR: ReturnCode = ReturnCode::PARAM_ERR;
