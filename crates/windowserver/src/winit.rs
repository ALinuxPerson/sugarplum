//! The nested winit backend: a window on the host compositor.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopHandle, LoopSignal, PostAction};
use smithay::backend::input::AbsolutePositionEvent;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Frame, Renderer, TextureFilter};
use smithay::backend::winit::{self, WinitEvent, WinitGraphicsBackend};
use smithay::reexports::winit::dpi::LogicalSize;
use smithay::reexports::winit::window::WindowAttributes;
use smithay::utils::{Physical, Point, Transform};
use sugarplum_models::{DisplayScale, ScreenshotError};
use sugarplum_skylight_protocol::connection::SessionUser;
use sugarplum_windowserver_base::mach::MachWindowServer;
use sugarplum_windowserver_base::{Config, FADE_STEP, Input};

use crate::compositor::{Compositor, IDLE_REDRAW, Mappings, insert_error};
use crate::input;
use crate::ipc::IpcServer;
use crate::scene::{self, Layout, Scene};
use crate::screenshot::{self, Failure};

struct State {
    compositor: Compositor,
    backend: WinitGraphicsBackend<GlesRenderer>,
    scene: Scene<GlesTexture>,
    layout: Layout,
    pointer: Option<Point<f64, Physical>>,
    /// Whether the host's cursor is hidden over our window, because an app hides it. The cursor is the host's to draw.
    cursor_hidden: bool,
    screenshot_dir: PathBuf,
    needs_redraw: bool,
    last_redraw: Instant,
    /// A rendering error, which ends the loop.
    failure: Option<anyhow::Error>,
    signal: LoopSignal,
    handle: LoopHandle<'static, State>,
    /// Whether the timer that steps window fades is armed. It is only while one runs or a front app report waits.
    fade_timer: bool,
}

pub fn run(
    mut config: Config,
    session_user: SessionUser,
    scale: Option<u32>,
    ipc: IpcServer,
    screenshot_dir: &Path,
) -> anyhow::Result<()> {
    let desktop = config.desktop;
    let mut event_loop: EventLoop<'static, State> = EventLoop::try_new()?;
    let handle = event_loop.handle();

    let attributes = WindowAttributes::default()
        .with_surface_size(LogicalSize::new(
            f64::from(desktop.width),
            f64::from(desktop.height),
        ))
        .with_title("Sugarplum (Smithay Wayland)")
        .with_visible(true);
    // winit::Error is not Send, so anyhow cannot wrap it.
    let (backend, events) = winit::init_from_attributes::<GlesRenderer>(attributes)
        .map_err(|error| anyhow::anyhow!("could not start the winit backend: {error}"))?;
    let host_scale = backend.scale_factor();
    config.scale = scale.map_or_else(|| scene::backing_scale(host_scale), DisplayScale::new);
    let backing_scale = config.scale.get();
    let layout = Layout::at_scale(backend.window_size(), desktop, host_scale);
    let server = MachWindowServer::new(config, session_user, Mappings::default());
    let compositor = Compositor::new(server, ipc, screenshot_dir.to_path_buf());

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
        "Smithay nested Wayland compositor started (window={}x{} output={}x{} scale={} backing_scale={})",
        desktop.width,
        desktop.height,
        layout.output.w,
        layout.output.h,
        layout.scale,
        backing_scale
    );

    let mut state = State {
        compositor,
        backend,
        scene: Scene::default(),
        layout,
        pointer: None,
        cursor_hidden: false,
        screenshot_dir: screenshot_dir.to_path_buf(),
        needs_redraw: true,
        last_redraw: Instant::now(),
        failure: None,
        signal: event_loop.get_signal(),
        handle: handle.clone(),
        fade_timer: false,
    };
    // Ask for the first frame.
    state.after_dispatch();
    event_loop.run(None, &mut state, State::after_dispatch)?;
    state.failure.map_or(Ok(()), Err)
}

impl State {
    fn refresh_layout(&mut self) -> Layout {
        let host_scale = self.backend.scale_factor();
        let layout = Layout::at_scale(
            self.backend.window_size(),
            self.compositor.server.server().desktop(),
            host_scale,
        );
        if layout != self.layout {
            tracing::info!(
                output = %format_args!("{}x{}", layout.output.w, layout.output.h),
                host_scale,
                scale = layout.scale,
                offset = %format_args!("{},{}", layout.offset.x, layout.offset.y),
                "winit layout updated"
            );
            self.layout = layout;
        }
        layout
    }

    fn on_winit(&mut self, event: WinitEvent) {
        match event {
            WinitEvent::Resized { .. } => {
                self.refresh_layout();
                self.needs_redraw = true;
            }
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
                self.needs_redraw |= self.compositor.input(Input::ReleaseAll).redraw;
            }
            WinitEvent::Input(event) => {
                let layout = self.refresh_layout();
                let input = input::translate(event, |event| {
                    let pixel = Point::from((event.x(), event.y()));
                    self.pointer = Some(pixel);
                    layout.output_to_desktop(pixel)
                });
                if let Some(input) =
                    input.filter(|input| allows_input(input, &layout, self.pointer))
                {
                    self.needs_redraw |= self.compositor.input(input).redraw;
                }
            }
            _ => {}
        }
    }

    /// Step the fades one frame, and keep stepping while any runs or a front app report waits.
    fn fade_step(&mut self) -> TimeoutAction {
        if self.compositor.tick() {
            self.needs_redraw = true;
        }
        if self.compositor.needs_ticks() {
            TimeoutAction::ToDuration(FADE_STEP)
        } else {
            self.fade_timer = false;
            TimeoutAction::Drop
        }
    }

    /// Arm the timer that steps fades and ends the wait for a front app report, when either has begun and none
    /// is armed. The loop is otherwise event driven, so nothing ticks at other times.
    fn arm_fade_timer(&mut self) {
        if self.fade_timer || !self.compositor.needs_ticks() {
            return;
        }
        self.fade_timer = true;
        let timer = Timer::from_duration(FADE_STEP);
        if self
            .handle
            .insert_source(timer, |_, _, state| state.fade_step())
            .is_err()
        {
            self.fade_timer = false;
        }
    }

    /// Act on what the dispatched events left to do.
    fn after_dispatch(&mut self) {
        self.service_screenshots();
        self.follow_cursor();
        if self.needs_redraw {
            // winit answers with [`WinitEvent::Redraw`] once the host
            // compositor is ready for another frame.
            self.backend.window().request_redraw();
        }
        self.arm_fade_timer();
        self.compositor.flush();
    }

    /// Hide or show the host's cursor over our window, as the server's is.
    fn follow_cursor(&mut self) {
        let hidden = self.compositor.server.server().cursor_position().is_none();
        if hidden != self.cursor_hidden {
            self.cursor_hidden = hidden;
            self.backend.window().set_cursor_visible(!hidden);
        }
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
        self.compositor.tick();
        let layout = self.refresh_layout();
        if layout.output.w <= 0 || layout.output.h <= 0 {
            self.needs_redraw = false;
            return Ok(());
        }
        {
            let (renderer, mut framebuffer) = self.backend.bind()?;
            renderer.downscale_filter(TextureFilter::Linear)?;
            self.scene
                .import_dirty(renderer, &mut self.compositor.server);
            renderer.upscale_filter(self.scene.filter(self.compositor.server.server(), &layout))?;
            let mut frame =
                renderer.render(&mut framebuffer, layout.output, Transform::Flipped180)?;
            scene::draw(
                &mut frame,
                &self.scene,
                self.compositor.server.server(),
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
            let result = if request.wants_output() {
                Err(Failure::new(
                    ScreenshotError::Unsupported,
                    "output screenshots need the drm backend",
                ))
            } else {
                let server = &mut self.compositor.server;
                let cursor = server
                    .server()
                    .cursor_position()
                    .filter(|_| request.wants_cursor());
                screenshot::render_desktop(self.backend.renderer(), &mut self.scene, server, cursor)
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

fn allows_input(input: &Input, layout: &Layout, pointer: Option<Point<f64, Physical>>) -> bool {
    !matches!(input, Input::Button { down: true, .. })
        || pointer.is_some_and(|p| layout.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{DesktopSize, EvdevCode};

    #[test]
    fn margins_block_presses_but_allow_drag_releases() {
        let layout = Layout::at_scale((3420, 2004).into(), DesktopSize::new(1280, 800), 2.0);
        let button = |down| Input::Button {
            code: EvdevCode(272),
            down,
        };
        for p in [(429., 202.), (430., 201.), (2990., 202.), (430., 1802.)] {
            assert!(!allows_input(&button(true), &layout, Some(p.into())));
            assert!(allows_input(&button(false), &layout, Some(p.into())));
        }
        assert!(allows_input(
            &button(true),
            &layout,
            Some((430., 202.).into())
        ));
    }
}
