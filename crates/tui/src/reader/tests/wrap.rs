//! Word wrapping tests: breaks, styles, wide characters, preformatted
//! text, tables, link cells.

use std::ops::Range;

use exlibrust_core::TableRow;
use ratatui::{
    style::Style,
    text::{Line, Span},
};

use super::*;
use crate::reader::wrap::{
    LinkSpan, inline_style, preformatted, preformatted_linked, table, wrap, wrap_linked,
};
fn plain(text: &str) -> Inline {
    Inline {
        text: text.to_owned(),
        style: TextStyle::default(),
        link: None,
    }
}

fn texts(lines: &[Line<'_>]) -> Vec<String> {
    lines.iter().map(ToString::to_string).collect()
}

#[test]
fn test_wrap_breaks_between_words() {
    let lines = wrap(
        &[plain("the quick brown fox jumps")],
        Style::new(),
        10,
        &[],
        &[],
    );
    assert_eq!(texts(&lines), ["the quick", "brown fox", "jumps"]);
}

#[test]
fn test_wrap_keeps_styles_and_joins_words_across_inlines() {
    let bold = Inline {
        text: "bold".to_owned(),
        style: TextStyle {
            bold: true,
            ..TextStyle::default()
        },
        link: None,
    };
    let lines = wrap(
        &[plain("un"), bold, plain(" end")],
        Style::new(),
        20,
        &[],
        &[],
    );
    assert_eq!(texts(&lines), ["unbold end"]);
    assert_eq!(lines[0].spans[1].content, "bold");
    assert_eq!(lines[0].spans[1].style, Style::new().bold());
}

#[test]
fn test_wrap_prefixes_breaks_and_long_words() {
    let lines = wrap(
        &[plain("• item\nabcdefghijkl")],
        Style::new(),
        8,
        &[Span::raw("> ")],
        &[Span::raw("  ")],
    );
    assert_eq!(texts(&lines), ["> • item", "  abcdef", "  ghijkl"]);
    assert_eq!(texts(&wrap(&[], Style::new(), 8, &[], &[])), [""]);
}

#[test]
fn test_wrap_measures_wide_characters_and_keeps_nbsp() {
    let lines = wrap(
        &[plain("日本語 text 10\u{a0}km")],
        Style::new(),
        8,
        &[],
        &[],
    );
    assert_eq!(texts(&lines), ["日本語", "text", "10 km"]);
}

#[test]
fn test_wrap_linked_records_link_cells() {
    let link = |text: &str| Inline {
        text: text.to_owned(),
        style: TextStyle::default(),
        link: Some("#n".to_owned()),
    };
    let inlines = [plain("see "), link("the note"), plain(" or"), link(" x")];
    let prefix = [Span::raw("> ")];
    let lines = wrap_linked(
        &inlines,
        &[None, Some(0), None, Some(1)],
        Style::new(),
        12,
        (&prefix, &prefix),
    );
    let texts: Vec<String> = lines.iter().map(|line| line.line.to_string()).collect();
    assert_eq!(texts, ["> see the", "> note or x"]);
    let span = |columns: Range<u16>, link| LinkSpan { columns, link };
    assert_eq!(lines[0].links, [span(6..9, 0)], "after the prefix");
    // "note" is still link 0 on the next line; the space before "x"
    // follows plain text, so it is not part of link 1.
    assert_eq!(lines[1].links, [span(2..6, 0), span(10..11, 1)]);

    let joined = wrap_linked(&[link("a b")], &[Some(4)], Style::new(), 20, (&[], &[]));
    assert_eq!(joined[0].links, [span(0..3, 4)], "inner space included");

    let cut = wrap_linked(&[link("abcdef")], &[Some(2)], Style::new(), 4, (&[], &[]));
    assert_eq!(cut[1].links, [span(0..2, 2)], "long words keep their link");

    let pre = preformatted_linked(&[link("ab\ncd")], &[Some(3)], Style::new(), 10, &[]);
    assert_eq!(pre[1].links, [span(0..2, 3)]);
}

#[test]
fn test_preformatted_keeps_spaces_and_cuts() {
    let lines = preformatted(&[plain("a  b\n\tcdefgh")], Style::new(), 4, &[]);
    assert_eq!(texts(&lines), ["a  b", " cde", "fgh"]);
}

#[test]
fn test_table_columns_fit_and_header_rule() {
    let rows = vec![
        TableRow {
            header: true,
            cells: vec!["Name".into(), "Role".into()],
        },
        TableRow {
            header: false,
            cells: vec!["Paul".into(), "Duke of Arrakis".into()],
        },
    ];
    let lines = texts(&table(&rows, 20, &[]));
    assert_eq!(lines[0], "Name │ Role         ");
    assert_eq!(lines[1], format!("{}┼{}", "─".repeat(5), "─".repeat(14)));
    assert_eq!(lines[2], "Paul │ Duke of      ");
    assert_eq!(lines[3], "     │ Arrakis      ");
    let narrow = texts(&table(&rows, 6, &[]));
    assert_eq!(narrow[0], "Name ·");
}

#[test]
fn test_inline_styles() {
    let style = TextStyle {
        italic: true,
        strike: true,
        code: true,
        superscript: true,
        ..TextStyle::default()
    };
    let mapped = inline_style(style, true);
    assert_eq!(
        mapped,
        Style::new()
            .italic()
            .underlined()
            .crossed_out()
            .magenta()
            .dim()
    );
}
