//! AST-safe, zero-egress image sanitizer for Reading view.
//!
//! Images are recognized by `pulldown-cmark` rather than by regexes, so code
//! fences, inline code, reference definitions and block structure stay intact.
//! Markdown chunks keep `[[wikilinks]]` for the later wiki rewrite pass.
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// Private link scheme that routes local image clicks back to the workspace.
pub(crate) const IMAGE_SCHEME: &str = "lapis-image:";
const WIDTH_MIN: u32 = 64;
const WIDTH_MAX: u32 = 720;

/// One top-level block of a Markdown note rendered in Reading view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadingPart {
    /// Markdown that must still pass through the wiki link rewrite.
    Markdown(String),
    /// A standalone local image rendered as an inline card.
    ImageBlock { target: String, alt: String, width_hint: Option<u32>, wiki: bool },
}

#[derive(Debug, Clone)]
struct ImageRef {
    target: String,
    alt: String,
    wiki: bool,
    width_hint: Option<u32>,
}

#[derive(Debug, Clone)]
struct Standalone {
    range: Range<usize>,
    target: String,
    alt: String,
    width_hint: Option<u32>,
    wiki: bool,
}

#[derive(Debug, Clone)]
struct Replacement {
    range: Range<usize>,
    text: String,
}

fn options() -> Options {
    Options::ENABLE_TABLES
        .union(Options::ENABLE_TASKLISTS)
        .union(Options::ENABLE_STRIKETHROUGH)
        .union(Options::ENABLE_WIKILINKS)
}

fn is_container_start(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::List(_)
            | Tag::Item
            | Tag::BlockQuote(_)
            | Tag::FootnoteDefinition(_)
            | Tag::Table(_)
            | Tag::TableHead
            | Tag::TableRow
            | Tag::TableCell
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
    )
}

fn is_container_end(end: &TagEnd) -> bool {
    matches!(
        end,
        TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::BlockQuote(_)
            | TagEnd::FootnoteDefinition
            | TagEnd::Table
            | TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::TableCell
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
    )
}

fn image_ref(tag: &Tag<'_>) -> Option<(String, bool, bool)> {
    let Tag::Image { link_type, dest_url, .. } = tag else { return None };
    let wiki = matches!(link_type, LinkType::WikiLink { .. });
    let has_alias = matches!(link_type, LinkType::WikiLink { has_pothole: true });
    Some((dest_url.trim().to_string(), wiki, has_alias))
}

fn wiki_width(wiki: bool, has_alias: bool, alt: &str) -> Option<u32> {
    if wiki && has_alias {
        alt.parse::<u32>().ok().map(|width| width.clamp(WIDTH_MIN, WIDTH_MAX))
    } else {
        None
    }
}

fn finish_image(info: (String, bool, bool), alt: &str) -> ImageRef {
    let (target, wiki, has_alias) = info;
    let trimmed = alt.trim();
    let width_hint = wiki_width(wiki, has_alias, trimmed);
    let mut alt = trimmed.to_string();
    if width_hint.is_some() || alt.is_empty() {
        alt = target.clone();
    }
    ImageRef { target, alt, wiki, width_hint }
}

fn find_image_start(events: &[(Event<'_>, Range<usize>)]) -> Option<usize> {
    let mut i = 0usize;
    while let Some((event, _)) = events.get(i) {
        if matches!(event, Event::Start(Tag::Image { .. })) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_image_end(events: &[(Event<'_>, Range<usize>)], start: usize) -> Option<usize> {
    let mut i = start;
    while let Some((event, _)) = events.get(i) {
        if matches!(event, Event::End(TagEnd::Image)) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn is_empty_text(event: &Event<'_>) -> bool {
    if let Event::Text(text) = event {
        return text.trim().is_empty();
    }
    false
}

fn is_paragraph_edge(event: &Event<'_>) -> bool {
    matches!(event, Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph))
}

fn only_paragraph_edges(events: &[(Event<'_>, Range<usize>)]) -> bool {
    for (event, _) in events {
        if !is_paragraph_edge(event) && !is_empty_text(event) {
            return false;
        }
    }
    true
}

fn alt_from_inner(events: &[(Event<'_>, Range<usize>)]) -> String {
    let mut alt = String::new();
    for (event, _) in events {
        if let Event::Text(text) | Event::Code(text) = event {
            alt.push_str(text);
        } else if matches!(event, Event::SoftBreak | Event::HardBreak) {
            alt.push(' ');
        }
    }
    alt
}

fn image_span(events: &[(Event<'_>, Range<usize>)]) -> Option<(usize, usize)> {
    let start = find_image_start(events)?;
    let end = find_image_end(events, start)?;
    Some((start, end))
}

fn edges_only(events: &[(Event<'_>, Range<usize>)], start: usize, end: usize) -> bool {
    let Some(before) = events.get(..start) else { return false };
    let Some(after) = events.get(end + 1..) else { return false };
    only_paragraph_edges(before) && only_paragraph_edges(after)
}

fn image_info_at(events: &[(Event<'_>, Range<usize>)], start: usize) -> Option<(String, bool, bool)> {
    let (event, _) = events.get(start)?;
    if let Event::Start(tag @ Tag::Image { .. }) = event { image_ref(tag) } else { None }
}

fn inspect_standalone(events: &[(Event<'_>, Range<usize>)]) -> Option<ImageRef> {
    let (start, end) = image_span(events)?;
    if !edges_only(events, start, end) {
        return None;
    }
    let info = image_info_at(events, start)?;
    let inner = events.get(start..end)?;
    Some(finish_image(info, &alt_from_inner(inner)))
}

fn paragraph_end_offset(events: &[(Event<'_>, Range<usize>)], start: usize) -> Option<usize> {
    let mut i = start;
    while let Some((event, _)) = events.get(i) {
        if matches!(event, Event::End(TagEnd::Paragraph)) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn local_image_allowed(image: &ImageRef) -> bool {
    !is_external(&image.target) && (image.wiki || has_image_extension(&image.target))
}

fn standalone_block_range(slice: &[(Event<'_>, Range<usize>)], open: &Range<usize>) -> Range<usize> {
    let close = slice.last().map(|(_, range)| range).unwrap_or(open);
    open.start.min(close.start)..open.end.max(close.end)
}

fn standalone_paragraph(
    events: &[(Event<'_>, Range<usize>)],
    start: usize,
    open: &Range<usize>,
    out: &mut Vec<Standalone>,
) -> Option<usize> {
    let end = paragraph_end_offset(events, start)?;
    let slice = events.get(start..=end)?;
    let image = inspect_standalone(slice)?;
    if !local_image_allowed(&image) {
        return None;
    }
    out.push(Standalone {
        range: standalone_block_range(slice, open),
        target: image.target,
        alt: image.alt,
        width_hint: image.width_hint,
        wiki: image.wiki,
    });
    Some(end.saturating_add(1))
}

fn collect_start(
    events: &[(Event<'_>, Range<usize>)],
    tag: &Tag<'_>,
    range: &Range<usize>,
    i: usize,
    depth: &mut usize,
    out: &mut Vec<Standalone>,
) -> usize {
    if is_container_start(tag) {
        *depth += 1;
        return i + 1;
    }
    if !matches!(tag, Tag::Paragraph) || *depth != 0 {
        return i + 1;
    }
    standalone_paragraph(events, i, range, out).unwrap_or(i + 1)
}

fn collect_step(
    events: &[(Event<'_>, Range<usize>)],
    event: &Event<'_>,
    range: &Range<usize>,
    i: usize,
    depth: &mut usize,
    out: &mut Vec<Standalone>,
) -> usize {
    match event {
        Event::Start(tag) => collect_start(events, tag, range, i, depth, out),
        Event::End(end) => {
            if is_container_end(end) {
                *depth = depth.saturating_sub(1);
            }
            i + 1
        }
        _ => i + 1,
    }
}

fn collect_standalone(events: &[(Event<'_>, Range<usize>)], out: &mut Vec<Standalone>) {
    let mut depth = 0usize;
    let mut i = 0usize;
    while let Some((event, range)) = events.get(i) {
        i = collect_step(events, event, range, i, &mut depth, out);
    }
}

fn is_external(target: &str) -> bool {
    let lower = target.trim().to_ascii_lowercase();
    ["http://", "https://", "file://", "data:", "//"].iter().any(|prefix| lower.starts_with(prefix))
}

/// Whether a target ends in a supported local image extension.
pub(crate) fn has_image_extension(target: &str) -> bool {
    let path = target.split(['?', '#']).next().unwrap_or(target);
    let ext = path.rsplit('.').next().unwrap_or("");
    matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "svg")
}

fn after_scheme<'a>(s: &'a str, scheme: &str) -> Option<&'a str> {
    let prefix = s.get(..scheme.len())?;
    prefix.eq_ignore_ascii_case(scheme).then(|| s.get(scheme.len()..).unwrap_or(""))
}

fn url_host(target: &str) -> Option<String> {
    let target = target.trim();
    let rest = ["https://", "http://", "//"].into_iter().find_map(|scheme| after_scheme(target, scheme))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    (!host.is_empty()).then(|| host.to_string())
}

fn blocked_label(target: &str, alt: &str) -> String {
    if let Some(host) = url_host(target) {
        return host;
    }
    let lower = target.trim().to_ascii_lowercase();
    if lower.starts_with("data:") {
        return "data".into();
    }
    let alt = alt.trim();
    if !alt.is_empty() {
        return alt.to_string();
    }
    if !target.trim().is_empty() {
        return target.trim().to_string();
    }
    "image".into()
}

fn blocked_placeholder(target: &str, alt: &str) -> String {
    format!("[Remote image blocked (offline): {}]", blocked_label(target, alt))
}

fn clean_target(target: &str) -> String {
    target.trim().trim_matches(['<', '>']).replace(['<', '>'], "")
}

fn clean_alt(alt: &str, fallback: &str) -> String {
    let text = alt.trim().replace(['[', ']', '\n', '\r'], " ");
    if text.is_empty() { fallback.to_string() } else { text }
}

fn inline_replacement(image: &ImageRef) -> String {
    if is_external(&image.target) {
        return blocked_placeholder(&image.target, &image.alt);
    }
    let target = clean_target(&image.target);
    let alt = clean_alt(&image.alt, &target);
    format!("[{alt}](<{IMAGE_SCHEME}{target}>)")
}

fn attr_space(byte: Option<u8>) -> bool {
    matches!(byte, Some(b' ' | b'\t' | b'\n' | b'\r' | b'/'))
}

fn attr_boundaries(lower: &str, at: usize, len: usize) -> bool {
    let bytes = lower.as_bytes();
    let before = at == 0 || attr_space(bytes.get(at - 1).copied());
    let after = bytes.get(at + len).copied();
    before && (after == Some(b'=') || attr_space(after))
}

fn find_attr_name(lower: &str, offset: usize, name: &str) -> Option<usize> {
    lower.get(offset..)?.find(name)
}

fn attr_value_start(tag: &str, lower: &str, after: usize) -> Option<usize> {
    let rest = lower.get(after..)?;
    let trimmed = rest.trim_start();
    if !trimmed.starts_with('=') {
        return None;
    }
    let gap = rest.len().saturating_sub(trimmed.len()).saturating_add(1);
    let start = after.saturating_add(gap);
    let value = tag.get(start..)?;
    Some(start.saturating_add(value.len().saturating_sub(value.trim_start().len())))
}

fn unquote_attr(value: &str) -> String {
    let quote = value.as_bytes().first().copied();
    let raw = if matches!(quote, Some(b'"' | b'\'')) {
        let q = if quote == Some(b'"') { '"' } else { '\'' };
        value.get(1..).unwrap_or("").split(q).next().unwrap_or("")
    } else {
        value.split(char::is_whitespace).next().unwrap_or("").trim_end_matches('>')
    };
    raw.trim().to_string()
}

fn html_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut offset = 0usize;
    while let Some(rel) = find_attr_name(&lower, offset, name) {
        let at = offset + rel;
        if attr_boundaries(&lower, at, name.len())
            && let Some(start) = attr_value_start(tag, &lower, at + name.len())
        {
            return Some(unquote_attr(tag.get(start..).unwrap_or("")));
        }
        offset = at + 1;
    }
    None
}

fn find_img_tags(html: &str) -> Vec<(usize, usize, String)> {
    let lower = html.to_ascii_lowercase();
    let mut tags = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel) = lower.get(cursor..).and_then(|s| s.find("<img")) {
        let start = cursor.saturating_add(rel);
        let after = start.saturating_add(4);
        let boundary =
            lower.as_bytes().get(after).is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/');
        if !boundary {
            cursor = start.saturating_add(1);
            continue;
        }
        let Some(close) = lower.get(after..).and_then(|s| s.find('>')) else { break };
        let end = after.saturating_add(close).saturating_add(1);
        let tag = html.get(start..end).unwrap_or("");
        let src = html_attr(tag, "src").unwrap_or_default();
        let alt = html_attr(tag, "alt").unwrap_or_default();
        tags.push((start, end, blocked_placeholder(&src, &alt)));
        cursor = end;
    }
    tags
}

fn collect_html_replacements(html: &str, range: &Range<usize>, out: &mut Vec<Replacement>) {
    for (start, end, text) in find_img_tags(html) {
        let full = range.start.saturating_add(start)..range.start.saturating_add(end);
        out.push(Replacement { range: full, text });
    }
}

fn range_in_standalone(range: &Range<usize>, standalone: &[Standalone]) -> bool {
    for block in standalone {
        if range.start >= block.range.start && range.end <= block.range.end {
            return true;
        }
    }
    false
}

fn collect_image_alt(events: &[(Event<'_>, Range<usize>)], start: usize) -> (usize, String) {
    let mut alt = String::new();
    let mut j = start;
    while let Some((event, _)) = events.get(j) {
        if matches!(event, Event::End(TagEnd::Image)) {
            return (j.saturating_add(1), alt);
        }
        if let Event::Text(text) | Event::Code(text) = event {
            alt.push_str(text);
        } else if matches!(event, Event::SoftBreak | Event::HardBreak) {
            alt.push(' ');
        }
        j += 1;
    }
    (j, alt)
}

fn collect_image_replacement(
    events: &[(Event<'_>, Range<usize>)],
    tag: &Tag<'_>,
    range: &Range<usize>,
    i: usize,
    standalone: &[Standalone],
    out: &mut Vec<Replacement>,
) -> usize {
    let info = image_ref(tag);
    let (next, alt) = collect_image_alt(events, i);
    let end_range = events.get(next.saturating_sub(1)).map(|(_, r)| r).unwrap_or(range);
    let full = range.start.min(end_range.start)..range.end.max(end_range.end);
    if !range_in_standalone(&full, standalone)
        && let Some(info) = info
    {
        let image = finish_image(info, &alt);
        out.push(Replacement { range: full, text: inline_replacement(&image) });
    }
    next
}

fn replacement_step(
    events: &[(Event<'_>, Range<usize>)],
    event: &Event<'_>,
    range: &Range<usize>,
    i: usize,
    standalone: &[Standalone],
    out: &mut Vec<Replacement>,
) -> usize {
    if let Event::Start(tag @ Tag::Image { .. }) = event {
        return collect_image_replacement(events, tag, range, i, standalone, out);
    }
    if let Event::Html(html) | Event::InlineHtml(html) = event {
        collect_html_replacements(html, range, out);
    }
    i + 1
}

fn collect_replacements(
    events: &[(Event<'_>, Range<usize>)],
    standalone: &[Standalone],
    out: &mut Vec<Replacement>,
) {
    let mut i = 0usize;
    while let Some((event, range)) = events.get(i) {
        i = replacement_step(events, event, range, i, standalone, out);
    }
}

fn push_markdown(parts: &mut Vec<ReadingPart>, slice: impl FnOnce() -> String) {
    let text = slice();
    if !text.trim().is_empty() {
        parts.push(ReadingPart::Markdown(text));
    }
}

fn render_markdown_range(source: &str, range: Range<usize>, replacements: &[Replacement]) -> String {
    let mut out = String::new();
    let mut cursor = range.start;
    for replacement in replacements {
        if replacement.range.start < range.start || replacement.range.end > range.end {
            continue;
        }
        out.push_str(source.get(cursor..replacement.range.start).unwrap_or(""));
        out.push_str(&replacement.text);
        cursor = replacement.range.end;
    }
    out.push_str(source.get(cursor..range.end).unwrap_or(""));
    out
}
/// Splits note source into Markdown chunks and standalone local image blocks,
/// neutralizing every image and raw HTML `<img>` before it reaches GPUI.
pub(crate) fn reading_parts(source: &str) -> Vec<ReadingPart> {
    let events: Vec<(Event<'_>, Range<usize>)> =
        Parser::new_ext(source, options()).into_offset_iter().collect();
    let mut standalone = Vec::new();
    collect_standalone(&events, &mut standalone);
    let mut replacements = Vec::new();
    collect_replacements(&events, &standalone, &mut replacements);
    replacements.sort_by_key(|r| (r.range.start, r.range.end));
    let mut parts = Vec::new();
    let mut cursor = 0usize;
    for block in &standalone {
        let range = cursor..block.range.start;
        push_markdown(&mut parts, || render_markdown_range(source, range.clone(), &replacements));
        parts.push(ReadingPart::ImageBlock {
            target: block.target.clone(),
            alt: block.alt.clone(),
            width_hint: block.width_hint,
            wiki: block.wiki,
        });
        cursor = block.range.end;
    }
    if cursor <= source.len() {
        let range = cursor..source.len();
        push_markdown(&mut parts, || render_markdown_range(source, range.clone(), &replacements));
    }
    parts
}
#[cfg(test)]
mod tests {
    use super::*;
    fn joined(parts: &[ReadingPart]) -> String {
        parts
            .iter()
            .filter_map(|part| match part {
                ReadingPart::Markdown(text) => Some(text.as_str()),
                ReadingPart::ImageBlock { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    /// Checks remote Markdown images become offline placeholder text.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn remote_markdown_images_become_offline_placeholders() {
        let source = "Before ![alt](https://tracker.invalid/a.png) after.\n";
        let parts = reading_parts(source);
        let text = joined(&parts);
        assert!(!text.contains("!["), "{text}");
        assert!(text.contains("[Remote image blocked (offline): tracker.invalid]"), "{text}");
        assert!(text.contains("Before") && text.contains("after."), "{text}");
        for url in
            ["http://x/b.png", "file:///etc/passwd", "data:image/png;base64,AAAA", "//cdn.invalid/c.png"]
        {
            let source = format!("![{url}]({url})");
            let parts = reading_parts(&source);
            let text = joined(&parts);
            assert!(!text.contains("!["), "{text}");
            assert!(text.contains("[Remote image blocked (offline):"), "{text}");
        }
    }
    /// Checks raw HTML `img` tags are neutralized regardless of case.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn raw_html_img_tags_are_neutralized_case_insensitively() {
        for source in [
            "Text <img src=\"https://tracker.invalid/p.png\" alt=\"pixel\"> end",
            "Text <IMG SRC=https://tracker.invalid/p.png> end",
            "<div><img src='http://x/y.png' alt='hero'></div>",
        ] {
            let parts = reading_parts(source);
            let text = joined(&parts);
            assert!(!text.to_ascii_lowercase().contains("<img"), "{text}");
            assert!(text.contains("[Remote image blocked (offline):"), "{text}");
        }
    }
    /// Checks local raw HTML images use alt or source labels and leave no tag.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn local_html_img_uses_alt_or_source_label_without_leaving_a_tag() {
        let parts = reading_parts("Hi <img src=\"local.png\" alt=\"Local art\"> there");
        let text = joined(&parts);
        assert!(!text.to_ascii_lowercase().contains("<img"), "{text}");
        assert!(text.contains("[Remote image blocked (offline): Local art]"), "{text}");
        let parts = reading_parts("Hi <img src=\"local.png\">");
        assert!(joined(&parts).contains("local.png"));
    }
    /// Checks reference-style Markdown images are neutralized at their span.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn reference_style_images_are_neutralized_at_the_image_span() {
        let source = "Look ![alt][ref] now.\n\n[ref]: https://tracker.invalid/a.png\n";
        let parts = reading_parts(source);
        let text = joined(&parts);
        assert!(!text.contains("![alt][ref]"), "{text}");
        assert!(text.contains("[Remote image blocked (offline): tracker.invalid]"), "{text}");
    }
    /// Checks code fences and inline code keep image-like text byte-for-byte.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn code_fences_and_inline_code_stay_verbatim() {
        let source = "Code `![x](https://tracker.invalid/a.png)` and `![[img.png]]`.\n\n```md\n![y](https://tracker.invalid/b.png)\n![[img.png]]\n```\n";
        let parts = reading_parts(source);
        assert_eq!(parts, vec![ReadingPart::Markdown(source.to_string())]);
    }
    /// Checks inline local images rewrite in place inside lists, quotes and tables.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn inline_local_images_rewrite_in_place_and_keep_block_structure() {
        let source = "1. First ![chart](images/chart.png) item\n2. Second [[note]]\n\n> Quote ![[pic.png|320]]\n\n| A | B |\n|---|---|\n| ![x](a.svg) | cell |\n";
        let parts = reading_parts(source);
        let text = joined(&parts);
        assert!(!text.contains("!["), "{text}");
        assert!(!text.contains("![["), "{text}");
        assert!(text.contains("1. First [chart](<lapis-image:images/chart.png>) item"), "{text}");
        assert!(text.contains("2. Second [[note]]"), "{text}");
        assert!(text.contains("> Quote [pic.png](<lapis-image:pic.png>)"), "{text}");
        assert!(text.contains("| [x](<lapis-image:a.svg>) | cell |"), "{text}");
    }
    /// Checks standalone local image paragraphs become image blocks with clamped width hints.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn standalone_local_images_become_image_blocks_with_width_hints() {
        let source = "Intro\n\n![[img.png]]\n\n![[chart.svg|320]]\n\n![[wide.png|9999]]\n\n![[photo.png|tiny]]\n\n![Alt text](rel/pic.png)\n\nTail\n";
        let parts = reading_parts(source);
        let blocks: Vec<_> = parts
            .iter()
            .filter_map(|part| match part {
                ReadingPart::ImageBlock { target, alt, width_hint, wiki } => {
                    Some((target.as_str(), alt.as_str(), *width_hint, *wiki))
                }
                ReadingPart::Markdown(_) => None,
            })
            .collect();
        assert_eq!(
            blocks,
            vec![
                ("img.png", "img.png", None, true),
                ("chart.svg", "chart.svg", Some(320), true),
                ("wide.png", "wide.png", Some(720), true),
                ("photo.png", "tiny", None, true),
                ("rel/pic.png", "Alt text", None, false),
            ]
        );
        let text = joined(&parts);
        assert!(text.contains("Intro") && text.contains("Tail"), "{text}");
        assert!(!text.contains("!["), "{text}");
    }
    /// Checks a standalone remote image remains a Markdown offline placeholder.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn standalone_remote_image_stays_a_markdown_placeholder() {
        let parts = reading_parts("![alt](https://tracker.invalid/a.png)");
        assert!(matches!(parts.as_slice(), [ReadingPart::Markdown(_)]), "{parts:?}");
        if let Some(ReadingPart::Markdown(text)) = parts.first() {
            assert!(text.contains("[Remote image blocked (offline): tracker.invalid]"), "{text}");
        }
    }
    /// Checks width hint clamping and non-numeric wiki aliases becoming alt text.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn small_and_large_width_hints_clamp_and_non_numeric_alias_is_alt() {
        assert_eq!(
            reading_parts("![[a.png|1]]"),
            vec![ReadingPart::ImageBlock {
                target: "a.png".into(),
                alt: "a.png".into(),
                width_hint: Some(WIDTH_MIN),
                wiki: true,
            }]
        );
        assert_eq!(
            reading_parts("![[a.png|chart]]"),
            vec![ReadingPart::ImageBlock {
                target: "a.png".into(),
                alt: "chart".into(),
                width_hint: None,
                wiki: true,
            }]
        );
    }
    /// Checks helper edge cases for schemes, hosts, attributes and extensions.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn image_helpers_cover_external_schemes_and_attribute_forms() {
        assert!(is_external("HTTPS://x/y"));
        assert!(is_external("//x/y"));
        assert!(!is_external("images/a.png"));
        assert_eq!(url_host("https://host.invalid/a.png"), Some("host.invalid".into()));
        assert_eq!(url_host("//cdn.invalid/x"), Some("cdn.invalid".into()));
        assert_eq!(url_host("file:///etc/passwd"), None);
        assert_eq!(blocked_label("data:image/png;base64,AA", "alt"), "data");
        assert_eq!(blocked_label("file:///x", "alt"), "alt");
        assert_eq!(blocked_label("", ""), "image");
        let tags = find_img_tags("<img data-src=\"no\" src=https://host.invalid/a.png alt='A'>");
        assert_eq!(tags.len(), 1);
        if let Some(tag) = tags.first() {
            assert!(tag.2.contains("host.invalid"), "{tag:?}");
        }
        assert!(html_attr("<img alt=\"x\">", "src").is_none());
        assert!(html_attr("<img alt>", "alt").is_none());
        assert_eq!(html_attr("<img ALT='Single'>", "alt").as_deref(), Some("Single"));
        assert_eq!(html_attr("<img src=unquoted>", "src").as_deref(), Some("unquoted"));
        assert_eq!(html_attr("<img src = \"Spaced\">", "src").as_deref(), Some("Spaced"));
        assert_eq!(html_attr("<img alt = 'A'>", "alt").as_deref(), Some("A"));
        assert_eq!(
            reading_parts("![sketch\n`code`](rel/pic.png)"),
            vec![ReadingPart::ImageBlock {
                target: "rel/pic.png".into(),
                alt: "sketch code".into(),
                width_hint: None,
                wiki: false,
            }]
        );
        assert!(has_image_extension("a/b.JPEG?x=1"));
        assert!(!has_image_extension("a/b.txt"));
    }
    fn parse_events(source: &str) -> Vec<(Event<'_>, Range<usize>)> {
        Parser::new_ext(source, options()).into_offset_iter().collect()
    }
    /// Checks parser options enable tables, task lists, strikethrough and wikilinks.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn options_enable_tables_tasks_strikethrough_and_wikilinks() {
        let opts = options();
        for flag in [
            Options::ENABLE_TABLES,
            Options::ENABLE_TASKLISTS,
            Options::ENABLE_STRIKETHROUGH,
            Options::ENABLE_WIKILINKS,
        ] {
            assert!(opts.contains(flag), "missing option {flag:?}");
        }
        assert!(!opts.contains(Options::ENABLE_FOOTNOTES));
    }
    /// Checks container classifiers accept starts/ends and reject paragraph edges.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn container_helpers_classify_lists_quotes_and_tables() {
        let source = "- item\n\n> quote\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let events = parse_events(source);
        let mut saw_start = false;
        let mut saw_end = false;
        for (event, _) in &events {
            if let Event::Start(tag) = event
                && is_container_start(tag)
            {
                saw_start = true;
            }
            if let Event::End(end) = event
                && is_container_end(end)
            {
                saw_end = true;
            }
        }
        assert!(saw_start, "expected a container start");
        assert!(saw_end, "expected a container end");
        assert!(!is_container_start(&Tag::Paragraph));
        assert!(!is_container_end(&TagEnd::Paragraph));
    }
    /// Checks image width alias hints require both wiki syntax and an alias.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn wiki_width_requires_wiki_image_and_alias() {
        assert_eq!(wiki_width(true, true, "320"), Some(320));
        assert_eq!(wiki_width(true, true, "9999"), Some(WIDTH_MAX));
        assert_eq!(wiki_width(true, false, "320"), None);
        assert_eq!(wiki_width(false, true, "320"), None);
        assert_eq!(wiki_width(false, false, "320"), None);
    }
    /// Checks event classifiers distinguish blank text, paragraph edges and content.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn event_classifiers_and_edges_only_reject_content() {
        let space = Event::Text("   ".into());
        let content = Event::Text("x".into());
        let code = Event::Code("x".into());
        assert!(is_empty_text(&space));
        assert!(!is_empty_text(&content));
        assert!(!is_empty_text(&code));
        assert!(is_paragraph_edge(&Event::Start(Tag::Paragraph)));
        assert!(is_paragraph_edge(&Event::End(TagEnd::Paragraph)));
        assert!(!is_paragraph_edge(&content));
        let edge = (Event::Start(Tag::Paragraph), 0..0);
        let end_edge = (Event::End(TagEnd::Paragraph), 0..0);
        let blank = (Event::Text(" ".into()), 0..1);
        let textual = (Event::Text("x".into()), 0..1);
        assert!(only_paragraph_edges(&[edge.clone(), blank, end_edge.clone()]));
        assert!(!only_paragraph_edges(&[edge, textual, end_edge]));
        let events = parse_events("![alt](pic.png)");
        assert_eq!(find_image_start(&[]), None);
        assert_eq!(find_image_start(&parse_events("plain")), None);
        let start = find_image_start(&events);
        assert!(start.is_some(), "expected image start");
        if let Some(start) = start {
            let end = find_image_end(&events, start);
            assert!(end.is_some(), "expected image end");
            if let Some(end) = end {
                assert!(edges_only(&events, start, end));
                let mut broken = events.clone();
                broken.insert(0, (Event::Text("x".into()), 0..1));
                assert!(!edges_only(&broken, start + 1, end + 1));
            }
        }
    }
    /// Checks standalone paragraph extraction advances past the paragraph end event.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn standalone_paragraph_reports_next_event_after_paragraph_end() {
        let events = parse_events("![[pic.png]]");
        let start = events.iter().position(|(event, _)| matches!(event, Event::Start(Tag::Paragraph)));
        assert!(start.is_some(), "expected paragraph start");
        if let Some(start) = start {
            let end = paragraph_end_offset(&events, start);
            assert!(end.is_some(), "expected paragraph end");
            if let Some(end) = end {
                let mut out = Vec::new();
                let open = events.get(start).map_or(0..0, |(_, range)| range.clone());
                let next = standalone_paragraph(&events, start, &open, &mut out);
                assert_eq!(next, Some(end + 1));
                assert_eq!(out.len(), 1);
            }
        }
    }
    /// Checks alt collection returns the event index immediately after the image end.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn collect_image_alt_reports_index_after_end_and_alt_text() {
        let events = parse_events("![alt](pic.png)");
        let start = find_image_start(&events);
        assert!(start.is_some(), "expected image start");
        if let Some(start) = start {
            let end = find_image_end(&events, start);
            assert!(end.is_some(), "expected image end");
            if let Some(end) = end {
                let (next, alt) = collect_image_alt(&events, start);
                assert_eq!(next, end + 1);
                assert_eq!(alt, "alt");
            }
        }
    }
    /// Checks standalone range containment rejects ranges extending before or after.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn range_in_standalone_requires_both_bounds_inside_block() {
        let block = Standalone {
            range: 10..20,
            target: "a.png".into(),
            alt: "a".into(),
            width_hint: None,
            wiki: false,
        };
        assert!(range_in_standalone(&(10..20), std::slice::from_ref(&block)));
        assert!(!range_in_standalone(&(9..15), std::slice::from_ref(&block)));
        assert!(!range_in_standalone(&(15..21), std::slice::from_ref(&block)));
        assert!(!range_in_standalone(&(8..21), std::slice::from_ref(&block)));
    }
    /// Checks markdown range rendering skips replacements crossing either boundary.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn render_markdown_range_ignores_replacements_outside_range() {
        let source = "0123456789";
        let end_over = [Replacement { range: 2..4, text: "X".into() }];
        assert_eq!(render_markdown_range(source, 0..3, &end_over), "012");
        assert_eq!(render_markdown_range(source, 0..5, &end_over), "01X4");
        let start_before = [Replacement { range: 0..3, text: "X".into() }];
        assert_eq!(render_markdown_range(source, 1..5, &start_before), "1234");
    }
    /// Checks img tag scanning handles exact boundaries, slash tags and non-tags.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn find_img_tags_handles_tag_boundaries_and_exact_ranges() {
        let first = "<img src=\"one\">";
        let html = format!("{first}<img src=\"two\"/>");
        let tags = find_img_tags(&html);
        assert_eq!(tags.len(), 2, "{tags:?}");
        if let [a, b] = tags.as_slice() {
            assert_eq!(a.0, 0);
            assert_eq!(a.1, first.len());
            assert_eq!(a.2, "[Remote image blocked (offline): one]");
            assert_eq!(b.0, first.len());
            assert_eq!(b.1, html.len());
            assert_eq!(b.2, "[Remote image blocked (offline): two]");
        }
        assert_eq!(find_img_tags("<img>").len(), 1);
        assert_eq!(find_img_tags("<img/>").len(), 1);
        assert_eq!(find_img_tags("<img/src=x>").len(), 1);
        assert!(find_img_tags("<imgx src=\"x\">").is_empty());
    }
    /// Checks top-level inline images stay inline while container images never extract.
    ///
    /// # Panics
    /// Panics when an assertion fails.
    #[test]
    fn inline_paragraphs_and_container_images_stay_markdown() {
        let inline = reading_parts("Intro ![alt](pic.png) tail\n");
        assert!(matches!(inline.as_slice(), [ReadingPart::Markdown(_)]), "{inline:?}");
        assert!(joined(&inline).contains("Intro [alt](<lapis-image:pic.png>) tail"), "{inline:?}");
        let ending = reading_parts("Intro ![alt](pic.png)\n");
        assert!(matches!(ending.as_slice(), [ReadingPart::Markdown(_)]), "{ending:?}");
        assert!(joined(&ending).contains("Intro [alt](<lapis-image:pic.png>)"), "{ending:?}");
        let quoted = reading_parts("> before\n>\n> ![[inside.png]]\n\n![[outside.png]]\n");
        let blocks: Vec<_> = quoted
            .iter()
            .filter_map(|part| match part {
                ReadingPart::ImageBlock { target, alt, width_hint, wiki } => {
                    Some((target.as_str(), alt.as_str(), *width_hint, *wiki))
                }
                ReadingPart::Markdown(_) => None,
            })
            .collect();
        assert_eq!(blocks, vec![("outside.png", "outside.png", None, true)]);
        assert!(joined(&quoted).contains("[inside.png](<lapis-image:inside.png>)"), "{quoted:?}");
    }
}
