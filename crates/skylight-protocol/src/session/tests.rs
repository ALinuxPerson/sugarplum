use std::time::Duration;

use euclid::{Rect, point2, size2};
use sugarplum_models::{
    AppearanceTheme, DockOrientation, DockReason, MessageId, Pid, PortHandle, PortKind,
    ProcessSerialNumber, ReturnCode,
};
use zerocopy::IntoBytes;

use super::display_state::DisplayStateSeed;
use super::*;
use crate::formats::plist::Plist;
use crate::message::{Message, MigError, encode_request};
use crate::replies::{ArrayReply, ArrayRoutine, StatusReply};
use crate::request::{Call, decode};
use crate::routine::{ReplyMessage, RequestMessage};

use crate::connection::{CopySpaces, CopySpacesForWindows};

/// Requests as Big Sur's WindowServer received them (recording `goal27-mig-paired`, the hex of
/// each kernel-delivered message, Calculator's connection where a routine has one) and the replies it built.
mod recorded {
    pub(super) const SET_CONNECTION_INTERESTS: [u8; 48] = [
        0x12, 0x11, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x9b, 0x96, 0x01, 0x00, 0x0f, 0x66, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x8b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x88, 0x03, 0x00, 0x00, 0x8b, 0x03, 0x00, 0x00, 0x8a,
        0x03, 0x00, 0x00,
    ];
    pub(super) const SET_CONNECTION_INTERESTS_REPLY: [u8; 36] = [
        0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x9b, 0x96, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xef, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    pub(super) const SET_PROCESS_INTERESTS: [u8; 112] = [
        0x12, 0x11, 0x00, 0x00, 0x70, 0x00, 0x00, 0x00, 0x8b, 0x96, 0x01, 0x00, 0x0f, 0x66, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x8a, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x00, 0x00, 0x00, 0xc8, 0x00, 0x00, 0x00, 0x67,
        0x00, 0x00, 0x00, 0x66, 0x00, 0x00, 0x00, 0xe8, 0x05, 0x00, 0x00, 0x6d, 0x00, 0x00, 0x00,
        0x79, 0x00, 0x00, 0x00, 0x7c, 0x00, 0x00, 0x00, 0x28, 0x05, 0x00, 0x00, 0x6e, 0x00, 0x00,
        0x00, 0x76, 0x00, 0x00, 0x00, 0x2e, 0x01, 0x00, 0x00, 0x73, 0x00, 0x00, 0x00, 0x2c, 0x03,
        0x00, 0x00, 0x7a, 0x00, 0x00, 0x00, 0x6f, 0x00, 0x00, 0x00, 0x2d, 0x03, 0x00, 0x00, 0x7b,
        0x00, 0x00, 0x00, 0x64, 0x00, 0x00, 0x00,
    ];
    pub(super) const SET_NOTIFICATIONS: [u8; 48] = [
        0x12, 0x11, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x77, 0x98, 0x01, 0x00, 0x0f, 0x66, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x87, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x34, 0x40, 0x03, 0x00, 0x00, 0xd0, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00,
    ];
    pub(super) const SET_NOTIFICATIONS_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x77, 0x98, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xeb, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0xd0, 0x00, 0x00,
    ];
    pub(super) const SET_GESTURE_SUBMASK: [u8; 40] = [
        0x00, 0x11, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0f, 0x66, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x0b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20,
    ];
    pub(super) const SET_GESTURE_SUBMASK_REPLY: [u8; 36] = [
        0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x6f, 0x73, 0x00, 0x00, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa,
        0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00,
    ];
    pub(super) const ENABLE_WINDOW_MODIFICATION: [u8; 36] = [
        0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x33, 0x43, 0x01, 0x00, 0x5b, 0x82, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];
    pub(super) const ENABLE_WINDOW_MODIFICATION_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x33, 0x43, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x84, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0xaa, 0xaa, 0xaa,
    ];
    pub(super) const ENABLE_OCCLUSION: [u8; 36] = [
        0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x37, 0x43, 0x01, 0x00, 0x5b, 0x82, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x1e, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];
    pub(super) const ENABLE_OCCLUSION_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x37, 0x43, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x82, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xaa, 0xaa, 0xaa,
    ];
    pub(super) const CREATE_APPLICATION: [u8; 88] = [
        0x12, 0x11, 0x00, 0x00, 0x58, 0x00, 0x00, 0x00, 0xbb, 0x96, 0x01, 0x00, 0x0f, 0x66, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x2b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x34, 0x40, 0x03, 0x00, 0xa6, 0x86, 0x01, 0x00, 0x30,
        0x20, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0xca, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x0b, 0x00, 0x00, 0x00, 0x43, 0x61, 0x6c, 0x63, 0x75, 0x6c, 0x61, 0x74, 0x6f, 0x72, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00,
    ];
    pub(super) const CREATE_APPLICATION_REPLY: [u8; 36] = [
        0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0xbb, 0x96, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x8f, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    pub(super) const SET_FRONT_PROCESS: [u8; 48] = [
        0x12, 0x11, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x03, 0x96, 0x01, 0x00, 0x0f, 0x66, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x86, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x34, 0x40, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00,
    ];
    pub(super) const SET_FRONT_PROCESS_REPLY: [u8; 36] = [
        0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x03, 0x96, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xea, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    pub(super) const APPEARANCE_THEME: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x47, 0x43, 0x01, 0x00, 0x5b, 0x82, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x72, 0x00, 0x00,
    ];
    pub(super) const APPEARANCE_THEME_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x47, 0x43, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    pub(super) const RTL_DIRECTION: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0xbb, 0x66, 0x01, 0x00, 0x33, 0x97, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xc9, 0x73, 0x00, 0x00,
    ];
    pub(super) const RTL_DIRECTION_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0xbb, 0x66, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x2d, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xaa, 0xaa, 0xaa,
    ];
    pub(super) const ACCELERATION: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x53, 0xc4, 0x01, 0x00, 0x0b, 0x68, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x94, 0x73, 0x00, 0x00,
    ];
    pub(super) const ACCELERATION_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x53, 0xc4, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xf8, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xaa, 0xaa, 0xaa,
    ];
    pub(super) const SPACE_MODE: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x7b, 0xc3, 0x01, 0x00, 0x5b, 0x82, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x73, 0x73, 0x00, 0x00,
    ];
    pub(super) const SPACE_MODE_REPLY: [u8; 44] = [
        0x12, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x7b, 0xc3, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xd7, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    pub(super) const DOCK_RECT: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x63, 0xc3, 0x01, 0x00, 0x5b, 0x82, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x73, 0x00, 0x00,
    ];
    pub(super) const DOCK_RECT_REPLY: [u8; 60] = [
        0x12, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x63, 0xc3, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x6b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x42, 0x00, 0x80, 0x36, 0x44, 0x00,
        0x20, 0x95, 0x44, 0x00, 0x00, 0x8c, 0x42, 0x05, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
    ];
    pub(super) const TIMEBASE: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x03, 0xc3, 0x01, 0x00, 0x03, 0x21, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xa7, 0x74, 0x00, 0x00,
    ];
    pub(super) const TIMEBASE_REPLY: [u8; 44] = [
        0x12, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x03, 0xc3, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x0b, 0x75, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];
    pub(super) const DEBUG_OPTIONS: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0xbf, 0x66, 0x01, 0x00, 0x03, 0x21, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x6b, 0x74, 0x00, 0x00,
    ];
    pub(super) const DEBUG_OPTIONS_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0xbf, 0x66, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xcf, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    pub(super) const DEATH_WATCH: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0xaf, 0xc4, 0x01, 0x00, 0x03, 0x21, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x4c, 0x71, 0x00, 0x00,
    ];
    pub(super) const DEATH_WATCH_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x80, 0x28, 0x00, 0x00, 0x00, 0xaf, 0xc4, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xb0, 0x71, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x1a,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x14, 0x00,
    ];
    pub(super) const DEVICES: [u8; 24] = [
        0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x9f, 0xc8, 0x01, 0x00, 0x0f, 0x8e, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xd7, 0x73, 0x00, 0x00,
    ];
    pub(super) const DEVICES_REPLY: [u8; 56] = [
        0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x9f, 0xc8, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x3b, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xd0, 0x93,
        0x51, 0x29, 0xa0, 0x7f, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x3b, 0x03, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3b, 0x03, 0x00, 0x00,
    ];
    pub(super) const SPACES_REPLY: [u8; 56] = [
        0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x4f, 0x17, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xb8, 0x73, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x4c, 0x5c, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0x08, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];
    pub(super) const SPACES_FOR_WINDOWS_REPLY: [u8; 56] = [
        0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x37, 0x17, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xb9, 0x73, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0xd0,
        0x55, 0x5c, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0x08, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];
    pub(super) const DISPLAY_SYSTEM_STATE: [u8; 40] = [
        0x12, 0x11, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x03, 0x43, 0x01, 0x00, 0x03, 0x21, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x7d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    pub(super) const DISPLAY_SYSTEM_STATE_REPLY: [u8; 56] = [
        0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x03, 0x43, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x67, 0x7d, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x60,
        0x4b, 0x5c, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0xe6, 0x09, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xe6, 0x09, 0x00, 0x00,
    ];
}

/// The payload the relay forwards for a recorded request.
fn forwarded(raw: &[u8]) -> Vec<u8> {
    encode_request::<()>(raw, |_, _, _| Ok(PortHandle(5)), |_, _, _| unreachable!()).unwrap()
}

fn call(port: PortKind, raw: &[u8]) -> Call {
    let payload = forwarded(raw);
    let id = Message::parse(&payload).unwrap().header.id;
    decode(port, id, &payload).unwrap()
}

/// A reply with the fields the relay owns (bits, reply port) set as in , and the bytes the stub left
/// uninitialized (0xaa in the recording) taken from .
fn same_as(ours: &[u8], recorded: &[u8], uninitialized: &[usize]) -> (Vec<u8>, Vec<u8>) {
    let mut ours = ours.to_vec();
    ours[..4].copy_from_slice(&recorded[..4]);
    ours[8..20].copy_from_slice(&recorded[8..20]);
    let mut recorded = recorded.to_vec();
    for &at in uninitialized {
        recorded[at] = ours[at];
    }
    (ours, recorded)
}

#[test]
fn the_interest_lists_decode_from_the_recording() {
    let Call::SetConnectionNotifyInterests(list) =
        call(PortKind::Connection, &recorded::SET_CONNECTION_INTERESTS)
    else {
        panic!("wrong routine");
    };
    assert_eq!(list.kinds, [0x388, 0x38b, 0x38a].map(NotifyKind));
    let Call::SetProcessNotifyInterests(list) =
        call(PortKind::Connection, &recorded::SET_PROCESS_INTERESTS)
    else {
        panic!("wrong routine");
    };
    assert_eq!((list.option, list.kinds.len()), (Word(0), 18));
    assert_eq!(list.kinds[..3], [0xc8, 0x67, 0x66].map(NotifyKind));
    // The recorded reply of the connection list is a bare status.
    let reply = StatusReply::<SetConnectionNotifyInterests>::success();
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::SET_CONNECTION_INTERESTS_REPLY,
        &[],
    );
    assert_eq!(ours, recorded);
}

#[test]
fn the_notification_word_follows_the_stubs_formula_on_a_recorded_connection() {
    let Call::SetNotifications(request) = call(PortKind::Connection, &recorded::SET_NOTIFICATIONS)
    else {
        panic!("wrong routine");
    };
    assert_eq!(
        request.psn,
        ProcessSerialNumber {
            high: 0,
            low: 0x34034
        }
    );
    assert_eq!(
        (request.set, request.clear),
        (
            ProcessNotificationMask::from_bits_retain(0xd000),
            ProcessNotificationMask::empty()
        )
    );
    // The three calls Calculator made on its connection, in order, and what WindowServer answered.
    let mut word = SetNotifications::INITIAL;
    for (set, clear, answered) in [
        (0xd000, 0, 0xd010),
        (0x20d000, 0, 0x20d010),
        (0xc000, 0, 0x20d010),
    ] {
        let request = SetNotifications {
            psn: request.psn,
            set: ProcessNotificationMask::from_bits_retain(set),
            clear: ProcessNotificationMask::from_bits_retain(clear),
        };
        word = request.apply(word);
        assert_eq!(word.bits(), answered);
    }
    // Clearing is the other half of the formula, checked against another recorded reply (set 0, clear 0xd000).
    let clearing = SetNotifications {
        psn: request.psn,
        set: ProcessNotificationMask::empty(),
        clear: ProcessNotificationMask::from_bits_retain(0xd000),
    };
    assert_eq!(
        clearing.apply(ProcessNotificationMask::from_bits_retain(0x20d010)),
        ProcessNotificationMask::from_bits_retain(0x200010)
    );
    let reply = SetNotificationsReply {
        status: ReturnCode::SUCCESS,
        word: ProcessNotificationMask::from_bits_retain(0xd010),
    };
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::SET_NOTIFICATIONS_REPLY,
        &[],
    );
    assert_eq!(ours, recorded);
}

#[test]
fn the_status_only_replies_are_the_36_byte_status() {
    // The recorded gesture reply left its NDR record uninitialized (0xaa).
    let reply = StatusReply::<SetGestureEventSubmask>::success();
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::SET_GESTURE_SUBMASK_REPLY,
        &(24..32).collect::<Vec<_>>(),
    );
    assert_eq!(ours, recorded);
    let Call::SetGestureEventSubmask(request) =
        call(PortKind::Connection, &recorded::SET_GESTURE_SUBMASK)
    else {
        panic!("wrong routine");
    };
    assert_eq!(request.mask, GestureMask(0x2000_0000_0000_0000));
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&StatusReply::<CreateApplication>::success()),
        &recorded::CREATE_APPLICATION_REPLY,
        &[],
    );
    assert_eq!(ours, recorded);
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&StatusReply::<SetFrontProcess>::success()),
        &recorded::SET_FRONT_PROCESS_REPLY,
        &[],
    );
    assert_eq!(ours, recorded);
}

#[test]
fn the_switches_answer_their_recorded_booleans() {
    let Call::EnableWindowModificationNotifications(request) =
        call(PortKind::Connection, &recorded::ENABLE_WINDOW_MODIFICATION)
    else {
        panic!("wrong routine");
    };
    assert_eq!(request.enable, Word(1));
    let pad = [37, 38, 39];
    let reply = PackagesEnableConnectionWindowModificationNotificationsReply { value: true };
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::ENABLE_WINDOW_MODIFICATION_REPLY,
        &pad,
    );
    assert_eq!(ours, recorded);
    let reply = PackagesEnableConnectionOcclusionNotificationsReply { value: false };
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::ENABLE_OCCLUSION_REPLY,
        &pad,
    );
    assert_eq!(ours, recorded);
}

#[test]
fn create_application_and_set_front_process_decode_from_the_recording() {
    let Call::CreateApplication(app) = call(PortKind::Connection, &recorded::CREATE_APPLICATION)
    else {
        panic!("wrong routine");
    };
    assert_eq!(
        app.psn,
        ProcessSerialNumber {
            high: 0,
            low: 0x3_4034
        }
    );
    assert_eq!(app.pid, Pid(0x3ca));
    assert_eq!(app.name, "Calculator");
    assert_eq!(app.constants, [Word(0x186a6), Word(0x2030), Word(3)]);
    assert_eq!(app.trailer, [Word(0), Word(0), Word(0x10)]);
    // The typed request encodes to the recorded bytes, apart from the header bits that carry dispositions.
    let mut want = forwarded(&recorded::CREATE_APPLICATION);
    let ours = RequestMessage::encode(&app);
    want[..4].copy_from_slice(&ours[..4]);
    assert_eq!(ours, want);
    let Call::SetFrontProcess(front) = call(PortKind::Connection, &recorded::SET_FRONT_PROCESS)
    else {
        panic!("wrong routine");
    };
    assert_eq!(
        front.psn,
        ProcessSerialNumber {
            high: 0,
            low: 0x3_4034
        }
    );
    assert_eq!((front.options, front.window), (Word(0), Word(0)));
}

#[test]
fn the_questions_answered_from_state_have_their_recorded_replies() {
    let pad = [37, 38, 39];
    for (reply, recorded, uninitialized) in [
        (
            ReplyMessage::encode(&GetAppearanceThemeReply {
                theme: AppearanceTheme::LIGHT,
            }),
            &recorded::APPEARANCE_THEME_REPLY[..],
            &[][..],
        ),
        (
            ReplyMessage::encode(&GetSystemUIHasRTLDirectionReply { rtl: false }),
            &recorded::RTL_DIRECTION_REPLY[..],
            &pad[..],
        ),
        (
            ReplyMessage::encode(&ServerMightHaveAccelerationReply { accelerated: false }),
            &recorded::ACCELERATION_REPLY[..],
            &pad[..],
        ),
        (
            ReplyMessage::encode(&GetSpaceManagementModeReply { mode: 1 }),
            &recorded::SPACE_MODE_REPLY[..],
            &[][..],
        ),
        (
            ReplyMessage::encode(&GetWindowServerTimebaseReply {
                numerator: 1,
                denominator: 1,
            }),
            &recorded::TIMEBASE_REPLY[..],
            &[][..],
        ),
        (
            ReplyMessage::encode(&GetDebugOptionsReply { options: Word(0) }),
            &recorded::DEBUG_OPTIONS_REPLY[..],
            &[][..],
        ),
    ] {
        let (ours, recorded) = same_as(&reply, recorded, uninitialized);
        assert_eq!(ours, recorded);
    }
    for raw in [
        &recorded::APPEARANCE_THEME[..],
        &recorded::RTL_DIRECTION[..],
        &recorded::ACCELERATION[..],
        &recorded::SPACE_MODE[..],
        &recorded::DOCK_RECT[..],
        &recorded::TIMEBASE[..],
        &recorded::DEBUG_OPTIONS[..],
        &recorded::DEVICES[..],
        &recorded::DEATH_WATCH[..],
    ] {
        let payload = forwarded(raw);
        let id = Message::parse(&payload).unwrap().header.id;
        let port = if id == SessionDeathWatchPort::ID
            || id == GetWindowServerTimebase::ID
            || id == GetDebugOptions::ID
        {
            PortKind::Session
        } else {
            PortKind::Connection
        };
        assert!(
            !matches!(decode(port, id, &payload), Ok(Call::Unhandled(_)) | Err(_)),
            "{id} did not decode"
        );
    }
}

#[test]
fn the_dock_reply_is_four_floats_the_reason_and_the_orientation() {
    // Big Sur's Dock at the time: x 43, y 730, 1193 by 70 as floats, reason 5, orientation 2.
    let reply = GetDockRectWithReasonReply {
        rect: Rect::new(point2(43.0, 730.0), size2(1193.0, 70.0)),
        reason: DockReason(5),
        orientation: DockOrientation::Bottom,
    };
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::DOCK_RECT_REPLY,
        &[],
    );
    assert_eq!(ours, recorded);
}

#[test]
fn the_death_watch_and_array_replies_have_the_recorded_shape() {
    let reply = SessionDeathWatchPortReply {
        port: PortHandle::SESSION,
    };
    let (mut ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::DEATH_WATCH_REPLY,
        &[],
    );
    ours[28..32].copy_from_slice(&recorded[28..32]);
    assert_eq!(ours, recorded);
    // An array reply with no bytes: one out-of-line descriptor of size 0, the NDR record and a zero length.
    let reply = ArrayReply::<GetDevices>::new(Plist::default());
    let payload = ReplyMessage::encode(&reply);
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.descriptors.len(), 1);
    assert_eq!(message.header.size, 56);
    assert_eq!(message.header.id, MessageId(29755));
    assert_eq!(recorded::DEVICES_REPLY.len(), 56);
}

#[test]
fn an_array_replys_count_is_in_the_unit_of_its_routine() {
    /// The reply with what depends on the sender's own memory and ports (the header's bits and reply port, the
    /// region's address and deallocate flag) as in `recorded`.
    fn ours<R: ArrayRoutine>(array: R::Array, recorded: &[u8; 56]) -> Vec<u8> {
        let mut reply = ReplyMessage::encode(&ArrayReply::<R>::new(array));
        reply.truncate(recorded.len());
        for owned in [0..4, 8..20, 28..37] {
            reply[owned.clone()].copy_from_slice(&recorded[owned]);
        }
        reply
    }
    // One `u64` id: 8 bytes out of line and a count of 1.
    let one = 1u64.to_le_bytes().to_vec();
    assert_eq!(
        ours::<CopySpaces>(one.clone(), &recorded::SPACES_REPLY),
        recorded::SPACES_REPLY
    );
    assert_eq!(
        ours::<CopySpacesForWindows>(one, &recorded::SPACES_FOR_WINDOWS_REPLY),
        recorded::SPACES_FOR_WINDOWS_REPLY
    );
    // 827 bytes of property list and a count of 827.
    assert_eq!(
        ours::<GetDevices>(RECORDED_DEVICES, &recorded::DEVICES_REPLY),
        recorded::DEVICES_REPLY
    );
    // Two ids, which no recording has: 16 bytes and a count of 2.
    let two = ours::<CopySpaces>([1u64, 2].as_bytes().to_vec(), &recorded::SPACES_REPLY);
    assert_eq!((two[40], two[52]), (16, 2));
}

#[test]
fn every_routine_is_in_the_table_under_its_name() {
    use crate::routine::Routine;
    let named: [(Option<&Routine>, &str); 19] = [
        (
            SetProcessNotifyInterests::routine(),
            "SetProcessNotifyInterests",
        ),
        (
            SetConnectionNotifyInterests::routine(),
            "SetConnectionNotifyInterests",
        ),
        (SetNotifications::routine(), "SetNotifications"),
        (SetGestureEventSubmask::routine(), "SetGestureEventSubmask"),
        (
            PackagesEnableConnectionWindowModificationNotifications::routine(),
            "PackagesEnableConnectionWindowModificationNotifications",
        ),
        (
            PackagesEnableConnectionOcclusionNotifications::routine(),
            "PackagesEnableConnectionOcclusionNotifications",
        ),
        (CreateApplication::routine(), "CreateApplication"),
        (SetFrontProcess::routine(), "SetFrontProcess"),
        (GetAppearanceTheme::routine(), "GetAppearanceTheme"),
        (
            GetSystemUIHasRTLDirection::routine(),
            "GetSystemUIHasRTLDirection",
        ),
        (
            ServerMightHaveAcceleration::routine(),
            "ServerMightHaveAcceleration",
        ),
        (GetSpaceManagementMode::routine(), "GetSpaceManagementMode"),
        (GetDockRectWithReason::routine(), "GetDockRectWithReason"),
        (
            GetWindowServerTimebase::routine(),
            "GetWindowServerTimebase",
        ),
        (GetDebugOptions::routine(), "GetDebugOptions"),
        (SessionDeathWatchPort::routine(), "SessionDeathWatchPort"),
        (GetDevices::routine(), "GetDevices"),
        (GetDisplaySystemState::routine(), "GetDisplaySystemState"),
        (crate::shmem::GetEventShmem::routine(), "GetEventShmem"),
    ];
    for (routine, name) in named {
        assert_eq!(routine.map(|routine| routine.name), Some(name));
    }
    assert_eq!(
        crate::shmem::GetDisplayShmem::routine().map(|r| r.name),
        Some("GetDisplayShmem")
    );
    assert_eq!(
        crate::shmem::GetRealtimeDisplayInfoShmem::routine().map(|r| r.name),
        Some("GetRealtimeDisplayInfoShmem")
    );
}

#[test]
fn a_wrong_sized_list_is_refused() {
    let mut payload = forwarded(&recorded::SET_CONNECTION_INTERESTS);
    // The count says 2, the message holds 3 words.
    payload[32..36].copy_from_slice(&2u32.to_le_bytes());
    let message = Message::parse(&payload).unwrap();
    assert_eq!(
        SetConnectionNotifyInterests::decode(&message),
        Err(MigError::BadArguments)
    );
}

#[test]
fn the_occlusion_switch_and_the_display_system_state_decode_from_the_recording() {
    let Call::EnableOcclusionNotifications(switch) =
        call(PortKind::Connection, &recorded::ENABLE_OCCLUSION)
    else {
        panic!("wrong routine");
    };
    assert_eq!(switch.enable, Word(1));
    let Call::GetDisplaySystemState(state) =
        call(PortKind::Session, &recorded::DISPLAY_SYSTEM_STATE)
    else {
        panic!("wrong routine");
    };
    assert_eq!(state.seed, DisplayStateSeed(0));
    // The seed is one little-endian number, low word first, right after the NDR.
    let ask = GetDisplaySystemState {
        seed: DisplayStateSeed(0x0807_0605_0403_0201),
    };
    let bytes = RequestMessage::encode(&ask);
    assert_eq!(bytes.len(), 40);
    assert_eq!(bytes[32..], [1, 2, 3, 4, 5, 6, 7, 8]);
    let decoded = GetDisplaySystemState::decode(&Message::parse(&bytes).unwrap());
    assert_eq!(decoded, Ok(ask));
    // The recorded reply is complex with one out-of-line descriptor, as ours is.
    let reply = ArrayReply::<GetDisplaySystemState>::new(Vec::new());
    let ours = ReplyMessage::encode(&reply);
    let ours = Message::parse(&ours).unwrap();
    let theirs = Message::parse(&recorded::DISPLAY_SYSTEM_STATE_REPLY).unwrap();
    assert_eq!(ours.descriptors.len(), theirs.descriptors.len());
    assert_eq!(ours.header.id, theirs.header.id);
    assert_eq!(ours.header.size, 56);
}

#[test]
fn every_field_of_a_reply_has_its_own_place() {
    fn body(reply: &impl ReplyMessage) -> Vec<u8> {
        Message::parse(&reply.encode()).unwrap().body[8..].to_vec()
    }
    assert_eq!(
        body(&SetNotificationsReply {
            status: ReturnCode::SUCCESS,
            word: ProcessNotificationMask::from_bits_retain(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetAppearanceThemeReply {
            theme: AppearanceTheme(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetDebugOptionsReply {
            options: Word(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetSystemUIHasRTLDirectionReply { rtl: true }),
        [0, 0, 0, 0, 1, 0, 0, 0]
    );
    assert_eq!(
        body(&ServerMightHaveAccelerationReply { accelerated: true }),
        [0, 0, 0, 0, 1, 0, 0, 0]
    );
    assert_eq!(
        body(&GetSpaceManagementModeReply {
            mode: 0x0807_0605_0403_0201
        }),
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
    assert_eq!(
        body(&GetWindowServerTimebaseReply {
            numerator: 0x0403_0201,
            denominator: 0x0807_0605
        }),
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
}

#[test]
fn whole_replies_the_recordings_do_not_pin() {
    fn payload<const N: usize>(words: [u32; N]) -> Vec<u8> {
        words.map(u32::to_le_bytes).concat()
    }
    // The three bytes after a switch's boolean, which Big Sur leaves uninitialized, are zero.
    let modification = PackagesEnableConnectionWindowModificationNotificationsReply { value: true };
    let expected = [0, 40, 0, 0, 0, 29572, 0, 1, 0, 1];
    assert_eq!(modification.encode(), payload(expected));
    let occlusion = PackagesEnableConnectionOcclusionNotificationsReply { value: true };
    let expected = [0, 40, 0, 0, 0, 29570, 0, 1, 0, 1];
    assert_eq!(occlusion.encode(), payload(expected));

    // A status that is not success is all there is: `procNotFound`, -600.
    let refused = SetNotificationsReply {
        status: ReturnCode(-600),
        word: ProcessNotificationMask::from_bits_retain(2),
    };
    let expected = [0, 36, 0, 0, 0, 29419, 0, 1, 0xffff_fda8];
    assert_eq!(refused.encode(), payload(expected));

    let watch = SessionDeathWatchPortReply {
        port: PortHandle(2),
    };
    let expected = [0x8000_0000, 40, 0, 0, 0, 29104, 1, 2, 0, 0x14_0000];
    assert_eq!(watch.encode(), payload(expected));

    let dock = GetDockRectWithReasonReply {
        rect: Rect::new(point2(-1.0, 2.0), size2(3.0, 4.0)),
        reason: DockReason(5),
        orientation: DockOrientation::Other(6),
    };
    #[rustfmt::skip]
    let expected = [
        0, 60, 0, 0, 0, 29547,
        0, 1, 0,
        0xbf80_0000, 0x4000_0000, 0x4040_0000, 0x4080_0000,
        5, 6,
    ];
    assert_eq!(dock.encode(), payload(expected));

    // Two `u64` ids: 16 bytes after the message, and a count of 2.
    let spaces = ArrayReply::<CopySpaces>::new([3u64, 4].as_bytes().to_vec());
    #[rustfmt::skip]
    let expected = [
        0x8000_0000, 56, 0, 0, 0, 29624, 1,
        0, 0, 0x0100_0101, 16,
        0, 1, 2,
        3, 0, 4, 0,
    ];
    assert_eq!(spaces.encode(), payload(expected));
}

/// The 24 bytes of the Dock's rectangle, which it both broadcasts and sets: (43, 730, 1193, 70), reason 5, at the bottom.
const DOCK_RECT: [u32; 6] = [0x422c_0000, 0x4436_8000, 0x4495_2000, 0x428c_0000, 5, 2];

#[test]
fn the_dock_sets_and_broadcasts_its_rectangle_as_recorded() {
    let recorded = |words: &[u32]| {
        words
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let rect = recorded(&DOCK_RECT);
    let set = SetDockRectWithReason {
        rect: Rect::new(point2(43.0, 730.0), size2(1193.0, 70.0)),
        reason: DockReason(5),
        orientation: DockOrientation::Bottom,
    };
    let bytes = [&recorded(&[0, 56, 0, 0, 0, 29446, 0, 1])[..], &rect].concat();
    assert_eq!(set.encode(), bytes);
    assert_eq!(
        SetDockRectWithReason::decode(&Message::parse(&bytes).unwrap()),
        Ok(set)
    );
    let post = PostBroadcastNotification {
        kind: NotifyKind::DOCK_RECT,
        payload: rect.clone(),
    };
    let bytes = [
        &recorded(&[0, 64, 0, 0, 0, 29322, 0, 1, 1201, 24])[..],
        &rect,
    ]
    .concat();
    assert_eq!(post.encode(), bytes);
    assert_eq!(
        PostBroadcastNotification::decode(&Message::parse(&bytes).unwrap()),
        Ok(post)
    );
}

#[test]
fn a_broadcast_is_as_long_as_its_count_padded_to_four() {
    let decoded = |count: u32, bytes: &[u8]| {
        let body = [
            &[0; 8][..],
            &1200_u32.to_le_bytes(),
            &count.to_le_bytes(),
            bytes,
        ]
        .concat();
        let payload = crate::message::MessageBuilder::request(PostBroadcastNotification::ID)
            .body(&body)
            .build();
        PostBroadcastNotification::decode(&Message::parse(&payload).unwrap())
            .map(|post| post.payload)
    };
    assert_eq!(decoded(0, &[]), Ok(vec![]));
    assert_eq!(decoded(3, b"abc\0"), Ok(b"abc".to_vec()));
    assert_eq!(decoded(0x4000, &[1; 0x4000]), Ok(vec![1; 0x4000]));
    for (count, bytes) in [
        (4, &b"abcdefgh"[..]),
        (5, b"abcd"),
        (u32::MAX, b"abcd"),
        (0x4001, &[1; 0x4004]),
    ] {
        assert_eq!(
            decoded(count, bytes),
            Err(MigError::BadArguments),
            "{count}"
        );
    }
}

#[test]
fn how_long_an_app_is_unresponsive_is_a_float() {
    let words = |reply: EventAppUnresponsiveStatusReply| {
        reply.encode()[24..]
            .as_chunks()
            .0
            .iter()
            .map(|&word| u32::from_le_bytes(word))
            .collect::<Vec<_>>()
    };
    // The recorded reply for an app that takes its events.
    let responsive = EventAppUnresponsiveStatusReply::default();
    assert_eq!(words(responsive), [0, 1, 0, 0, 0]);
    let stuck = EventAppUnresponsiveStatusReply {
        unresponsive_for: Duration::from_millis(2500),
        flags: UnresponsiveFlags::from_bits_retain(3),
    };
    assert_eq!(words(stuck), [0, 1, 0, 0x4020_0000, 3]);
}
