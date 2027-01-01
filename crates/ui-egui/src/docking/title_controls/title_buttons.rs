use super::{MaterialCraftApp, PanelTitleAction, PanelTitleTarget, can_pin, title_actions};

/// The labels and affordances of a title can change without input on that panel.
#[derive(craft_ui::contract::MemoProps)]
pub(super) struct TitleButtons<'a> {
    #[memo_props(hash = "the target is a panel or a graph view id, both part of the automation key")]
    pub target: PanelTitleTarget,
    pub title: &'a str,
    pub active: bool,
    pub pinned: Option<bool>,
    pub floating: bool,
    pub maximized: bool,
    pin_enabled: bool,
    undock_enabled: bool,
    maximize_enabled: bool,
    close_enabled: bool,
}

impl<'a> TitleButtons<'a> {
    pub(super) fn new(app: &MaterialCraftApp, target: PanelTitleTarget, title: &'a str, active: bool) -> Self {
        let pinned = (active && can_pin(target)).then(|| title_actions::is_pinned(app, target));
        let enabled = |action| title_actions::available(app, target, action);
        Self {
            target,
            title,
            active,
            pinned,
            floating: active && title_actions::is_floating(app, target),
            maximized: active && title_actions::is_maximized(app, target),
            pin_enabled: pinned.is_some() && enabled(PanelTitleAction::Pin),
            undock_enabled: active && enabled(PanelTitleAction::Undock),
            maximize_enabled: active && enabled(PanelTitleAction::Maximize),
            close_enabled: enabled(PanelTitleAction::Close),
        }
    }

    pub(super) fn enabled(&self, action: PanelTitleAction) -> bool {
        match action {
            PanelTitleAction::Pin => self.pin_enabled,
            PanelTitleAction::Undock => self.undock_enabled,
            PanelTitleAction::Maximize => self.maximize_enabled,
            PanelTitleAction::Close => self.close_enabled,
        }
    }

    pub(super) fn width(&self, (side, gap, inset): (f32, f32, f32)) -> f32 {
        let count = if !self.active {
            1.0
        } else if self.pinned.is_some() {
            4.0
        } else {
            3.0
        };
        side * count + gap * (count - 1.0) + inset
    }
}
