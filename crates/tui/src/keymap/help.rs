//! Key help popups and status-line hints, built from the keys in use.

use super::{Action, Bindings, ComicAction, EpubAction, LibraryAction};

/// One line of a key help popup: the keys of `actions`, then `extra`
/// (fixed keys), and what they do.
#[derive(Debug, Clone, Copy)]
pub struct HelpEntry<A: 'static> {
    /// Actions whose keys are listed.
    pub actions: &'static [A],
    /// Fixed keys shown after them.
    pub extra: &'static str,
    /// Description.
    pub text: &'static str,
}

const fn entry<A>(actions: &'static [A], text: &'static str) -> HelpEntry<A> {
    HelpEntry {
        actions,
        extra: "",
        text,
    }
}

/// Help popup of the library screen.
pub const LIBRARY_HELP: &[HelpEntry<LibraryAction>] = {
    use LibraryAction as Do;
    &[
        entry(&[Do::Open], "read the selected book"),
        entry(&[Do::Down, Do::Up], "move"),
        entry(&[Do::First, Do::Last], "first / last book"),
        entry(&[Do::PageDown, Do::PageUp], "page down / up"),
        entry(
            &[Do::Search],
            "search (title, author, series, tags, synopsis)",
        ),
        HelpEntry {
            actions: &[],
            extra: "Esc",
            text: "clear the search, or quit",
        },
        entry(&[Do::Sort, Do::Reverse], "next sort key / reverse order"),
        entry(
            &[Do::Mark, Do::MarkAll],
            "mark / mark every book shown (Esc after the search unmarks)",
        ),
        entry(&[Do::Import], "import a file or folder (Tab completes)"),
        entry(
            &[Do::Edit],
            "edit metadata, of the marked books if any (fields get locked)",
        ),
        entry(&[Do::Remove], "remove the selected book"),
        entry(&[Do::CheckFiles], "check for missing files"),
        entry(
            &[Do::WriteMetadata],
            "write the metadata into the EPUB files (marked or selected)",
        ),
        entry(
            &[Do::Rename],
            "rename the files after the pattern (marked or selected)",
        ),
        entry(&[Do::Send], "send to an e-reader (optimise, choose images)"),
        entry(&[Do::Devices], "e-readers: books sent, delete them"),
        entry(
            &[Do::Duplicates],
            "duplicates: merge, keep both or dismiss (scan in the background)",
        ),
        entry(
            &[Do::FetchMetadata],
            "fetch metadata online (candidates; certain matches on the marked)",
        ),
        entry(&[Do::Reload], "reload"),
        entry(&[Do::Help], "this help"),
        HelpEntry {
            actions: &[Do::Quit],
            extra: "^c",
            text: "quit",
        },
    ]
};

/// Help popup of the EPUB reader.
pub const EPUB_HELP: &[HelpEntry<EpubAction>] = {
    use EpubAction as Do;
    &[
        entry(&[Do::NextPage], "next page"),
        entry(&[Do::PreviousPage], "previous page"),
        entry(
            &[Do::ScrollDown, Do::ScrollUp],
            "one line down / up (into the next / previous chapter)",
        ),
        entry(
            &[Do::NextChapter, Do::PreviousChapter],
            "next / previous chapter",
        ),
        entry(&[Do::Start, Do::End], "start / end of the book"),
        entry(&[Do::Contents], "table of contents"),
        entry(
            &[Do::Search, Do::NextMatch, Do::PreviousMatch],
            "search, next / previous match",
        ),
        entry(
            &[Do::Bookmark, Do::Bookmarks],
            "add bookmark / bookmarks (d removes)",
        ),
        entry(
            &[Do::Links],
            "links on screen: open or copy one (or click it)",
        ),
        entry(&[Do::Back], "back from a followed link"),
        entry(&[Do::Wider, Do::Narrower], "wider / narrower text"),
        entry(&[Do::Help], "this help"),
        HelpEntry {
            actions: &[Do::Close],
            extra: "Esc",
            text: "back to the library",
        },
    ]
};

/// Help popup of the comic reader.
pub const COMIC_HELP: &[HelpEntry<ComicAction>] = {
    use ComicAction as Do;
    &[
        entry(&[Do::NextPage, Do::PreviousPage], "next / previous page"),
        entry(
            &[Do::PageRight, Do::PageLeft],
            "page right / left (swapped in manga order)",
        ),
        entry(
            &[Do::ScrollDown, Do::ScrollUp],
            "scroll, or turn the page at the edge",
        ),
        entry(&[Do::ScrollLeft, Do::ScrollRight], "scroll sideways"),
        entry(&[Do::Fit], "fit page / width / height"),
        entry(
            &[Do::ZoomIn, Do::ZoomOut, Do::ZoomReset],
            "zoom in / out / reset",
        ),
        entry(&[Do::Spread], "double pages"),
        entry(&[Do::Direction], "toggle manga order (right to left)"),
        entry(&[Do::Thumbnails], "thumbnails"),
        entry(
            &[Do::GoTo, Do::First, Do::Last],
            "go to page / first / last",
        ),
        entry(
            &[Do::Bookmark, Do::Bookmarks],
            "add bookmark / bookmarks (d removes)",
        ),
        entry(&[Do::Help], "this help"),
        HelpEntry {
            actions: &[Do::Close],
            extra: "Esc",
            text: "back to the library",
        },
    ]
};

/// Lines of a help popup: keys and description. Entries without any key
/// are left out.
pub fn help_lines<A: Action>(
    bindings: &Bindings<A>,
    entries: &[HelpEntry<A>],
) -> Vec<(String, &'static str)> {
    entries
        .iter()
        .filter_map(|entry| {
            let mut groups: Vec<String> = entry
                .actions
                .iter()
                .map(|action| bindings.label(*action))
                .filter(|keys| !keys.is_empty())
                .collect();
            if !entry.extra.is_empty() {
                groups.push(entry.extra.to_owned());
            }
            (!groups.is_empty()).then(|| (groups.join("  "), entry.text))
        })
        .collect()
}

/// Status-line hints: the first key of each action; unbound ones are left
/// out.
pub fn hints<A: Action>(
    bindings: &Bindings<A>,
    actions: &[(A, &'static str)],
) -> Vec<(String, &'static str)> {
    actions
        .iter()
        .filter_map(|(action, text)| bindings.first(*action).map(|key| (key, *text)))
        .collect()
}
