use super::{caption, graph_port::metadata_table, section};
use crate::{MaterialCraftApp, edit_commit, i18n::tr};
use craft_ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui::display::Text;
use craft_ui::text::TextField;
use egui::Ui;
use serde_json::json;

const SUGGESTED_VERSION: &str = "1.1.0.202601";

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, document: u64) {
    let Some((_, package, path, modified)) = app.session.open_packages().into_iter().find(|(id, ..)| *id == document) else { return };
    let name = package.name.clone();
    let description = package.description.clone();
    let location = path.map_or_else(|| tr("Not saved yet").to_string(), str::to_string);

    section(ui, "package-information", tr("Package"), |ui| {
        let Ok(package) = app.session.package(document) else { return };
        let (format, updater) = materialcraft_engine::formats::sbs::output_versions(package);
        let custom = package.sbs_version.as_deref();
        caption::compound(ui, |ui| {
            read_only_field(ui, "location", "Location", &location);
            read_only_field(ui, "status", "Status", tr(if modified { "Modified" } else { "Unmodified" }));
            read_only_field(ui, "version", "Package version", &package.version.to_string());
            if custom.is_none()
                && let Some(imported) = package.format_version.as_deref().filter(|header| *header != format)
            {
                read_only_field(ui, "original", "Loaded format version", imported);
            }
            read_only_field(ui, "format", "Format version", format);
            read_only_field(ui, "updater", "Updater version", updater);
        });

        let toggle = caption::checkbox(ui, tr("Override SBS version"), custom.is_some(), true);
        let field = TextField::new(tr("SBS version"), Bind::given(custom.unwrap_or_default().to_owned()))
            .id_salt("sbs-version")
            .sizing(Sizing::FillWidth)
            .enabled(custom.is_some());
        let _ = edit_commit::commit_only(app, &field.show(ui).events, "package.attributes", |text| json!({"document":document, "sbsVersion":text}));
        let _ = edit_commit::send(app, &toggle, "package.attributes", |on| json!({"document":document, "sbsVersion":on.then_some(SUGGESTED_VERSION)}));
    });

    section(ui, "package-attributes", tr("Attributes"), |ui| {
        for (key, label, current) in [("name", "Name", &name), ("description", "Description", &description)] {
            let _ = super::caption::field(ui, tr(label)).id_salt(key).show(ui, |ui, _| {
                let mut field = TextField::new(tr(label), Bind::given(current.clone())).sizing(Sizing::FillWidth);
                if key == "description" {
                    field = field.lines(6);
                }
                let _ = edit_commit::commit_only(app, &field.show(ui).events, "package.attributes", |text| json!({"document":document,(key):text}));
            });
        }
    });
    metadata_table::section(app, ui, metadata_table::Owner::Package(document));

    super::section_closed(ui, "package-dependencies", tr("Dependencies"), |ui| {
        let Ok(dependencies) = app.session.package_references(document) else { return };
        if dependencies.is_empty() {
            let _ = Text::new(tr("None")).show(ui);
        }
        for path in dependencies {
            let _ = Text::new(path.to_string()).show(ui);
        }
    });

    let warnings = app.session.package_warnings(document);
    if !warnings.is_empty() {
        section(ui, "package-warnings", tr("Load warnings"), |ui| {
            for warning in warnings {
                let _ = Text::new(tr(warning).to_string()).show(ui);
            }
        });
    }
}

pub(super) fn read_only_field(ui: &mut Ui, key: &'static str, label: &'static str, value: &str) {
    let _ = crate::properties::caption::field(ui, tr(label)).id_salt(key).show(ui, |ui, _| {
        let _ = TextField::new(tr(label), Bind::given(value.to_owned())).sizing(Sizing::FillWidth).enabled(false).show(ui);
    });
}
