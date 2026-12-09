//! The Information panel: the pixel under the pointer and the pixel under the color sampler

use craft_behavior::IconId;
use craft_theme::{ControlSize, Srgba};
use craft_ui::buttons::IconButton;
use craft_ui::choice::Swatch;
use craft_ui::contract::{Props as _, Show as _, ShowContainer as _, clicked};
use craft_ui::display::{Divider, Icon, Shade, Text};
use craft_ui::layout_components::{Row, Stack};
use craft_ui::primitives::IconSpec;
use craft_ui::sections::{HeaderAction, Panel};
use craft_ui::style::{Ink, TypeRole};
use egui::Ui;
use serde_json::{Value, json};

use super::pixel_readout::PixelReadout;
use super::shown::Shown;
use crate::MaterialCraftApp;
use crate::i18n::tr;

/// `weight` is the panel's share of the row it fills; the caller (views-w4) passes it and adds no container.
pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, shown: &Shown, weight: f32) {
    let mut remove_sampler = false;
    let panel = Panel::new(tr("Information")).titled().actions([HeaderAction::Close]).fill_weight(weight).show(ui, |ui, _| {
        Stack::new().show(ui, |ui, _| {
            ui.push_id("pointer", |ui| match app.view2d.hover {
                Some(position) => {
                    readout(ui, &PixelReadout::at(&shown.image, shown.size, position), shown.levels, false, &app.session.view2d);
                }
                None => {
                    Text::new(tr("Move the pointer over the image to read its pixels")).shade(Shade::Muted).show(ui);
                }
            });

            if let Some(sampler) = app.session.view2d.sampler {
                Divider::horizontal().show(ui);
                ui.push_id("sampler", |ui| {
                    let position = PixelReadout::position(shown.size, sampler);
                    remove_sampler = readout(ui, &PixelReadout::at(&shown.image, shown.size, position), shown.levels, true, &app.session.view2d);
                });
            }
        });
    });

    if remove_sampler {
        app.run("view.2d", json!({"sampler": Value::Null}));
    }
    if panel.output.closed.is_some() {
        app.run("view.2d", json!({"information": false}));
    }
}

/// One readout: its color, its columns and, for the sampler, a button that removes it. True when that button was clicked
fn readout(ui: &mut Ui, readout: &PixelReadout, levels: Option<u32>, sampler: bool, view: &materialcraft_engine::View2d) -> bool {
    let mut remove = false;
    let color = readout.swatch(view);
    let color = Srgba::rgb(f32::from(color.r()) / 255.0, f32::from(color.g()) / 255.0, f32::from(color.b()) / 255.0);
    let name = if sampler { tr("The pixel under the color sampler") } else { tr("The pixel under the pointer") };

    Row::new().fill_width().show(ui, |ui, _| {
        Stack::new().show(ui, |ui, _| {
            Swatch::new(name, color).read_only(true).tooltip(name).show(ui);
            if sampler {
                Icon::new(IconSpec::svg(IconId::new("eyedropper")).ink(Ink::Muted)).show(ui);
                let button = IconButton::new(IconSpec::svg(IconId::new("close"))).label(tr("Remove the color sampler")).size(ControlSize::Sm);
                remove = clicked(&button.show(ui).response);
            }
        });
        Row::new().fill_width().wrap(true).show(ui, |ui, _| {
            for lines in readout.columns(levels) {
                Stack::new().show(ui, |ui, _| {
                    for text in &lines {
                        Text::new(text.clone()).role(TypeRole::Mono).show(ui);
                    }
                });
            }
        });
    });

    remove
}
