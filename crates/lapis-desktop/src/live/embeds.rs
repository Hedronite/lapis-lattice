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
    !is_external(&image.target) && has_image_extension(&image.target)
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
        let close = lower.get(after..).and_then(|s| s.find('>'));
        let end = close.map_or(html.len(), |close| after.saturating_add(close).saturating_add(1));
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

fn passthrough_wiki_embed(image: &ImageRef) -> bool {
    image.wiki && !is_external(&image.target) && !has_image_extension(&image.target)
}

fn inline_image_replacement(
    info: (String, bool, bool),
    alt: &str,
    range: &Range<usize>,
    standalone: &[Standalone],
) -> Option<Replacement> {
    if range_in_standalone(range, standalone) {
        return None;
    }
    let image = finish_image(info, alt);
    if passthrough_wiki_embed(&image) {
        return None;
    }
    Some(Replacement { range: range.clone(), text: inline_replacement(&image) })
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
    if let Some(info) = info
        && let Some(replacement) = inline_image_replacement(info, &alt, &full, standalone)
    {
        out.push(replacement);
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

fn collect_html_block(
    events: &[(Event<'_>, Range<usize>)],
    source: &str,
    start: usize,
    start_range: &Range<usize>,
    out: &mut Vec<Replacement>,
) -> usize {
    let mut block_end = start_range.end;
    for (offset, (event, range)) in events.iter().skip(start).enumerate() {
        block_end = block_end.max(range.end);
        if matches!(event, Event::End(TagEnd::HtmlBlock)) {
            let block = start_range.start..block_end;
            let html = source.get(block.start..block.end).unwrap_or("");
            collect_html_replacements(html, &block, out);
            return start.saturating_add(offset).saturating_add(1);
        }
    }
    events.len()
}

fn collect_replacements(
    events: &[(Event<'_>, Range<usize>)],
    source: &str,
    standalone: &[Standalone],
    out: &mut Vec<Replacement>,
) {
    let mut i = 0usize;
    while let Some((event, range)) = events.get(i) {
        if matches!(event, Event::Start(Tag::HtmlBlock)) {
            i = collect_html_block(events, source, i, range, out);
        } else {
            i = replacement_step(events, event, range, i, standalone, out);
        }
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
    collect_replacements(&events, source, &standalone, &mut replacements);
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
#[path = "embeds_tests.rs"]
mod tests;
