//! Reuse parsed SBS packages while their source and every resource the parser requested match.

use super::{LibraryPlacement, NodeLibrary, placements};
use materialcraft_core::Package;
use materialcraft_formats::sbs::{SbsDocument, library};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug)]
pub(super) struct LibrarySource {
    digest: [u8; 32],
    resources: BTreeMap<String, Option<[u8; 32]>>,
    pub warnings: Vec<String>,
}

pub(super) enum Loaded {
    Package(Arc<Package>, LibrarySource),
    Layout(Vec<LibraryPlacement>, [u8; 32]),
}

pub(super) fn load(uri: &str, previous: Option<&NodeLibrary>) -> Result<Loaded, String> {
    let bytes = library::read(uri)?;
    let digest = Sha256::digest(&bytes).into();
    if let Some(lib) = previous
        && let Some((old, range)) = lib.layout_sources.get(uri)
        && old == &digest
    {
        return Ok(Loaded::Layout(lib.placements[range.clone()].to_vec(), digest));
    }
    let read_resource = crate::file_cmds::linked_files(uri);
    if let Some((source, package)) = previous.and_then(|lib| lib.sources.get(uri).zip(lib.packages.get(uri)))
        && source.digest == digest
        && source.resources.iter().all(|(path, old)| read_resource(path).map(|bytes| Sha256::digest(bytes).into()) == *old)
    {
        return Ok(Loaded::Package(Arc::clone(package), source.clone()));
    }

    let document = SbsDocument::parse(&bytes).map_err(|error| error.to_string())?;
    let layout = placements(&document.layout(uri).map_err(|error| error.to_string())?);
    if !layout.is_empty() {
        return Ok(Loaded::Layout(layout, digest));
    }

    let resources = RefCell::new(BTreeMap::new());
    let mut read = document
        .read(uri, &|path| {
            let bytes = read_resource(path);
            resources.borrow_mut().insert(path.to_owned(), bytes.as_ref().map(|b| Sha256::digest(b).into()));
            bytes
        })
        .map_err(|error| error.to_string())?;
    crate::linked_files::normalize_references(&mut read.pkg, uri);
    Ok(Loaded::Package(Arc::new(read.pkg), LibrarySource { digest, resources: resources.into_inner(), warnings: read.warnings }))
}
