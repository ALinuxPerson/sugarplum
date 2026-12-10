mod ipc;

use std::env;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use ipc::{AquaIpcMsg, IpcServer, AQUA_MAGIC, OP_KEYBOARD_KEY, OP_POINTER_BUTTON, OP_POINTER_MOTION};
use smithay::backend::allocator::Fourcc;
use smithay::backend::input::{
    AbsolutePositionEvent, ButtonState, InputEvent, KeyboardKeyEvent, PointerButtonEvent,
};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{Color32F, Frame, ImportMem, Renderer};
use smithay::backend::winit::{self, WinitEvent};
use smithay::utils::{Physical, Rectangle, Size, Transform};

fn parse_args() -> (PathBuf, u32, u32) {
    let mut socket = PathBuf::from("/tmp/aqua-windowserver.sock");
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let (socket_path, width, height) = parse_args();
    let mut ipc = IpcServer::bind(&socket_path)?;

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
            WinitEvent::Input(input_evt) => match input_evt {
                InputEvent::PointerMotionAbsolute { event, .. } => {
                    let x = event.x_transformed(win_size.w) as i32;
                    let y = event.y_transformed(win_size.h) as i32;
                    ipc.send_input_to_clients(AquaIpcMsg {
                        magic: AQUA_MAGIC,
                        op: OP_POINTER_MOTION,
                        wid: 0,
                        pid: 0,
                        x,
                        y,
                        w: 0,
                        h: 0,
                        arg0: 0,
                        seq: 0,
                        text: [0; 24],
                    });
                }
                InputEvent::PointerButton { event, .. } => {
                    let pressed = match event.state() {
                        ButtonState::Pressed => 1,
                        ButtonState::Released => 0,
                    };
                    ipc.send_input_to_clients(AquaIpcMsg {
                        magic: AQUA_MAGIC,
                        op: OP_POINTER_BUTTON,
                        wid: 0,
                        pid: 0,
                        x: 0,
                        y: 0,
                        w: event.button_code(),
                        h: 0,
                        arg0: pressed,
                        seq: 0,
                        text: [0; 24],
                    });
                }
                InputEvent::Keyboard { event, .. } => {
                    let pressed = match event.state() {
                        smithay::backend::input::KeyState::Pressed => 1,
                        smithay::backend::input::KeyState::Released => 0,
                    };
                    ipc.send_input_to_clients(AquaIpcMsg {
                        magic: AQUA_MAGIC,
                        op: OP_KEYBOARD_KEY,
                        wid: 0,
                        pid: 0,
                        x: 0,
                        y: 0,
                        w: event.key_code().raw(),
                        h: 0,
                        arg0: pressed,
                        seq: 0,
                        text: [0; 24],
                    });
                }
                _ => {}
            },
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

                for win in ipc.windows.values() {
                    if !win.mapped {
                        continue;
                    }
                    if let Some(tex) = win.texture.as_ref() {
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
