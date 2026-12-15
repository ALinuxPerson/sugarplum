//! The nested winit backend: a window on the host compositor.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopSignal, PostAction};
use smithay::backend::input::AbsolutePositionEvent;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Frame, Renderer};
use smithay::backend::winit::{self, WinitEvent, WinitGraphicsBackend};
use smithay::utils::{Physical, Size, Transform};
use sugarplum_models::{DesktopPoint, ScreenshotError};
use sugarplum_windowserver_base::Input;

use crate::compositor::{Compositor, IDLE_REDRAW, insert_error};
use crate::input;
use crate::scene::{self, Layout, Scene};
use crate::screenshot::{self, Failure};

struct State {
    compositor: Compositor,
    backend: WinitGraphicsBackend<GlesRenderer>,
    scene: Scene<GlesTexture>,
    screenshot_dir: PathBuf,
    needs_redraw: bool,
    last_redraw: Instant,
    /// A rendering error, which ends the loop.
    failure: Option<anyhow::Error>,
    signal: LoopSignal,
}

pub fn run(compositor: Compositor, screenshot_dir: &Path) -> anyhow::Result<()> {
    let desktop = compositor.server.desktop();
    let mut event_loop: EventLoop<'static, State> = EventLoop::try_new()?;
    let handle = event_loop.handle();

    // winit::Error is not Send, so anyhow cannot wrap it.
    let (backend, events) = winit::init::<GlesRenderer>()
        .map_err(|error| anyhow::anyhow!("could not start the winit backend: {error}"))?;
    backend.window().set_title("Sugarplum (Smithay Wayland)");
    let _ = backend.window().request_surface_size(
        smithay::reexports::winit::dpi::LogicalSize::new(
            f64::from(desktop.width),
            f64::from(desktop.height),
        )
        .into(),
    );

    handle
        .insert_source(events, |event, _, state| state.on_winit(event))
        .map_err(insert_error)?;
    handle
        .insert_source(compositor.client_source()?, |_, _, state| {
            if state.compositor.poll() {
                state.needs_redraw = true;
            }
            Ok(PostAction::Continue)
        })
        .map_err(insert_error)?;
    handle
        .insert_source(Timer::from_duration(IDLE_REDRAW), |_, _, state| {
            TimeoutAction::ToDuration(state.idle())
        })
        .map_err(insert_error)?;

    tracing::info!(
        "Smithay nested Wayland compositor started (window={}x{})",
        desktop.width,
        desktop.height
    );

    let mut state = State {
        compositor,
        backend,
        scene: Scene::default(),
        screenshot_dir: screenshot_dir.to_path_buf(),
        needs_redraw: true,
        last_redraw: Instant::now(),
        failure: None,
        signal: event_loop.get_signal(),
    };
    // Ask for the first frame.
    state.after_dispatch();
    event_loop.run(None, &mut state, State::after_dispatch)?;
    state.failure.map_or(Ok(()), Err)
}

impl State {
    fn on_winit(&mut self, event: WinitEvent) {
        match event {
            WinitEvent::Resized { .. } => self.needs_redraw = true,
            WinitEvent::Redraw => {
                if let Err(error) = self.render() {
                    self.failure = Some(error);
                    self.signal.stop();
                }
            }
            WinitEvent::CloseRequested => {
                tracing::info!("close requested; exiting");
                self.signal.stop();
            }
            WinitEvent::Focus(false) => {
                let _ = self.compositor.input(Input::ReleaseAll);
            }
            WinitEvent::Input(event) => {
                // The window's pixels are desktop points here.
                let size = self.backend.window_size();
                let input = input::translate(event, |event| {
                    DesktopPoint::new(
                        event.x_transformed(size.w) as i32,
                        event.y_transformed(size.h) as i32,
                    )
                });
                if let Some(input) = input {
                    self.needs_redraw |= self.compositor.input(input).redraw;
                }
            }
            _ => {}
        }
    }

    /// Act on what the dispatched events left to do.
    fn after_dispatch(&mut self) {
        self.service_screenshots();
        if self.needs_redraw {
            // winit answers with [`WinitEvent::Redraw`] once the host
            // compositor is ready for another frame.
            self.backend.window().request_redraw();
        }
        self.compositor.flush();
    }

    /// Returns how long to wait before the next call.
    fn idle(&mut self) -> Duration {
        self.compositor.resume_accepting();
        let elapsed = self.last_redraw.elapsed();
        if elapsed < IDLE_REDRAW {
            return IDLE_REDRAW - elapsed;
        }
        self.needs_redraw = true;
        IDLE_REDRAW
    }

    fn render(&mut self) -> anyhow::Result<()> {
        let size = self.backend.window_size();
        {
            let (renderer, mut framebuffer) = self.backend.bind()?;
            self.scene
                .import_dirty(renderer, &mut self.compositor.server);
            let layout = Layout::identity(size);
            let mut frame = renderer.render(&mut framebuffer, size, Transform::Flipped180)?;
            scene::draw(
                &mut frame,
                &self.scene,
                &self.compositor.server,
                &layout,
                None,
            )?;
            let _ = frame.finish()?;
        }
        self.backend.submit(None)?;
        self.needs_redraw = false;
        self.last_redraw = Instant::now();
        Ok(())
    }

    fn service_screenshots(&mut self) {
        for request in self.compositor.take_screenshots() {
            let size: Size<i32, Physical> = self.backend.window_size();
            let result = if request.wants_output() {
                Err(Failure::new(
                    ScreenshotError::Unsupported,
                    "output screenshots need the drm backend",
                ))
            } else if size.w <= 0 || size.h <= 0 {
                Err(Failure::new(ScreenshotError::Render, "window has no size"))
            } else {
                let server = &mut self.compositor.server;
                let cursor = request.wants_cursor().then(|| server.pointer_position());
                screenshot::render_desktop(
                    self.backend.renderer(),
                    &mut self.scene,
                    server,
                    size,
                    cursor,
                )
            };
            screenshot::complete(
                &mut self.compositor,
                &self.screenshot_dir,
                &request,
                "desktop",
                result,
            );
        }
    }
}
