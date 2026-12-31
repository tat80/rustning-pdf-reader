//! PDF outline (bookmarks) reading for the table of contents. Destinations are resolved to a page and a
//! position on it, either directly or through the named-destination tables.

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Object, ObjectIdentifier};

#[derive(Clone)]
pub(crate) struct TocEntry {
    pub(crate) title: String,
    pub(crate) depth: usize,
    pub(crate) page_index: Option<usize>,
    /// Horizontal position of the destination in PDF points from the page's left edge, if the destination gives one.
    pub(crate) dest_left: Option<f32>,
    /// Vertical position of the destination in PDF user-space points (measured from the page's BOTTOM), if given.
    pub(crate) dest_top: Option<f32>,
}

pub(crate) fn collect_toc(pdf: &Pdf) -> Vec<TocEntry> {
    let Some(context) = OutlineContext::new(pdf) else {
        return Vec::new();
    };
    let Some(outlines) = context.catalog.get::<Dict<'_>>("Outlines") else {
        return Vec::new();
    };
    let mut toc = Vec::new();
    let mut visited = HashSet::default();
    collect_outline_items(outlines.get("First"), 0, &context, &mut visited, &mut toc);
    toc
}

/// What destinations need from the document besides their own dictionaries: the page indices and the catalog.
pub(crate) struct OutlineContext<'a> {
    page_indices: HashMap<ObjectIdentifier, usize>,
    catalog: Dict<'a>,
}

impl<'a> OutlineContext<'a> {
    /// The page indices and catalog of `pdf`. `None` when the document has no catalog.
    pub(crate) fn new(pdf: &'a Pdf) -> Option<Self> {
        let page_indices: HashMap<ObjectIdentifier, usize> = pdf
            .pages()
            .iter()
            .enumerate()
            .filter_map(|(index, page)| page.raw().obj_id().map(|id| (id, index)))
            .collect();
        let xref = pdf.xref();
        let catalog = xref.get::<Dict<'a>>(xref.root_id())?;
        Some(Self {
            page_indices,
            catalog,
        })
    }
}

/// A resolved destination: the page it names and the position on that page, if the fit type gives one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Destination {
    pub(crate) page_index: usize,
    /// Horizontal position in PDF points from the page's left edge.
    pub(crate) left: Option<f32>,
    /// Vertical position in PDF user-space points (measured from the page's BOTTOM).
    pub(crate) top: Option<f32>,
}

/// The destination of an outline item or an annotation: its `/Dest`, or the `/D` of its `/A` action.
/// Named destinations are resolved through the catalog. A destination whose page is not in the document gives `None`.
pub(crate) fn destination_of<'a>(
    item: Dict<'a>,
    context: &OutlineContext<'a>,
) -> Option<Destination> {
    let array = outline_destination(item, context.catalog.clone())?;
    let page_index = array
        .iter::<Dict<'_>>()
        .next()
        .and_then(|page| page.obj_id())
        .and_then(|id| context.page_indices.get(&id).copied())?;
    let (left, top) = destination_position(&array);
    Some(Destination {
        page_index,
        left,
        top,
    })
}

/// Bound on name tree depth, so a malformed tree cannot recurse forever.
const NAME_TREE_MAX_DEPTH: usize = 32;

/// Walks one outline level (`First`/`Next` siblings) and recurses into `First` children.
fn collect_outline_items(
    first: Option<Dict<'_>>,
    depth: usize,
    context: &OutlineContext<'_>,
    visited: &mut HashSet<ObjectIdentifier>,
    toc: &mut Vec<TocEntry>,
) {
    let mut next = first;
    while let Some(item) = next {
        // 循環する兄弟・子の参照で無限ループしないよう、訪問済みの項目で打ち切る。
        if let Some(id) = item.obj_id()
            && !visited.insert(id)
        {
            break;
        }
        let title = item
            .get::<hayro::hayro_syntax::object::String<'_>>("Title")
            .map(|title| decode_pdf_text(title.as_bytes()))
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "(無題)".to_string());
        let destination = destination_of(item.clone(), context);
        toc.push(TocEntry {
            title,
            depth,
            page_index: destination.map(|dest| dest.page_index),
            dest_left: destination.and_then(|dest| dest.left),
            dest_top: destination.and_then(|dest| dest.top),
        });
        if let Some(child) = item.get::<Dict<'_>>("First") {
            collect_outline_items(Some(child), depth + 1, context, visited, toc);
        }
        next = item.get::<Dict<'_>>("Next");
    }
}

/// The explicit destination array of an outline item, from `/Dest` or a `/GoTo` action's `/D`.
/// Named destinations (name or string) are resolved through the catalog.
fn outline_destination<'a>(item: Dict<'a>, catalog: Dict<'a>) -> Option<Array<'a>> {
    let value = item.get::<Object<'a>>("Dest").or_else(|| {
        item.get::<Dict<'a>>("A")
            .and_then(|action| action.get::<Object<'a>>("D"))
    })?;
    match value {
        Object::Array(array) => Some(array),
        Object::Name(name) => named_destination(catalog, name.as_ref()),
        Object::String(name) => named_destination(catalog, name.as_bytes()),
        _ => None,
    }
}

/// Position (left, top) inside the page that an explicit destination array names, by fit type.
/// Only `/XYZ`, `/FitH`, `/FitBH` and `/FitR` carry a position; other fits and malformed
/// elements give `None`. `top` stays in PDF user space (from the bottom of the page).
fn destination_position(dest: &Array<'_>) -> (Option<f32>, Option<f32>) {
    let items: Vec<Object<'_>> = dest.iter::<Object<'_>>().collect();
    let [_page, Object::Name(fit), rest @ ..] = items.as_slice() else {
        return (None, None);
    };
    let number = |index: usize| match rest.get(index) {
        Some(Object::Number(number)) => Some(number.as_f32()).filter(|value| value.is_finite()),
        _ => None,
    };
    match fit.as_ref() {
        // [page /XYZ left top zoom]
        b"XYZ" => (number(0), number(1)),
        // [page /FitH top] and [page /FitBH top]
        b"FitH" | b"FitBH" => (None, number(0)),
        // [page /FitR left bottom right top]
        b"FitR" => (number(0), number(3)),
        _ => (None, None),
    }
}

/// Finds a named destination in `/Dests` (PDF 1.1 dictionary) or in the `/Names /Dests` name tree.
fn named_destination<'a>(catalog: Dict<'a>, name: &[u8]) -> Option<Array<'a>> {
    let value = catalog
        .get::<Dict<'a>>("Dests")
        .and_then(|dests| dests.get::<Object<'a>>(name))
        .or_else(|| {
            let tree = catalog.get::<Dict<'a>>("Names")?.get::<Dict<'a>>("Dests")?;
            find_in_name_tree(tree, name, 0)
        })?;
    // A named destination is either the explicit array or a dictionary wrapping it under /D.
    match value {
        Object::Array(array) => Some(array),
        Object::Dict(wrapper) => wrapper.get::<Array<'a>>("D"),
        _ => None,
    }
}

/// Searches a name tree node: `/Names` holds key/value pairs in this node, `/Kids` holds child nodes.
fn find_in_name_tree<'a>(node: Dict<'a>, name: &[u8], depth: usize) -> Option<Object<'a>> {
    if depth > NAME_TREE_MAX_DEPTH {
        return None;
    }
    if let Some(names) = node.get::<Array<'a>>("Names") {
        let mut items = names.iter::<Object<'a>>();
        while let Some(key) = items.next() {
            let Some(value) = items.next() else {
                break;
            };
            if matches!(&key, Object::String(key) if key.as_bytes() == name) {
                return Some(value);
            }
        }
        return None;
    }
    let kids = node.get::<Array<'a>>("Kids")?;
    kids.iter::<Dict<'a>>()
        .find_map(|kid| find_in_name_tree(kid, name, depth + 1))
}

/// Decodes a PDF text string: UTF-16BE (BOM FE FF), UTF-8 (BOM EF BB BF), or a Latin-1 approximation of PDFDocEncoding.
pub(crate) fn decode_pdf_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (pairs, _) = rest.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
        String::from_utf16_lossy(&units)
    } else if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else {
        bytes.iter().map(|&byte| char::from(byte)).collect()
    }
}

#[cfg(test)]
mod tests;
