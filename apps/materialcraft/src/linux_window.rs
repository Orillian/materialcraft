//! X11 can deliver several sizes from the same drag before allowing a redraw.
//! eframe configures the swapchain for the current window size on every one.
//! Forward only the last adjacent size, still before input, redraw or sleep.

use crate::start_failure;
use eframe::UserEvent;
use winit::event_loop::EventLoop;

mod desktop;
mod pending_size;
mod window_errors;

use desktop::Desktop;
use pending_size::PendingSize;
use window_errors::{ERRORS, WindowErrors};

pub(super) fn run_native(name: &str, options: eframe::NativeOptions, creator: eframe::AppCreator<'_>) -> Result<(), String> {
    // Wayland already combines size changes
    // Keep eframe’s runner for custom event loops or an existing logger
    let wayland = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()));
    if wayland || options.event_loop_builder.is_some() || !options.run_and_return || !WindowErrors::install() {
        return eframe::run_native(name, options, creator).map_err(|error| start_failure::message(&error));
    }

    let events = EventLoop::<UserEvent>::with_user_event().build().map_err(start_failure::window_message)?;
    let mut creation_failure = None;
    {
        // Keep app startup errors separate from native window failures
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

#[cfg(test)]
mod tests {
    use super::PendingSize;
    use winit::dpi::PhysicalSize;
    use winit::event::WindowEvent;
    use winit::window::WindowId;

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
}
