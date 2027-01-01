use craft_ui::contract::{MemoProps, MemoView, Outbox, ShowContainer as _, Stateless};
use craft_ui::form::Field;
use craft_ui::layout_components::Stack;
use egui::Ui;

/// A General field with a single choice and no separate help line.
#[derive(MemoProps)]
struct GeneralChoice<'a, T, Options, #[memo_props(stateless)] Control> {
    label: &'static str,
    value: &'a T,
    options: Options,
    control: Stateless<Control>,
    edits: Outbox<'a, T>,
}

/// Retain the whole field so its label and focus registrations always replay with its control.
pub(super) fn show<T, Options, Control>(ui: &mut Ui, key: &str, label: &'static str, value: &mut T, options: Options, control: Control) -> bool
where
    T: MemoProps + Clone,
    Options: MemoProps,
    Control: Fn(&mut Ui, &'static str, &mut T, &Options) -> bool + Copy + 'static,
{
    let mut edits = Vec::new();
    let inputs = GeneralChoice { label, value: &*value, options, control: Stateless::new(control), edits: Outbox::new(&mut edits) };
    MemoView::new(("general-choice", key), inputs, |row, ui| {
        Field::new(row.label).show(ui, |ui, _| {
            Stack::new().show(ui, |ui, _| {
                let mut selected = row.value.clone();
                if row.control.get()(ui, row.label, &mut selected, &row.options) {
                    row.edits.send(selected);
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
