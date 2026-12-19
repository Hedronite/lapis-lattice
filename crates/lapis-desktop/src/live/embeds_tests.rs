//! Unit tests for the Reading-view image embed sanitizer and segmenter.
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
    for url in ["http://x/b.png", "file:///etc/passwd", "data:image/png;base64,AAAA", "//cdn.invalid/c.png"] {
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
    let block =
        Standalone { range: 10..20, target: "a.png".into(), alt: "a".into(), width_hint: None, wiki: false };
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

/// Checks multiline and unclosed raw HTML `<img>` tags are neutralized.
///
/// # Panics
/// Panics when an assertion fails.
#[test]
fn multiline_and_unclosed_html_img_tags_are_neutralized() {
    let block_source = "<div>\n<img\n  src=\"https://tracker.invalid/p.png\">\n</div>\n";
    let block = joined(&reading_parts(block_source));
    assert!(!block.to_ascii_lowercase().contains("<img"), "{block}");
    assert!(block.contains("[Remote image blocked (offline): tracker.invalid]"), "{block}");
    let bare_source = "<img\n  src=\"https://tracker.invalid/p.png\">\n";
    let bare = joined(&reading_parts(bare_source));
    assert!(!bare.to_ascii_lowercase().contains("<img"), "{bare}");
    assert!(bare.contains("[Remote image blocked (offline): tracker.invalid]"), "{bare}");
    let local = joined(&reading_parts("<div>\n<img\n  src=\"local.png\"\n  alt=\"Local art\">\n</div>\n"));
    assert!(!local.to_ascii_lowercase().contains("<img"), "{local}");
    assert!(local.contains("[Remote image blocked (offline): Local art]"), "{local}");
    let closed = "<img src=\"https://tracker.invalid/p.png\"";
    let tags = find_img_tags(closed);
    assert_eq!(tags.len(), 1, "{tags:?}");
    if let Some((start, end, text)) = tags.first() {
        assert_eq!((*start, *end), (0, closed.len()));
        assert_eq!(text, "[Remote image blocked (offline): tracker.invalid]");
    }
    let unclosed = joined(&reading_parts("<div>\n<img src=\"https://tracker.invalid/p.png\"\n"));
    assert!(!unclosed.to_ascii_lowercase().contains("<img"), "{unclosed}");
    assert!(unclosed.contains("[Remote image blocked (offline): tracker.invalid]"), "{unclosed}");
}

/// Checks non-image wiki embeds pass through untouched for wiki linking.
///
/// # Panics
/// Panics when an assertion fails.
#[test]
fn non_image_wiki_embeds_pass_through_untouched() {
    for embed in ["![[other-note]]", "![[other-note|Alias]]", "![[paper.pdf]]"] {
        let standalone = format!("{embed}\n");
        let parts = reading_parts(&standalone);
        assert_eq!(parts, vec![ReadingPart::Markdown(standalone.clone())], "{embed}: {parts:?}");
        let text = joined(&parts);
        assert!(!text.contains("lapis-image:"), "{embed}: {text}");
        assert!(text.contains(embed), "{embed}: {text}");
        let inline_source = format!("See {embed} here.\n");
        let inline = reading_parts(&inline_source);
        assert_eq!(inline, vec![ReadingPart::Markdown(inline_source.clone())], "{embed}: {inline:?}");
        let inline_text = joined(&inline);
        assert!(!inline_text.contains("lapis-image:"), "{embed}: {inline_text}");
        assert!(inline_text.contains(embed), "{embed}: {inline_text}");
    }
}

/// Checks external wiki embeds stay blocked and non-wiki embeds still rewrite.
///
/// # Panics
/// Panics when an assertion fails.
#[test]
fn external_wiki_embeds_remain_blocked_while_nonwiki_rewrites() {
    let external = reading_parts("![[https://tracker.invalid/a.png]]");
    let external_text = joined(&external);
    assert!(!external_text.contains("!["), "{external_text}");
    assert!(external_text.contains("[Remote image blocked (offline): tracker.invalid]"), "{external_text}");
    let note = reading_parts("![[https://tracker.invalid/note]]");
    let note_text = joined(&note);
    assert!(!note_text.contains("!["), "{note_text}");
    assert!(note_text.contains("[Remote image blocked (offline): tracker.invalid]"), "{note_text}");
    let pdf = reading_parts("See ![paper](paper.pdf) end.\n");
    let pdf_text = joined(&pdf);
    assert!(!pdf_text.contains("!["), "{pdf_text}");
    assert!(pdf_text.contains("[paper](<lapis-image:paper.pdf>)"), "{pdf_text}");
    let wiki_img = reading_parts("See ![[inline.png]] end.\n");
    let wiki_text = joined(&wiki_img);
    assert!(!wiki_text.contains("!["), "{wiki_text}");
    assert!(wiki_text.contains("[inline.png](<lapis-image:inline.png>)"), "{wiki_text}");
}
