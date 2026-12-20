//! XHTML parsing tests: blocks, styles, lists, tables, entities, broken markup.

use super::*;

fn page(body: &str) -> Document {
    parse(&format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head><title>Ignored title</title><style>p {{ color: red; }}</style></head>
<body>{body}</body></html>"#
    ))
}

fn texts(document: &Document) -> Vec<String> {
    document.blocks.iter().map(Block::plain_text).collect()
}

#[test]
fn test_paragraphs_collapse_whitespace_and_skip_head() {
    let document = page("<p>  Hello\n   <b>bold</b>  world </p>\n<p> </p><div>Second</div>");
    assert_eq!(texts(&document), ["Hello bold world", "Second"]);
    let first = &document.blocks[0];
    assert_eq!(first.kind, BlockKind::Paragraph);
    assert_eq!(first.content.len(), 3);
    assert!(first.content[1].style.bold);
    assert!(!document.truncated);
}

#[test]
fn test_inline_styles_links_and_entities() {
    let document = page(
        r##"<p><em>It&#8217;s</em> <strong><i>both</i></strong> <code>x&lt;y</code>
        <a href="/OEBPS/c2.xhtml#n1">note<sup>1</sup></a>&nbsp;&mdash; <s>gone</s> <u>u</u><sub>2</sub> AT&T</p>"##,
    );
    let content = &document.blocks[0].content;
    let find = |text: &str| {
        content
            .iter()
            .find(|inline| inline.text.contains(text))
            .unwrap()
    };
    assert!(find("It’s").style.italic);
    let both = find("both").style;
    assert!(both.bold && both.italic);
    assert!(find("x<y").style.code);
    assert_eq!(find("note").link.as_deref(), Some("/OEBPS/c2.xhtml#n1"));
    let note = find("1");
    assert!(note.style.superscript && note.link.is_some());
    assert!(find("gone").style.strike);
    assert!(find("u").style.underline);
    assert!(find("2").style.subscript);
    let text = document.blocks[0].plain_text();
    assert!(text.contains("note1\u{a0}— gone"), "{text}");
    assert!(text.ends_with("AT&T"), "dangling ampersand kept: {text}");
}

#[test]
fn test_headings_lists_quotes_and_rules() {
    let document = page(
        r#"<h2 id="top">Title</h2>
        <ol start="3"><li>Three</li><li><p>Four</p><p>more</p>
          <ul><li>Nested</li></ul></li></ol>
        <ul><li>Dot</li></ul>
        <blockquote><p>Quoted</p><blockquote>Deeper</blockquote></blockquote>
        <hr/><p>After</p>"#,
    );
    let kinds: Vec<&BlockKind> = document.blocks.iter().map(|block| &block.kind).collect();
    assert_eq!(kinds[0], &BlockKind::Heading(2));
    let marker = |index: usize| match &document.blocks[index].kind {
        BlockKind::ListItem { marker } => marker.clone(),
        other => panic!("expected a list item, got {other:?}"),
    };
    assert_eq!(marker(1).as_deref(), Some("3."));
    assert_eq!(marker(2).as_deref(), Some("4."));
    assert_eq!(marker(3), None, "continuation paragraph");
    assert_eq!(marker(4).as_deref(), Some("◦"));
    assert_eq!(document.blocks[4].list_depth, 2);
    assert_eq!(marker(5).as_deref(), Some("•"));
    assert_eq!(document.blocks[6].quote_depth, 1);
    assert_eq!(document.blocks[7].quote_depth, 2);
    assert_eq!(document.blocks[8].kind, BlockKind::Rule);
    assert_eq!(document.blocks[9].quote_depth, 0);
    assert_eq!(document.anchor("top"), Some(0));
}

#[test]
fn test_preformatted_keeps_whitespace() {
    let document = page("<pre>\nfn main() {\n    run();\n}\n\n</pre>");
    assert_eq!(document.blocks[0].kind, BlockKind::Preformatted);
    assert_eq!(
        document.blocks[0].plain_text(),
        "fn main() {\n    run();\n}"
    );
}

#[test]
fn test_images_split_paragraphs_and_svg_covers() {
    let document = page(
        r#"<p>Before<img src="/OEBPS/i/a.png" alt="A map"/>after</p>
        <svg xmlns:xlink="http://www.w3.org/1999/xlink"><title>x</title><text>no</text>
        <image xlink:href="/OEBPS/i/cover.jpg"/></svg><img alt="no source"/>"#,
    );
    assert_eq!(texts(&document), ["Before", "A map", "after", ""]);
    assert_eq!(
        document.blocks[1].kind,
        BlockKind::Image {
            href: "/OEBPS/i/a.png".into(),
            alt: "A map".into()
        }
    );
    assert!(matches!(
        &document.blocks[3].kind,
        BlockKind::Image { href, .. } if href == "/OEBPS/i/cover.jpg"
    ));
}

#[test]
fn test_tables_become_plain_cells() {
    let document = page(
        r#"<table><caption>ignored?</caption><tr><th>Name</th><th>Qty</th></tr>
        <tr><td><p>Apple</p><p>green</p></td><td>3 <img alt="pcs"/></td></tr><tr></tr></table>
        <p>Next</p>"#,
    );
    let BlockKind::Table { rows } = &document.blocks[1].kind else {
        panic!("expected a table: {:?}", document.blocks);
    };
    assert_eq!(rows.len(), 2, "empty rows dropped");
    assert!(rows[0].header && !rows[1].header);
    assert_eq!(rows[1].cells, ["Apple green", "3 pcs"]);
    assert_eq!(document.blocks[2].plain_text(), "Next");
}

#[test]
fn test_line_breaks() {
    let document = page("<p><br/>One<br/>two<br/></p>");
    let text = document.blocks[0].plain_text();
    assert_eq!(text, "One\ntwo", "edge line breaks dropped");
}

#[test]
fn test_malformed_input_keeps_the_start() {
    let document = parse("<html><body><p>Kept</p><p>Lost <b>here</p></i><p>x</body><<");
    assert!(document.truncated);
    assert_eq!(texts(&document)[0], "Kept");
    let tolerant = parse("<body><p>Open <i>italic</p><p>Next</P></body>");
    assert!(!tolerant.truncated, "mismatched case and nesting tolerated");
    assert_eq!(texts(&tolerant), ["Open italic", "Next"]);
}

#[test]
fn test_anchor_at_the_end_points_to_last_block() {
    let document = page("<p>Only</p><span id=\"end\"/>");
    assert_eq!(document.anchor("end"), Some(0));
    assert_eq!(parse("").blocks.len(), 0);
}
