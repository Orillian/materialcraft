use super::PendingSize;
use eframe::UserEvent;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

pub(super) struct Desktop<'a> {
    pub(super) app: eframe::EframeWinitApplication<'a>,
    pub(super) pending: PendingSize,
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
