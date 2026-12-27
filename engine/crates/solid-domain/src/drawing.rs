//! Read back the complete PDF subset emitted by Solid Studio. The writer
//! and desktop can check the same byte stream in separate processes.
use flate2::read::ZlibDecoder;
use std::io::Read;

/// Check the page tree, offsets, resource references and actual drawing
/// operators. Streams may contain arbitrary bytes, including object delimiters.
pub fn validate_drawing_pdf(bytes: &[u8], minimum_pages: usize) -> bool {
    fn verify(b: &[u8], min_pages: usize) -> Option<()> {
        if !b.starts_with(b"%PDF-1.4\n") || !b.ends_with(b"%%EOF\n") {
            return None;
        }
        let tail = std::str::from_utf8(b.get(b.len().saturating_sub(48)..)?).ok()?;
        let offset = tail
            .rsplit_once("startxref\n")?
            .1
            .lines()
            .next()?
            .parse::<usize>()
            .ok()?;
        let mut xref = std::str::from_utf8(b.get(offset..)?).ok()?.lines();
        if xref.next()? != "xref" {
            return None;
        }
        let count = xref.next()?.strip_prefix("0 ")?.parse::<usize>().ok()?;
        if count < 7 || count > b.len() / 20 || xref.next()? != "0000000000 65535 f " {
            return None;
        }
        let mut positions = vec![0];
        for _ in 1..count {
            let pos = xref.next()?.strip_suffix(" 00000 n ")?.parse::<usize>().ok()?;
            if pos <= *positions.last()? || pos >= offset {
                return None;
            }
            positions.push(pos);
        }
        positions.push(offset);
        if xref.next()? != "trailer" || !xref.next()?.contains(&format!("/Size {count} /Root 1 0 R")) {
            return None;
        }
        let object = |id: usize| {
            b.get(positions[id]..positions[id + 1])?
                .strip_prefix(format!("{id} 0 obj\n").as_bytes())?
                .strip_suffix(b"\nendobj\n")
        };
        let text = |id| std::str::from_utf8(object(id)?).ok();
        let pages = text(2)?
            .rsplit_once("/Count ")?
            .1
            .strip_suffix(" >>")?
            .parse::<usize>()
            .ok()?;
        if pages < min_pages
            || pages > (count - 5) / 2
            || !text(1)?.contains("/Pages 2 0 R")
            || !text(3)?.contains("/Type /Font")
            || !text(4)?.contains("/Type /Font")
        {
            return None;
        }
        let children = (0..pages)
            .map(|i| format!("{} 0 R", 5 + 2 * i))
            .collect::<Vec<_>>()
            .join(" ");
        if !text(2)?.contains(&format!("/Kids [{children}]")) {
            return None;
        }
        let first = 5 + 2 * pages;
        let mut used = std::collections::BTreeSet::new();
        for id in (5..first).step_by(2) {
            let page = text(id)?;
            if !page.contains("/Parent 2 0 R") || !page.contains(&format!("/Contents {} 0 R", id + 1)) {
                return None;
            }
            let (head, stream) = text(id + 1)?.split_once("\nstream\n")?;
            let len = head
                .strip_prefix("<< /Length ")?
                .strip_suffix(" >>")?
                .parse::<usize>()
                .ok()?;
            let stream = stream.strip_suffix("endstream")?;
            if stream.len() != len || !stream.contains(" l S") || !stream.contains(" Tj ET") {
                return None;
            }
            for line in stream.lines().filter(|s| s.ends_with(" Do Q")) {
                let i = line
                    .rsplit_once("/V")?
                    .1
                    .strip_suffix(" Do Q")?
                    .parse::<usize>()
                    .ok()?;
                if i >= count - first || !page.contains(&format!("/V{i} {} 0 R", first + i)) {
                    return None;
                }
                used.insert(i);
            }
        }
        if used.len() != count - first {
            return None;
        }
        for id in first..count {
            check_form(object(id)?)?
        }
        Some(())
    }
    verify(bytes, minimum_pages).is_some()
}

/// Check each reusable stream boundary and decode it exactly once.
fn check_form(body: &[u8]) -> Option<()> {
    let start = body.iter().position(|c| *c == b'\n')?;
    let head = std::str::from_utf8(&body[..start]).ok()?;
    if !head.starts_with("<< /Type /XObject /Subtype /Form /BBox [0 0 ")
        || !head.contains("/Filter /FlateDecode")
    {
        return None;
    }
    let length = head
        .rsplit_once("/Length ")?
        .1
        .strip_suffix(" >>")?
        .parse::<usize>()
        .ok()?;
    let compressed = body[start..]
        .strip_prefix(b"\nstream\n")?
        .strip_suffix(b"\nendstream")?;
    if compressed.len() != length {
        return None;
    }
    let mut decoder = ZlibDecoder::new(compressed);
    let mut paths = String::new();
    decoder
        .by_ref()
        .take(128 * 1024 * 1024)
        .read_to_string(&mut paths)
        .ok()?;
    if decoder.total_in() != length as u64
        || !paths.starts_with("0.001 0 0 0.001 0 0 cm\n")
        || !paths.ends_with(" l\nS\n")
    {
        return None;
    }
    Some(())
}
