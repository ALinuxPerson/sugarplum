mod ipc;

use std::env;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use a4d_base::{
    AQUA_MAGIC, AquaIpcMsg, OP_KEYBOARD_KEY, OP_POINTER_BUTTON, OP_POINTER_MOTION, SOCKET_PATH,
};
use ipc::IpcServer;
use smithay::backend::allocator::Fourcc;
use smithay::backend::input::{
    AbsolutePositionEvent, ButtonState, InputEvent, KeyboardKeyEvent, PointerButtonEvent,
};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{Color32F, Frame, ImportMem, Renderer};
use smithay::backend::winit::{self, WinitEvent};
use smithay::utils::{Physical, Rectangle, Size, Transform};

fn parse_args() -> (PathBuf, u32, u32) {
    let mut socket = PathBuf::from(SOCKET_PATH);
    let mut width = 1280u32;
    let mut height = 800u32;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => {
                if let Some(v) = args.next() {
                    socket = PathBuf::from(v);
                }
            }
            "--width" => {
                if let Some(v) = args.next() {
                    width = v.parse().unwrap_or(width);
                }
            }
            "--height" => {
                if let Some(v) = args.next() {
                    height = v.parse().unwrap_or(height);
                }
            }
            _ => {}
        }
    }
    (socket, width, height)
}

fn keyboard_layout_from_env() -> String {
    let non_empty = |name: &str| env::var(name).ok().filter(|v| !v.trim().is_empty());
    let raw = non_empty("AQUA_KEYBOARD_LAYOUT").or_else(|| {
        non_empty("XKB_DEFAULT_LAYOUT").map(|layout| match non_empty("XKB_DEFAULT_VARIANT") {
            Some(variant) => format!("{}:{}", first_entry(&layout), first_entry(&variant)),
            None => layout,
        })
    });
    let first = raw.as_deref().map(first_entry).filter(|v| !v.is_empty()).unwrap_or("us");
    let mut end = first.len().min(23);
    while !first.is_char_boundary(end) {
        end -= 1;
    }
    first[..end].to_string()
}

fn first_entry(value: &str) -> &str {
    value.split(',').next().unwrap_or("").trim()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let log_file = env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join("aqua4darling-work/logs/windowserver.log"))
        .unwrap_or_else(|| env::temp_dir().join("aqua4darling-windowserver.log"));
    a4d_logging::init(&[log_file])?;

    let (socket_path, width, height) = parse_args();
    let mut ipc = IpcServer::bind(&socket_path)?;
    let keyboard_layout = keyboard_layout_from_env();
    tracing::info!("keyboard layout {}", keyboard_layout);
    ipc.set_keyboard_layout(keyboard_layout);

    let (mut backend, mut winit_evt_loop) = winit::init::<GlesRenderer>()?;
    backend.window().set_title("aqua4darling (Smithay Wayland)");
    let _ = backend
        .window()
        .request_inner_size(smithay::reexports::winit::dpi::LogicalSize::new(
            width as f64,
            height as f64,
        ));

    tracing::info!(
        "Smithay nested Wayland compositor started (window={}x{})",
        width,
        height
    );

    let mut needs_redraw = true;
    let mut last_redraw = Instant::now();
    let mut pointer = (0, 0);
    let mut keyboard_focus = None;
    let mut pointer_grab = None;

    loop {
        let mut should_exit = false;
        let win_size = backend.window_size();
        winit_evt_loop.dispatch_new_events(|event| match event {
            WinitEvent::Resized { .. } | WinitEvent::Redraw => {
                needs_redraw = true;
            }
            WinitEvent::CloseRequested => {
                should_exit = true;
            }
            WinitEvent::Focus(false) => {
                pointer_grab = None;
            }
            WinitEvent::Input(input_evt) => {
                let (op, code, pressed, target) = match input_evt {
                    InputEvent::PointerMotionAbsolute { event, .. } => {
                        pointer = (
                            event.x_transformed(win_size.w) as i32,
                            event.y_transformed(win_size.h) as i32,
                        );
                        tracing::debug!("pointer at {},{}", pointer.0, pointer.1);
                        let target = pointer_grab.or_else(|| ipc.window_at(pointer.0, pointer.1));
                        (OP_POINTER_MOTION, 0, 0, target)
                    }
                    InputEvent::PointerButton { event, .. } => {
                        let pressed = event.state() == ButtonState::Pressed;
                        let target = pointer_grab.or_else(|| ipc.window_at(pointer.0, pointer.1));
                        if event.button_code() == 0x110 {
                            pointer_grab = if pressed { target } else { None };
                            if let Some(key) = target.filter(|key| {
                                pressed && !ipc.windows[key].is_menubar()
                            }) {
                                keyboard_focus = Some(key);
                                needs_redraw |= ipc.activate(key.0);
                            }
                        }
                        (
                            OP_POINTER_BUTTON,
                            event.button_code(),
                            i32::from(pressed),
                            target,
                        )
                    }
                    InputEvent::Keyboard { event, .. } => {
                        let pressed = event.state() == smithay::backend::input::KeyState::Pressed;
                        let target = keyboard_focus
                            .filter(|key| ipc.windows.get(key).is_some_and(|win| win.mapped))
                            .or_else(|| {
                                ipc.visible_windows()
                                    .rev()
                                    .find(|win| !win.is_menubar())
                                    .map(|win| (win.pid, win.wid))
                            });
                        (
                            OP_KEYBOARD_KEY,
                            event.key_code().raw(),
                            i32::from(pressed),
                            target,
                        )
                    }
                    _ => return,
                };
                if let Some(target) = target {
                    if op == OP_KEYBOARD_KEY {
                        needs_redraw |= ipc.activate(target.0);
                    }
                    ipc.send_input(
                        target,
                        AquaIpcMsg {
                            magic: AQUA_MAGIC,
                            op,
                            wid: 0,
                            pid: 0,
                            x: pointer.0,
                            y: pointer.1,
                            w: code,
                            h: 0,
                            arg0: pressed,
                            seq: 0,
                            text: [0; 24],
                        },
                    );
                }
            }
            _ => {}
        });

        if should_exit {
            tracing::info!("close requested; exiting");
            break;
        }

        if ipc.poll() {
            needs_redraw = true;
        }

        if needs_redraw || last_redraw.elapsed() >= Duration::from_millis(250) {
            let size = backend.window_size();
            {
                let (renderer, mut framebuffer) = backend.bind()?;

                for win in ipc.windows.values_mut() {
                    if win.dirty && win.w > 0 && win.h > 0 {
                        if let Some(mmap) = win.mmap.as_ref() {
                            let expected = (win.h as usize) * (win.stride as usize);
                            if mmap.len() >= expected {
                                match renderer.import_memory(
                                    &mmap[..expected],
                                    Fourcc::Argb8888,
                                    Size::from((win.w as i32, win.h as i32)),
                                    false,
                                ) {
                                    Ok(tex) => {
                                        win.texture = Some(tex);
                                        win.dirty = false;
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            "import_memory failed pid={} wid={}: {e:?}",
                                            win.pid,
                                            win.wid
                                        );
                                    }
                                }
                            }
                        }
                    }
                }

                let mut frame = renderer.render(&mut framebuffer, size, Transform::Flipped180)?;
                let full_rect = Rectangle::<i32, Physical>::from_size(size);
                frame.clear(Color32F::new(0.12, 0.14, 0.18, 1.0), &[full_rect])?;

                for win in ipc.visible_windows() {
                    if let Some(tex) = win.texture.as_ref() {
                        if win.is_menubar() {
                            let strip = Rectangle::<i32, Physical>::from_size(
                                (size.w, 24.min(size.h)).into(),
                            );
                            frame.draw_solid(
                                strip,
                                &[strip],
                                Color32F::new(0.88, 0.90, 0.94, 1.0),
                            )?;
                        }
                        let src = Rectangle::from_size(Size::from((win.w as f64, win.h as f64)));
                        let dst = Rectangle::<i32, Physical>::new(
                            (win.x, win.y).into(),
                            Size::from((win.w as i32, win.h as i32)),
                        );
                        let dmg = [Rectangle::<i32, Physical>::from_size(dst.size)];
                        frame.render_texture_from_to(
                            tex,
                            src,
                            dst,
                            &dmg,
                            &[],
                            Transform::Normal,
                            1.0,
                            None,
                            &[],
                        )?;
                    }
                }
                let _ = frame.finish()?;
            }
            backend.submit(None)?;
            needs_redraw = false;
            last_redraw = Instant::now();
        }

        thread::sleep(Duration::from_millis(8));
    }

    Ok(())
}
