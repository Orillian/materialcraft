use crate::{MaterialCraftApp, i18n::tr, native_dialogs::GraphIconTarget};
use materialcraft_engine::{GraphTarget, core::Package};

type RenderedIcon = Option<(Package, Vec<u8>)>;

/// Render on a desktop worker or across frames in the browser.
pub(crate) struct GraphIconJob {
    owner: GraphIconTarget,
    #[cfg(not(target_arch = "wasm32"))]
    result: std::sync::mpsc::Receiver<RenderedIcon>,
    #[cfg(target_arch = "wasm32")]
    result: std::pin::Pin<Box<dyn Future<Output = RenderedIcon>>>,
    #[cfg(target_arch = "wasm32")]
    ctx: egui::Context,
}

impl GraphIconJob {
    pub(super) fn start(app: &mut MaterialCraftApp, ctx: &egui::Context, target: GraphTarget) {
        crate::edit_commit::flush_pending_text(app);
        let Some(owner) = GraphIconTarget::capture(app, target) else { return };
        let Ok(package) = target.package(&app.session).cloned() else { return };

        #[cfg(not(target_arch = "wasm32"))]
        {
            let ctx = ctx.clone();
            let (send, result) = std::sync::mpsc::channel();
            app.graph_icon_job = Some(Self { owner, result });
            app.host.jobs().spawn(
                "materialcraft-graph-icon",
                Box::new(move || {
                    let _ = send.send(pollster::block_on(Self::render(package, target.graph)));
                    ctx.request_repaint();
                }),
            );
        }
        #[cfg(target_arch = "wasm32")]
        {
            app.graph_icon_job = Some(Self { owner, result: Box::pin(Self::render(package, target.graph)), ctx: ctx.clone() });
            ctx.request_repaint();
        }
    }

    async fn render(package: Package, graph: usize) -> RenderedIcon {
        let image = crate::thumbs::render_graph_icon(&package, graph).await?;
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
        Some((package, bytes.into_inner()))
    }

    pub(crate) fn poll(app: &mut MaterialCraftApp) {
        let Some(job) = &mut app.graph_icon_job else { return };
        #[cfg(not(target_arch = "wasm32"))]
        let rendered = match job.result.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            result => result.ok().flatten(),
        };
        #[cfg(target_arch = "wasm32")]
        let rendered = match job.result.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
            std::task::Poll::Pending => {
                job.ctx.request_repaint();
                return;
            }
            std::task::Poll::Ready(result) => result,
        };

        let owner = job.owner.clone();
        app.graph_icon_job = None;
        let Some((package, bytes)) = rendered else { return app.toast(tr("Could not generate an icon. Check the graph outputs."), true) };
        let Some(target) = owner.resolve(app).filter(|target| target.package(&app.session).is_ok_and(|current| same_inputs(current, &package))) else {
            return app.toast(tr("The graph changed. Generate the icon again."), true);
        };

        crate::native_dialogs::set_graph_icon_bytes(app, target, "Graph icon.png", bytes);
    }
}

// A changed bitmap or helper can leave the inspected graph intact. Compare snapshots without traversing the library
fn same_inputs(current: &Package, rendered: &Package) -> bool {
    current.resources == rendered.resources
        && current.dependency_aliases == rendered.dependency_aliases
        && current.graphs.len() == rendered.graphs.len()
        && current.graphs.iter().zip(&rendered.graphs).all(|(a, b)| a.weak_snapshot().ptr_eq(&b.weak_snapshot()))
        && current.dependencies.len() == rendered.dependencies.len()
        && current.dependencies.iter().zip(&rendered.dependencies).all(|((a, left), (b, right))| a == b && std::sync::Arc::ptr_eq(left, right))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn replacing_a_bitmap_discards_the_pending_icon_without_changing_the_graph() {
    use materialcraft_engine::core::{Resource, ResourceBytes, Value};
    use materialcraft_engine::formats::{Depth, encode};
    use materialcraft_engine::image::{Image, Kind};

    let png = |gray| encode(&Image::filled(4, 4, Kind::Gray, [gray; 4]), "png", Depth::U8, false).unwrap();
    let mut session = materialcraft_engine::new_session();
    session.pkg.resources.push(Resource::new("Swatch", "swatch.png", ResourceBytes::new(png(0.25))));
    let graph = session.graph_mut().unwrap();
    let bitmap = graph.add_node("bitmap", [0.0; 2]);
    graph.node_mut(bitmap).unwrap().params.insert("resource".into(), Value::Text("Swatch".into()));
    let output = graph.add_node("output", [200.0, 0.0]);
    graph.connect(bitmap, "output", output, "input").unwrap();
    let target = GraphTarget::active(&session);
    let mut app = MaterialCraftApp::headless(session, crate::UiState::default());
    let ctx = egui::Context::default();

    GraphIconJob::start(&mut app, &ctx, target);
    materialcraft_engine::replace_resource_bytes(&mut app.session, target.document, "Swatch", "swatch.png", png(0.75)).unwrap();
    GraphIconJob::poll(&mut app);
    assert!(app.session.graph().unwrap().icon.is_empty());

    GraphIconJob::start(&mut app, &ctx, target);
    GraphIconJob::poll(&mut app);
    assert!(!app.session.graph().unwrap().icon.is_empty());
}
