//! Smithay input events in the terms the server routes.

use smithay::backend::input::{
    ButtonState, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, PointerButtonEvent,
};
use sugarplum_models::{DesktopPoint, EvdevCode, XkbKeycode};
use sugarplum_windowserver_base::Input;

/// The server's input for a backend event, or `None` for events it ignores.
/// `map_absolute` converts an absolute motion event to a desktop position.
/// Relative motion depends on the output's scale, so backends handle it.
pub fn translate<B: InputBackend>(
    event: InputEvent<B>,
    map_absolute: impl FnOnce(&B::PointerMotionAbsoluteEvent) -> DesktopPoint,
) -> Option<Input> {
    Some(match event {
        InputEvent::PointerMotionAbsolute { event, .. } => Input::Motion(map_absolute(&event)),
        InputEvent::PointerButton { event, .. } => Input::Button {
            code: EvdevCode(event.button_code()),
            down: event.state() == ButtonState::Pressed,
        },
        InputEvent::Keyboard { event, .. } => Input::Key {
            code: XkbKeycode(event.key_code().raw()),
            down: event.state() == KeyState::Pressed,
        },
        _ => return None,
    })
}
