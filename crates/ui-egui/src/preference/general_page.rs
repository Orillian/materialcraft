//! Preferences ▸ General: recent packages, history, language, appearance, views, autosave, previews and CPU resources.

use std::ops::RangeInclusive;
use std::sync::LazyLock;

use craft_theme::{ModeChoice, ThemePair};
use craft_ui::patterns::preferences::{GroupSpec, PageSpec, PrefValue, RowKind, RowSpec};
use egui::Ui;

use super::preferences_page::{GENERAL, GENERAL_TITLE};
use super::{PageInputs, PrefsDraft, choice, general_choice, general_slider, whole};
use crate::i18n::tr;
use crate::state::{AppearanceChoice, Prefs};
use crate::theme::{Accent, Brightness};

const RECENT: &str = "general.recent";
const UNDO: &str = "general.undo";
const LANGUAGE: &str = "general.language";
const BRIGHTNESS: &str = "general.brightness";
const SCALE: &str = "general.scale";
const INVERT_ZOOM: &str = "general.invertZoom";
#[cfg(not(target_arch = "wasm32"))]
const AUTOSAVE: &str = "general.autosave";
#[cfg(not(target_arch = "wasm32"))]
const VERSIONS: &str = "general.autosaveVersions";
const COOK_CACHE: &str = "general.cookCache";
#[cfg(not(target_arch = "wasm32"))]
const GPU_FILTERS: &str = "general.gpuFilters";
#[cfg(not(target_arch = "wasm32"))]
const WORK_THREADS: &str = "general.workThreads";
#[cfg(not(target_arch = "wasm32"))]
const RESERVED_CORES: &str = "general.reservedCores";

fn cook_cache_range() -> RangeInclusive<i64> {
    0..=i64::from(materialcraft_engine::CookResources::MAX_CACHE_MIB)
}
const ACCENT: &str = "general.accent";

/// The most undo steps the history slider reaches
const MAX_UNDO_STEPS: f64 = 10_000.0;
/// The longest autosave interval the slider reaches, in minutes
#[cfg(not(target_arch = "wasm32"))]
const MAX_AUTOSAVE_MINUTES: f64 = 60.0;
/// The interface scale the slider spans
const SCALES: RangeInclusive<f64> = 0.75..=2.0;

// Only the labels change with the language
static BRIGHTNESS_CHOICES: LazyLock<[(ThemePair, ModeChoice); Brightness::ALL.len()]> = LazyLock::new(crate::appearance::brightness_choices);

fn recent_range() -> RangeInclusive<i64> {
    1..=Prefs::MAX_RECENT as i64
}

#[cfg(not(target_arch = "wasm32"))]
fn versions_range() -> RangeInclusive<i64> {
    1..=i64::from(Prefs::MAX_AUTOSAVE_VERSIONS)
}

/// Give `appearance` the theme and mode of the Brightness entry at `at`. An index past the last entry changes nothing.
pub(crate) fn set_brightness(appearance: &mut AppearanceChoice, at: usize) {
    if let Some((theme, mode)) = BRIGHTNESS_CHOICES.get(at).cloned() {
        appearance.theme = Some(theme);
        appearance.mode = Some(mode);
    }
}

/// The Brightness entry `appearance` shows: the one equal to its theme and mode, with the app defaults where it
/// chooses nothing; a choice none of the entries equals shows the app-default entry.
pub(crate) fn brightness(appearance: &AppearanceChoice) -> usize {
    let defaults = crate::appearance::app_defaults();
    let at = |theme: &ThemePair, mode: ModeChoice| BRIGHTNESS_CHOICES.iter().position(|(t, m)| t == theme && *m == mode);
    at(appearance.theme.as_ref().unwrap_or(&defaults.theme), appearance.mode.unwrap_or(defaults.mode))
        .or_else(|| at(&defaults.theme, defaults.mode))
        .unwrap_or(0)
}

pub(super) fn page<'a>(prefs: &'a Prefs, _inputs: &'a PageInputs) -> PageSpec<'a> {
    let mut groups = vec![
        GroupSpec::new(
            Some(tr("Documents and history")),
            vec![
                RowSpec::new(RECENT, tr("Recent packages list contains"), RowKind::int(prefs.recent_limit as i64, recent_range())),
                RowSpec::new(UNDO, tr("Undo history (steps)"), RowKind::CustomRows),
            ],
        ),
        GroupSpec::new(
            Some(tr("Appearance")),
            vec![
                RowSpec::new(LANGUAGE, tr("Language"), RowKind::CustomRows),
                RowSpec::new(BRIGHTNESS, tr("Brightness"), RowKind::CustomRows),
                RowSpec::new(ACCENT, tr("Accent color"), RowKind::CustomRows),
                RowSpec::new(SCALE, tr("Interface scale"), RowKind::CustomRows),
                RowSpec::new(INVERT_ZOOM, tr("Views"), RowKind::CustomRows).keywords(tr("Invert zoom in views")),
            ],
        ),
    ];
    #[cfg(not(target_arch = "wasm32"))]
    groups.push(GroupSpec::new(
        Some(tr("Auto backup")),
        vec![
            RowSpec::new(AUTOSAVE, tr("Autosave every (minutes, 0 = off)"), RowKind::CustomRows),
            RowSpec::new(VERSIONS, tr("Versions to keep"), RowKind::int(i64::from(prefs.autosave_versions), versions_range())).help(&_inputs.autosave_help),
        ],
    ));
    groups.push(GroupSpec::new(
        Some(tr("Cooker")),
        vec![
            RowSpec::new(COOK_CACHE, tr("Cook cache limit (MiB, 0 = off)"), RowKind::int(i64::from(prefs.cook_resources.cache_mib), cook_cache_range()))
                .help(tr("Memory for reusing previous node outputs. Open previews also hold their displayed images.")),
            #[cfg(not(target_arch = "wasm32"))]
            RowSpec::new(GPU_FILTERS, tr("Acceleration"), RowKind::Custom)
                .keywords(tr("Allow GPU filters"))
                .help(tr("Eligible filters can use the GPU. Other filters run on the CPU.")),
        ],
    ));
    #[cfg(not(target_arch = "wasm32"))]
    groups.push(GroupSpec::new(
        Some(tr("Resources")),
        vec![
            RowSpec::new(WORK_THREADS, tr("CPU worker limit"), RowKind::Custom)
                .keywords("resources CPU threads cores parallelism")
                .enabled(_inputs.available_threads > 1)
                .help(tr("Limits the shared CPU worker pool after restart. The maximum uses the available thread count.")),
            RowSpec::new(RESERVED_CORES, tr("Cores reserved for the UI"), RowKind::Custom)
                .keywords("resources CPU threads save packages")
                .help(tr("Applies when preparing dependencies for a multi-package save. At least one worker stays active.")),
        ],
    ));

    let mut page = PageSpec::new(GENERAL, tr(GENERAL_TITLE), Vec::new());
    page.groups = groups;
    page
}

pub(super) fn set(prefs: &mut Prefs, key: &str, value: PrefValue) {
    match (key, value) {
        (COOK_CACHE, PrefValue::Int(mib)) => {
            if let Some(value) = whole(mib, cook_cache_range()) {
                prefs.cook_resources.cache_mib = value;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        (GPU_FILTERS, PrefValue::Bool(on)) => prefs.cook_resources.gpu_filters = on,
        (RECENT, PrefValue::Int(count)) => {
            if let Some(count) = whole(count, recent_range()) {
                prefs.recent_limit = count;
            }
        }
        (INVERT_ZOOM, PrefValue::Bool(on)) => prefs.invert_zoom = on,
        #[cfg(not(target_arch = "wasm32"))]
        (VERSIONS, PrefValue::Int(count)) => {
            if let Some(count) = whole(count, versions_range()) {
                prefs.autosave_versions = count;
            }
        }
        _ => {}
    }
}

pub(super) fn custom_row(model: &mut PrefsDraft<'_>, ui: &mut Ui, key: &str) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    let available = model.inputs.available_threads;
    let prefs = &mut model.draft_mut().prefs;
    match key {
        INVERT_ZOOM => {
            general_choice::show(ui, key, tr("Views"), &mut prefs.invert_zoom, tr("Invert zoom in views"), |ui, _, value, text| super::check(ui, *text, value))
        }
        #[cfg(not(target_arch = "wasm32"))]
        GPU_FILTERS => super::check(ui, tr("Allow GPU filters"), &mut prefs.cook_resources.gpu_filters),
        LANGUAGE => general_choice::show(ui, key, tr("Language"), &mut prefs.language, (), |ui, label, value, _| {
            let languages = crate::i18n::offered().iter().map(|language| (language.code.to_owned(), language.name));
            choice(ui, label, value, languages)
        }),
        BRIGHTNESS => {
            let mut index = brightness(&prefs.appearance);
            let changed = general_choice::show(ui, key, tr("Brightness"), &mut index, crate::appearance::brightness_labels(), |ui, label, value, labels| {
                choice(ui, label, value, labels.iter().copied().enumerate())
            });
            if changed {
                set_brightness(&mut prefs.appearance, index);
            }
            changed
        }
        ACCENT => {
            let colors = crate::appearance::accent_swatches(ui, prefs);
            let options = Accent::ALL.map(|accent| (accent, tr(accent.label())));
            general_choice::show(ui, key, tr("Accent color"), &mut prefs.accent, (options, colors), |ui, label, value, &(options, colors)| {
                use crate::toolbar::dropdown::Picker as _;
                use craft_ui::contract::{Bind, Entry};
                use craft_ui::pickers::Select;

                let entries = options.map(|(accent, name)| Entry::new(accent, name));
                Select::new(label, Bind::bound(value), &entries)
                    .picture(move |accent, cx, rect| {
                        if let Some(i) = Accent::ALL.iter().position(|value| value == accent) {
                            let style = cx.style_cx();
                            let side = rect.width().min(rect.height()).min(style.tokens.size.icon.sm);
                            let square = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(side));
                            let edge = egui::Stroke::new(style.tokens.stroke.thin, craft_ui::style::rgba_color(style.tokens.color.text.muted));
                            cx.painter.rect(square, 0.0, colors[i], edge, egui::StrokeKind::Inside);
                        }
                    })
                    .show_picker(ui)
                    .events
                    .landed()
                    .is_some()
            })
        }
        UNDO => {
            let mut steps = f64::from(prefs.history.undo_limit);
            let changed = general_slider::show(ui, key, tr("Undo history (steps)"), &mut steps, 1.0..=MAX_UNDO_STEPS, 1.0, 0);
            if changed {
                prefs.history.undo_limit = steps.round() as u32;
            }
            changed
        }
        SCALE => {
            let mut scale = f64::from(prefs.ui_scale);
            let changed = general_slider::show(ui, key, tr("Interface scale"), &mut scale, SCALES, 0.01, 2);
            if changed {
                prefs.ui_scale = scale as f32;
            }
            changed
        }
        #[cfg(not(target_arch = "wasm32"))]
        AUTOSAVE => {
            let mut minutes = f64::from(prefs.autosave_minutes);
            let changed = general_slider::show(ui, key, tr("Autosave every (minutes, 0 = off)"), &mut minutes, 0.0..=MAX_AUTOSAVE_MINUTES, 1.0, 0);
            if changed {
                prefs.autosave_minutes = minutes.round() as u32;
            }
            changed
        }
        #[cfg(not(target_arch = "wasm32"))]
        WORK_THREADS => {
            let limit = prefs.cook_resources.work_threads;
            let mut shown = f64::from(if limit == 0 { available } else { limit.min(available) });
            if !super::slider(ui, tr("CPU worker limit"), &mut shown, 1.0..=f64::from(available), 1.0, 0) {
                return false;
            }

            // The end of the slider follows available CPUs on the next machine too
            let threads = shown.round() as u32;
            prefs.cook_resources.work_threads = if threads == available { 0 } else { threads };
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        RESERVED_CORES => {
            let mut shown = f64::from(prefs.cook_resources.reserved_cores.min(available));
            let changed = super::slider(ui, tr("Cores reserved for the UI"), &mut shown, 0.0..=f64::from(available), 1.0, 0);
            if changed {
                prefs.cook_resources.reserved_cores = shown.round() as u32;
            }
            changed
        }
        _ => false,
    }
}

pub(super) fn reset(prefs: &mut Prefs, defaults: &Prefs) {
    prefs.recent_limit = defaults.recent_limit;
    prefs.history = defaults.history;
    prefs.language = defaults.language.clone();
    prefs.appearance.theme = defaults.appearance.theme.clone();
    prefs.appearance.mode = defaults.appearance.mode;
    prefs.accent = defaults.accent;
    prefs.ui_scale = defaults.ui_scale;
    prefs.invert_zoom = defaults.invert_zoom;
    prefs.autosave_minutes = defaults.autosave_minutes;
    prefs.autosave_versions = defaults.autosave_versions;
    prefs.cook_resources = defaults.cook_resources;
}
