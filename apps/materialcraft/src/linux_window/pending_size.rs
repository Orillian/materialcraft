use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::window::WindowId;

#[derive(Default)]
pub(super) struct PendingSize(Option<(WindowId, PhysicalSize<u32>)>);

impl PendingSize {
    pub(super) fn push(&mut self, id: WindowId, event: WindowEvent, mut send: impl FnMut(WindowId, WindowEvent)) {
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

    pub(super) fn flush(&mut self, mut send: impl FnMut(WindowId, WindowEvent)) {
        if let Some((id, size)) = self.0.take() {
            send(id, WindowEvent::Resized(size));
        }
    }
}
