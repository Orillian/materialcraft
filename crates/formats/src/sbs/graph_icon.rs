//! SBS stores the graph icon in its attributes. MaterialCraft edits it as a package image.

use super::embedded::encode_embedded;
use super::sbs_reader::{SbsReader, unique_name};
use super::xml::{child_element, child_value};
use materialcraft_core::{Graph, Package, Resource, ResourceBytes};
use roxmltree::Node;
use std::fmt::Write;

// Keep inline icons small even when the package resource is a full-resolution texture
const MAX_ICON_PIXELS: u64 = 1024 * 1024;
const MAX_ICON_BYTES: u64 = MAX_ICON_PIXELS * 4;

fn is_icon(bytes: &[u8]) -> bool {
    bytes.len() as u64 <= MAX_ICON_BYTES && craft_image_codecs::png_probe::header_with_max_pixels(bytes, MAX_ICON_PIXELS).is_ok()
}

fn decode(reader: &SbsReader<'_, '_>, icon: Node<'_, '_>) -> Option<Vec<u8>> {
    let encoded = child_value(icon, "strdata")?;

    // Allow space for base64, line wrapping and the compressed stream header
    if encoded.len() as u64 > 2 * MAX_ICON_BYTES || child_value(icon, "format").is_some_and(|format| !format.trim().eq_ignore_ascii_case("png")) {
        return None;
    }

    let remaining = reader.resource_budget.map_or(MAX_ICON_BYTES, std::cell::Cell::get);
    let bytes = craft_sbs::embedded::decode_bounded(encoded, MAX_ICON_BYTES, remaining, &reader.inflation_work).ok()?;
    if child_value(icon, "datalength").is_some_and(|length| length.trim().parse::<usize>().ok() != Some(bytes.len())) {
        return None;
    }

    is_icon(&bytes).then_some(bytes)
}

pub(super) fn read(reader: &mut SbsReader<'_, '_>, package: &mut Package, graph: &mut Graph, element: Node<'_, '_>) {
    let Some(icon) = child_element(element, "attributes").and_then(|attributes| child_element(attributes, "icon")) else { return };

    // A saved MaterialCraft graph already has this resource, possibly shared with nodes or other graphs
    if !graph.icon.is_empty() && package.resource(&graph.icon).is_some_and(|resource| !resource.bytes.is_empty()) {
        return;
    }

    let Some(bytes) = decode(reader, icon) else {
        reader.warnings.add(format!("graph {} has an invalid or unsupported icon", graph.name));
        return;
    };

    if let Some(budget) = reader.resource_budget {
        budget.set(budget.get().saturating_sub(bytes.len() as u64));
    }

    let name = unique_name(&mut reader.used_resource_names, &format!("graph_icon_{}", package.graphs.len() + 1));
    package.resources.push(Resource::new(name.clone(), format!("{name}.png"), ResourceBytes::new(bytes)));
    graph.icon = name;
}

pub(super) fn write(output: &mut String, package: &Package, graph: &Graph) -> crate::Result<()> {
    // The resource link remains usable for other image formats and large originals
    if graph.icon.is_empty() || output.len() as u64 >= craft_sbs::MAX_SBS_BYTES {
        return Ok(());
    }

    if let Some(bytes) = package.resource(&graph.icon).map(|resource| resource.bytes.as_slice()).filter(|bytes| is_icon(bytes)) {
        let data = encode_embedded(bytes)?;
        let _ = write!(output, r#"<icon><datalength v="{}"/><format v="png"/><strdata v="{data}"/></icon>"#, bytes.len());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ProjectFiles;
    use crate::sbs::{SbsDocument, read_sbs, write_sbs};
    use std::cell::Cell;

    fn png() -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([60, 80, 100, 255])).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn document(data: &str, length: usize) -> String {
        format!(
            r#"<package><content><graph><identifier v="Tile"/><attributes>
            <icon><datalength v="{length}"/><format v="png"/><strdata v="{data}"/></icon>
            </attributes></graph></content></package>"#
        )
    }

    #[test]
    fn inline_graph_icon_keeps_other_resources_and_survives_both_save_paths() {
        let bytes = png();
        let xml = document(&encode_embedded(&bytes).unwrap(), bytes.len());
        let xml = xml.replace(
            "</content>",
            r#"<resource><identifier v="graph_icon_1"/><source><externalcopy><filename v="tile.png"/></externalcopy></source></resource></content>"#,
        );
        let package = read_sbs(xml.as_bytes(), "input.sbs", &|_| Some(b"ordinary image resource".to_vec())).unwrap().pkg;
        let icon = &package.graphs[0].icon;
        assert_ne!(icon, "graph_icon_1");
        assert_eq!(package.resource(icon).unwrap().bytes.as_slice(), bytes);

        let embedded = write_sbs(&package).unwrap();
        let archive = ProjectFiles::build(&package, "tile.mcraft", true).unwrap();
        for saved in [embedded.as_slice(), archive.xml().unwrap()] {
            let doc = roxmltree::Document::parse(std::str::from_utf8(saved).unwrap()).unwrap();
            let inline = doc.descendants().find(|node| node.has_tag_name("icon")).unwrap();
            assert!(inline.parent().unwrap().has_tag_name("attributes"));
            assert_eq!(super::super::embedded::decode_embedded(child_value(inline, "strdata").unwrap()).unwrap(), bytes);
        }

        let standalone = read_sbs(&embedded, "tile.sbs", &|_| None).unwrap().pkg;
        let reopened = crate::project::read(&archive.zip().unwrap(), "tile.mcraft").unwrap().pkg;
        for saved in [standalone, reopened] {
            assert_eq!(saved.resources.len(), package.resources.len());
            assert_eq!(&saved.graphs[0].icon, icon);
            assert_eq!(saved.resource(icon).unwrap().bytes.as_slice(), bytes);
            assert_eq!(saved.resource("graph_icon_1").unwrap().bytes.as_slice(), b"ordinary image resource");
        }
    }

    #[test]
    fn invalid_or_over_budget_graph_icons_leave_the_graph_loadable() {
        let bytes = png();
        let encoded = encode_embedded(&bytes).unwrap();
        let size = bytes.len();
        let xml = document(&encoded, size);
        let doc = SbsDocument::parse(xml.as_bytes()).unwrap();
        let short = Cell::new(size as u64 - 1);
        let skipped = doc.read_with_resource_budget("input.sbs", &|_| None, &short).unwrap();
        assert!(skipped.pkg.graphs[0].icon.is_empty());
        assert!(skipped.pkg.resources.is_empty());
        assert!(!skipped.warnings.is_empty());

        let enough = Cell::new(size as u64);
        let loaded = doc.read_with_resource_budget("input.sbs", &|_| None, &enough).unwrap();
        assert_eq!(enough.get(), 0);
        assert!(!loaded.pkg.graphs[0].icon.is_empty());

        for damaged in [document(&encoded, size + 1), document("!!!!", size), document(&encode_embedded(b"bad").unwrap(), 3)] {
            let skipped = read_sbs(damaged.as_bytes(), "input.sbs", &|_| None).unwrap();
            assert!(skipped.pkg.graphs[0].icon.is_empty());
            assert!(skipped.pkg.resources.is_empty());
            assert!(!skipped.warnings.is_empty());
        }
    }
}
