//! The nested winit backend: a window on the host compositor.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopSignal};
use smithay::backend::input::AbsolutePositionEvent;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Frame, Renderer};
use smithay::backend::winit::{self, WinitEvent, WinitGraphicsBackend};
use smithay::utils::{Physical, Size, Transform};
use sugarplum_models::{DesktopPoint, ScreenshotError};
use sugarplum_windowserver_base::Input;

use crate::compositor::{Compositor, insert_error};
use crate::input;
use crate::scene::{self, Layout, Scene};
use crate::screenshot::{self, Failure};

const TICK: Duration = Duration::from_millis(8);
const IDLE_REDRAW: Duration = Duration::from_millis(250);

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
    backend.window().set_title("aqua4darling (Smithay Wayland)");
    let _ = backend
        .window()
        .request_inner_size(smithay::reexports::winit::dpi::LogicalSize::new(
            f64::from(desktop.width),
            f64::from(desktop.height),
        ));

    handle
        .insert_source(events, |event, _, state| state.on_winit(event))
        .map_err(insert_error)?;
    handle
        .insert_source(Timer::from_duration(TICK), |_, _, state| {
            state.tick();
            TimeoutAction::ToDuration(TICK)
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
    event_loop.run(None, &mut state, |_| {})?;
    state.failure.map_or(Ok(()), Err)
}

impl State {
    fn on_winit(&mut self, event: WinitEvent) {
        match event {
            WinitEvent::Resized { .. } | WinitEvent::Redraw => self.needs_redraw = true,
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

    fn tick(&mut self) {
        if self.compositor.poll() {
            self.needs_redraw = true;
        }
        if (self.needs_redraw || self.last_redraw.elapsed() >= IDLE_REDRAW)
            && let Err(error) = self.render()
        {
            self.failure = Some(error);
            self.signal.stop();
        }
        self.service_screenshots();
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
