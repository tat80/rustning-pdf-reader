//! Builds small PDF files for tests. Object `n` (1-based) is `objects[n - 1]`; the catalog must be object 1.

/// Serializes `objects` with a valid cross-reference table and a trailer whose `/Root` is object 1.
pub(crate) fn pdf_from_objects(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref_offset = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A catalog (object 1) with `/Pages` at object 2 and `page_count` 200x300 pages from object 3 on.
/// Callers that add outlines or name trees put them after the pages and reference them from the catalog.
pub(crate) fn page_objects(page_count: usize) -> Vec<String> {
    let kids = (0..page_count)
        .map(|index| format!("{} 0 R", index + 3))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>"),
    ];
    objects.extend(
        (0..page_count)
            .map(|_| "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>".to_string()),
    );
    objects
}
