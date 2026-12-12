use crate::MaterialCraftApp;
use materialcraft_engine::{core::NodeId, eval::NodeResult};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum PictureSource {
    Exact,
    Draft,
    Held,
    Accepted,
}

pub(super) fn picture(app: &MaterialCraftApp, node: NodeId, port: usize) -> Option<(&NodeResult, PictureSource)> {
    let progress = crate::cook::progress(app);
    let exact = progress.and_then(|p| p.pictures.get(&node));
    let screen = progress.and_then(|p| p.screen.as_ref()).filter(|(id, result)| {
        if *id != node {
            return false;
        }

        // A manual zoom also gains from a new draft when the previous render had fewer texels
        app.ui.image_camera.fit
            || result.outputs.get(port).and_then(|o| o.as_image()).zip(app.session.cooked.image(node, port)).is_some_and(|(draft, old)| {
                draft.width() >= old.width() && draft.height() >= old.height() && (draft.width() > old.width() || draft.height() > old.height())
            })
    });

    exact
        .map(|result| (result, PictureSource::Exact))
        .or_else(|| screen.map(|(_, result)| (result, PictureSource::Draft)))
        .or_else(|| crate::cook::held_picture(app, node).map(|result| (result, PictureSource::Held)))
        .or_else(|| app.session.cooked.nodes.get(&node).map(|result| (result, PictureSource::Accepted)))
}

pub(crate) fn displayed_node(app: &MaterialCraftApp, node: NodeId) -> Option<&NodeResult> {
    if let Some((target, port)) = app.session.view2d_target()
        && target == node
    {
        return picture(app, node, port).map(|(result, _)| result);
    }

    crate::cook::display_node(app, node)
}
