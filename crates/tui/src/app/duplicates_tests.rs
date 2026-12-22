//! Tests of the duplicates panel: scan, choice of the copy to keep, merge,
//! keep both, dismiss.

use exlibrust_core::{
    BookFormat, Confidence, DuplicateCopy, DuplicateGroup, MergeOthers, MergePlan, Quality,
    QualityReason, RemoveFiles,
};

use super::{
    update_tests::{book, loaded, press, screen},
    *,
};

fn status(app: &App) -> &str {
    &app.status.as_ref().unwrap().text
}

pub(super) fn group(ids: &[i64], confidence: Confidence) -> DuplicateGroup {
    DuplicateGroup {
        confidence,
        similarity: (confidence == Confidence::SameContent).then_some(0.87),
        copies: ids
            .iter()
            .map(|id| DuplicateCopy {
                book: book(*id),
                pages: (*id == 4).then_some(120),
                quality: Quality::from(vec![
                    QualityReason::Format {
                        format: BookFormat::Epub,
                        epub_version: Some(3),
                    },
                    QualityReason::NoCover,
                    QualityReason::TableOfContents { entries: 0 },
                ]),
            })
            .collect(),
    }
}

fn plan(keep: i64, removed: &[i64]) -> MergePlan {
    MergePlan {
        keep: BookId(keep),
        removed: removed.iter().map(|id| BookId(*id)).collect(),
        metadata: book(keep).metadata,
        filled: exlibrust_core::FieldSet::SERIES,
        progress_from: Some(BookId(removed[0])),
        bookmarks: 2,
        devices: vec!["kobo".into()],
        cover_from: Some(BookId(removed[0])),
        attached: Vec::new(),
        deleted: Vec::new(),
        renamed: Vec::new(),
    }
}

/// The panel open on two groups: books 1 + 2 (same content), 3 + 4 (ISBN).
pub(super) fn panel() -> App {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('D'));
    assert_eq!(app.take_requests(), [Request::FindDuplicates]);
    app.on_response(Response::Duplicates(vec![
        group(&[1, 2], Confidence::SameContent),
        group(&[3, 4], Confidence::SameIsbn),
    ]));
    app
}

#[test]
fn test_d_scans_with_progress_then_shows_the_groups() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('D'));
    assert_eq!(app.take_requests(), [Request::FindDuplicates]);
    let rendered = screen(&app, 120, 30);
    assert!(rendered.contains("Looking for duplicates"), "{rendered}");
    assert!(rendered.contains("Duplicates: scanning…"));
    app.on_response(Response::ScanProgress {
        stage: ScanStage::Signatures,
        done: 2,
        total: 5,
    });
    assert!(screen(&app, 120, 30).contains("Duplicates: reading 2/5"));
    app.on_response(Response::ScanProgress {
        stage: ScanStage::Rating,
        done: 1,
        total: 4,
    });
    assert!(screen(&app, 120, 30).contains("Duplicates: rating copies 1/4"));
    press(&mut app, KeyCode::Char('r'));
    assert!(app.take_requests().is_empty(), "one scan at a time");

    app.on_response(Response::Duplicates(vec![
        group(&[1, 2], Confidence::SameContent),
        group(&[3, 4], Confidence::Doubtful),
    ]));
    assert!(app.scan.is_none());
    let rendered = screen(&app, 120, 30);
    assert!(rendered.contains("2 groups"), "{rendered}");
    assert!(rendered.contains("content  Book 1 ×2"));
    assert!(rendered.contains("doubtful Book 3 ×2"));
    assert!(rendered.contains("Same content (87 % in common)"));
    assert!(rendered.contains("◉ keep Book 1"), "the recommended copy");
    assert!(rendered.contains("score -1"));
    assert!(rendered.contains("+4  EPUB 3") && rendered.contains("-5  no cover"));
    assert!(rendered.contains("+0  no table of contents"));
    assert!(rendered.contains("dune.epub"));
    assert!(rendered.contains("Space keep this copy"), "key hints");

    press(&mut app, KeyCode::Char('j'));
    let rendered = screen(&app, 120, 30);
    assert!(rendered.contains("Doubtful: an ISBN shared"));
    assert!(rendered.contains("120 pages"));
}

#[test]
fn test_the_chosen_copy_is_kept_in_the_merge() {
    let mut app = panel();
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Char(' '));
    assert!(screen(&app, 120, 30).contains("◉ keep Book 2"));
    press(&mut app, KeyCode::Char('m'));
    assert_eq!(
        app.take_requests(),
        [Request::PlanMerge {
            keep: BookId(2),
            others: vec![BookId(1)]
        }]
    );
    assert_eq!(status(&app), "Preparing the merge…");

    app.on_response(Response::MergePlan(Box::new(plan(9, &[1]))));
    assert!(
        screen(&app, 120, 30).contains("2 groups"),
        "another plan: ignored"
    );
    app.on_response(Response::MergePlan(Box::new(plan(2, &[1]))));
    let rendered = screen(&app, 120, 30);
    assert!(
        rendered.contains("Merge 1 book into “Book 2”?"),
        "{rendered}"
    );
    assert!(rendered.contains("Filled from the others: series"));
    assert!(rendered.contains("Reading position from book 1"));
    assert!(rendered.contains("2 bookmarks moved over"));
    assert!(rendered.contains("Cover from book 1"));
    assert!(rendered.contains("E-reader copies on kobo"));
    assert!(
        rendered.contains("D merge, delete their files"),
        "key hints"
    );

    press(&mut app, KeyCode::Char('z'));
    let Mode::Duplicates(panel) = &app.mode else {
        panic!("expected the panel");
    };
    assert!(panel.confirm.is_some(), "other keys keep asking");
    press(&mut app, KeyCode::Char('D'));
    assert_eq!(
        app.take_requests(),
        [Request::Merge {
            keep: BookId(2),
            others: vec![BookId(1)],
            action: MergeOthers::Remove(RemoveFiles::Delete)
        }]
    );
    assert_eq!(status(&app), "Merging 2 books…");

    app.marked.insert(BookId(1));
    app.on_response(Response::Merged(Box::new(plan(2, &[1]))));
    assert_eq!(status(&app), "Merged 1 book into “Book 2”");
    assert!(app.marked.is_empty(), "the removed book's mark goes");
    assert!(matches!(app.take_requests()[0], Request::Books { .. }));
    let rendered = screen(&app, 120, 30);
    assert!(rendered.contains("1 group") && rendered.contains("Book 3 ×2"));
}

#[test]
fn test_merge_actions_and_cancel() {
    for (code, action) in [
        (KeyCode::Enter, Some(MergeOthers::Remove(RemoveFiles::Keep))),
        (KeyCode::Char('a'), Some(MergeOthers::Attach)),
        (KeyCode::Char('n'), None),
    ] {
        let mut app = panel();
        press(&mut app, KeyCode::Char('m'));
        app.on_response(Response::MergePlan(Box::new(plan(1, &[2]))));
        app.take_requests();
        press(&mut app, code);
        let requests = app.take_requests();
        match action {
            Some(action) => assert_eq!(
                requests,
                [Request::Merge {
                    keep: BookId(1),
                    others: vec![BookId(2)],
                    action
                }]
            ),
            None => assert!(requests.is_empty()),
        }
        let Mode::Duplicates(panel) = &app.mode else {
            panic!("the panel stays open");
        };
        assert!(panel.confirm.is_none());
    }
}

#[test]
fn test_keep_both_and_not_duplicates_drop_the_group() {
    let mut app = panel();
    press(&mut app, KeyCode::Char('s'));
    assert_eq!(
        status(&app),
        "Kept both: the group comes back at the next scan"
    );
    assert!(app.take_requests().is_empty());
    let rendered = screen(&app, 120, 30);
    assert!(rendered.contains("1 group") && !rendered.contains("Book 1 ×2"));

    press(&mut app, KeyCode::Char('x'));
    assert_eq!(
        app.take_requests(),
        [Request::DismissDuplicates(vec![BookId(3), BookId(4)])]
    );
    app.on_response(Response::Dismissed(vec![BookId(3), BookId(4)]));
    assert_eq!(status(&app), "2 books marked as not duplicates");
    assert!(screen(&app, 120, 30).contains("No duplicates left."));
    for code in [KeyCode::Char('m'), KeyCode::Char('x'), KeyCode::Char('s')] {
        press(&mut app, code);
    }
    assert!(app.take_requests().is_empty(), "nothing to act on");
}

#[test]
fn test_closing_keeps_the_groups_and_late_results_wait_for_d() {
    let mut app = panel();
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));
    // A dismissal answered after closing still drops the group.
    app.on_response(Response::Dismissed(vec![BookId(1), BookId(2)]));
    press(&mut app, KeyCode::Char('D'));
    assert!(app.take_requests().is_empty(), "no new scan");
    assert!(screen(&app, 120, 30).contains("1 group"));

    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.take_requests(), [Request::FindDuplicates]);
    press(&mut app, KeyCode::Char('q'));
    app.on_response(Response::Duplicates(vec![group(
        &[1, 2],
        Confidence::ExactCopy,
    )]));
    assert_eq!(
        status(&app),
        "Found 1 group of duplicates: press D to see them"
    );
    press(&mut app, KeyCode::Char('D'));
    assert!(screen(&app, 120, 30).contains("Exact copies (same file)"));
    press(&mut app, KeyCode::Esc);

    app.found = None;
    press(&mut app, KeyCode::Char('D'));
    press(&mut app, KeyCode::Esc);
    app.on_response(Response::Duplicates(Vec::new()));
    assert_eq!(status(&app), "No duplicates found");
}

#[test]
fn test_failed_scan_is_shown() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('D'));
    app.on_response(Response::ScanFailed("disk on fire".into()));
    assert_eq!(status(&app), "Duplicate scan failed: disk on fire");
    assert!(screen(&app, 120, 30).contains("The scan failed: disk on fire"));
    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.take_requests().last(), Some(&Request::FindDuplicates));
    assert!(screen(&app, 120, 30).contains("Looking for duplicates"));
}

#[test]
fn test_many_copies_scroll_to_the_cursor() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('D'));
    app.on_response(Response::Duplicates(vec![group(
        &[1, 2, 3, 4, 5, 6, 7],
        Confidence::SameMetadata,
    )]));
    press(&mut app, KeyCode::BackTab);
    let rendered = screen(&app, 120, 24);
    assert!(rendered.contains("▶ ○      Book 7"), "{rendered}");
    assert!(rendered.contains("Same title, author, volume and language"));
    press(&mut app, KeyCode::Char('h'));
    press(&mut app, KeyCode::Char('l'));
    press(&mut app, KeyCode::Char('l'));
    assert!(screen(&app, 120, 24).contains("▶ ◉ keep Book 1"), "wrapped");
}
