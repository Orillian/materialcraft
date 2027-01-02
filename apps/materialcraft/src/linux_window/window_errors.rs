use std::sync::{Mutex, PoisonError};

/// The pinned runner logs callback failures before exiting the external event loop.
pub(super) struct WindowErrors(Mutex<Option<String>>);

pub(super) static ERRORS: WindowErrors = WindowErrors(Mutex::new(None));

impl WindowErrors {
    pub(super) fn install() -> bool {
        if log::STATIC_MAX_LEVEL < log::LevelFilter::Error || log::set_logger(&ERRORS).is_err() {
            return false;
        }
        log::set_max_level(log::LevelFilter::Error);
        true
    }

    pub(super) fn take(&self) -> Option<String> {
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
