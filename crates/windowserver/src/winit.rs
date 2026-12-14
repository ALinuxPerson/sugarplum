//! The nested winit backend: a window on the host compositor.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use smithay::backend::input::AbsolutePositionEvent;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{Frame, Renderer};
use smithay::backend::winit::{self, WinitEvent};
use smithay::utils::Transform;

use crate::input::InputRouter;
use crate::ipc::IpcServer;
use crate::scene::{self, Layout, Scene};
use crate::screenshot::{self, Failure};
use sugarplum_models::ScreenshotError;

pub fn run(
    mut ipc: IpcServer,
    width: u32,
    height: u32,
    screenshot_dir: &Path,
) -> anyhow::Result<()> {
    // winit::Error is not Send, so anyhow cannot wrap it.
    let (mut backend, mut winit_evt_loop) = winit::init::<GlesRenderer>()
        .map_err(|error| anyhow::anyhow!("could not start the winit backend: {error}"))?;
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
    let mut router = InputRouter::new(false);
    let mut scene = Scene::default();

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
                router.release_all(&mut ipc);
            }
            WinitEvent::Input(input_evt) => {
                let outcome = router.handle(&mut ipc, input_evt, |event| {
                    (
                        event.x_transformed(win_size.w) as i32,
                        event.y_transformed(win_size.h) as i32,
                    )
                });
                needs_redraw |= outcome.redraw;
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
                scene.import_dirty(renderer, &mut ipc);

                let layout = Layout::identity((size.w, size.h));
                let mut frame = renderer.render(&mut framebuffer, size, Transform::Flipped180)?;
                scene::draw(&mut frame, &scene, &ipc, &layout, None)?;
                let _ = frame.finish()?;
            }
            backend.submit(None)?;
            needs_redraw = false;
            last_redraw = Instant::now();
        }

        for request in ipc.take_screenshots() {
            let size = backend.window_size();
            let result = if request.wants_output() {
                Err(Failure::new(
                    ScreenshotError::Unsupported,
                    "output screenshots need the drm backend",
                ))
            } else if size.w <= 0 || size.h <= 0 {
                Err(Failure::new(ScreenshotError::Render, "window has no size"))
            } else {
                let cursor = request.wants_cursor().then_some(ipc.pointer.position);
                screenshot::render_desktop(
                    backend.renderer(),
                    &mut scene,
                    &mut ipc,
                    (size.w, size.h),
                    cursor,
                )
            };
            screenshot::complete(&mut ipc, screenshot_dir, &request, "desktop", result);
        }

        thread::sleep(Duration::from_millis(8));
    }

    Ok(())
}
