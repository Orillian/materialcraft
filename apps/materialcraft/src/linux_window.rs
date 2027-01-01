//! X11 can deliver several sizes from the same drag before allowing a redraw.
//! eframe configures the swapchain for the current window size on every one.
//! Forward only the last adjacent size, still before input, redraw or sleep.

use crate::start_failure;
use eframe::UserEvent;
use std::sync::{Mutex, PoisonError};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::WindowId;

pub(super) fn run_native(name: &str, options: eframe::NativeOptions, creator: eframe::AppCreator<'_>) -> Result<(), String> {
    // Wayland already combines size changes. Preserve eframe's own runner when
    // the backend is selected by a hook or when we cannot report its failures.
    let wayland = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()));
    if wayland || options.event_loop_builder.is_some() || !options.run_and_return || !WindowErrors::install() {
        return eframe::run_native(name, options, creator).map_err(|error| start_failure::message(&error));
    }

    let events = EventLoop::<UserEvent>::with_user_event().build().map_err(start_failure::window_message)?;
    let mut creation_failure = None;
    {
        // Keep app startup errors separate from native window failures.
        let creator: eframe::AppCreator<'_> =
            Box::new(|context| creator(context).inspect_err(|error| creation_failure = Some(start_failure::creation_message(error))));
        let app = eframe::create_native(name, options, creator, &events);
        let mut desktop = Desktop { app, pending: PendingSize::default() };
        events.run_app(&mut desktop).map_err(start_failure::window_message)?;
    }
    if let Some(message) = creation_failure {
        return Err(message);
    }
    if let Some(error) = ERRORS.take() {
        return Err(start_failure::window_message(error));
    }
    Ok(())
}

// create_native doesn't return the callback error that run_native reports.
// The pinned runner logs it before exiting. Preserve that diagnostic and the
// nonzero exit status. Never replace an installed application logger.
#[derive(Default)]
struct WindowErrors(Mutex<Option<String>>);

static ERRORS: WindowErrors = WindowErrors(Mutex::new(None));

impl WindowErrors {
    fn install() -> bool {
        if log::STATIC_MAX_LEVEL < log::LevelFilter::Error || log::set_logger(&ERRORS).is_err() {
            return false;
        }
        log::set_max_level(log::LevelFilter::Error);
        true
    }

    fn take(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl log::Log for WindowErrors {
    fn enabled(&self, record: &log::Metadata<'_>) -> bool {
        record.level() == log::Level::Error && record.target() == "eframe::native::run"
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(|| record.args().to_string());
        }
    }

    fn flush(&self) {}
}

#[derive(Default)]
struct PendingSize(Option<(WindowId, PhysicalSize<u32>)>);

impl PendingSize {
    fn push(&mut self, id: WindowId, event: WindowEvent, mut send: impl FnMut(WindowId, WindowEvent)) {
        if let WindowEvent::Resized(size) = event
            && size.width > 0
            && size.height > 0
        {
            if self.0.is_some_and(|(window, _)| window != id) {
                self.flush(send);
            }
            self.0 = Some((id, size));
        } else {
            self.flush(&mut send);
            send(id, event);
        }
    }

    fn flush(&mut self, mut send: impl FnMut(WindowId, WindowEvent)) {
        if let Some((id, size)) = self.0.take() {
            send(id, WindowEvent::Resized(size));
        }
    }
}

struct Desktop<'a> {
    app: eframe::EframeWinitApplication<'a>,
    pending: PendingSize,
}

impl Desktop<'_> {
    fn flush(&mut self, events: &ActiveEventLoop) {
        self.pending.flush(|id, event| self.app.window_event(events, id, event));
    }
}

impl ApplicationHandler<UserEvent> for Desktop<'_> {
    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.pending.push(id, event, |id, event| self.app.window_event(events, id, event));
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: UserEvent) {
        self.flush(events);
        self.app.user_event(events, event);
    }

    fn device_event(&mut self, events: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.flush(events);
        self.app.device_event(events, id, event);
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.flush(events);
        self.app.about_to_wait(events);
    }

    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        self.flush(events);
        self.app.new_events(events, cause);
    }

    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.flush(events);
        self.app.resumed(events);
    }

    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.flush(events);
        self.app.suspended(events);
    }

    fn exiting(&mut self, events: &ActiveEventLoop) {
        self.flush(events);
        self.app.exiting(events);
    }

    fn memory_warning(&mut self, events: &ActiveEventLoop) {
        self.flush(events);
        self.app.memory_warning(events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Log as _;

    #[test]
    fn a_resize_burst_ends_at_input_another_window_or_minimization() {
        use WindowEvent::{CloseRequested, Focused, RedrawRequested, Resized};

        let root = WindowId::from(1);
        let child = WindowId::from(2);
        let small = Resized(PhysicalSize::new(640, 480));
        let large = Resized(PhysicalSize::new(1280, 960));
        let minimized = Resized(PhysicalSize::new(0, 0));
        let mut events = Vec::new();
        let mut send = |id, event| events.push((id, event));
        let mut pending = PendingSize::default();
        for (id, event) in [
            (root, small.clone()),
            (root, large.clone()),
            (root, Focused(true)),
            (root, small.clone()),
            (child, large.clone()),
            (child, minimized.clone()),
            (child, small.clone()),
            (child, RedrawRequested),
            (child, CloseRequested),
            (root, large.clone()),
        ] {
            pending.push(id, event, &mut send);
        }
        pending.flush(&mut send);
        pending.flush(send);
        assert_eq!(
            events,
            [
                (root, large.clone()),
                (root, Focused(true)),
                (root, small.clone()),
                (child, large.clone()),
                (child, minimized),
                (child, small),
                (child, RedrawRequested),
                (child, CloseRequested),
                (root, large),
            ]
        );
    }

    #[test]
    fn a_recoverable_graphics_log_cannot_turn_a_normal_close_into_a_failure() {
        let errors = WindowErrors::default();
        let report = |target| errors.log(&log::Record::builder().level(log::Level::Error).target(target).args(format_args!("surface unavailable")).build());
        report("wgpu");
        assert!(errors.take().is_none());
        report("eframe::native::run");
        assert!(errors.take().is_some_and(|message| message.contains("surface unavailable")));
    }
}
