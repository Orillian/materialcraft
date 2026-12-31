use std::ops::RangeInclusive;

use craft_ui::contract::{MemoProps, MemoView, Outbox, ShowContainer as _};
use craft_ui::form::Field;
use craft_ui::layout_components::Stack;
use egui::Ui;

/// A General slider without a separate help line. The field and its controls share one accessibility scope.
#[derive(MemoProps)]
pub(super) struct GeneralSlider<'a> {
    label: &'static str,
    value: f64,
    range: RangeInclusive<f64>,
    step: f64,
    decimals: usize,
    edits: Outbox<'a, f64>,
}

/// The memoized view must own the label too. A run started inside a field cannot replay its label's control registrations.
pub(super) fn show(ui: &mut Ui, key: &str, label: &'static str, value: &mut f64, range: RangeInclusive<f64>, step: f64, decimals: usize) -> bool {
    let mut edits = Vec::new();
    let inputs = GeneralSlider { label, value: *value, range, step, decimals, edits: Outbox::new(&mut edits) };
    MemoView::new(("general-slider", key), inputs, |row, ui| {
        Field::new(row.label).show(ui, |ui, _| {
            Stack::new().show(ui, |ui, _| {
                if super::slider(ui, row.label, &mut row.value, row.range.clone(), row.step, row.decimals) {
                    row.edits.send(row.value);
                }
            });
        });
    })
    .shown_out_of_view()
    .show(ui);

    let Some(next) = edits.pop() else { return false };

    *value = next;
    true
}
