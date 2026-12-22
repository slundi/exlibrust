//! Actions of each screen and their default keys.

use super::Action;

/// Declares an action enum with its configuration names and default keys.
macro_rules! actions {
    (
        $(#[$meta:meta])*
        $name:ident: $context:literal {
            $($(#[$doc:meta])* $variant:ident = $config:literal [$($key:literal),*]),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $($(#[$doc])* $variant),*
        }

        impl Action for $name {
            const CONTEXT: &'static str = $context;
            const ALL: &'static [Self] = &[$(Self::$variant),*];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $config),*
                }
            }

            fn default_keys(self) -> &'static [&'static str] {
                match self {
                    $(Self::$variant => &[$($key),*]),*
                }
            }
        }
    };
}

actions! {
    /// Library screen (book table).
    LibraryAction: "library" {
        /// Leave the program.
        Quit = "quit" ["q"],
        /// Next book.
        Down = "down" ["j", "Down"],
        /// Previous book.
        Up = "up" ["k", "Up"],
        /// One screen down.
        PageDown = "page_down" ["PageDown", "ctrl-d", "ctrl-f"],
        /// One screen up.
        PageUp = "page_up" ["PageUp", "ctrl-u", "ctrl-b"],
        /// First book.
        First = "first" ["g", "Home"],
        /// Last book.
        Last = "last" ["G", "End"],
        /// Read the selected book.
        Open = "open" ["Enter"],
        /// Search as you type.
        Search = "search" ["/"],
        /// Mark or unmark the selected book, then move down.
        Mark = "mark" ["Space"],
        /// Mark every book shown (matching the search), or unmark them.
        MarkAll = "mark_all" ["*"],
        /// Next sort key.
        Sort = "sort" ["s"],
        /// Reverse the order.
        Reverse = "reverse" ["S"],
        /// Import dialog.
        Import = "import" ["i"],
        /// Edit the metadata.
        Edit = "edit" ["e"],
        /// Remove the selected book.
        Remove = "remove" ["d", "Delete"],
        /// Look for missing files.
        CheckFiles = "check_files" ["c"],
        /// Write the metadata into the EPUB file.
        WriteMetadata = "write_metadata" ["w"],
        /// Rename the files after the library's pattern (with a preview).
        Rename = "rename" ["R"],
        /// Send to an e-reader.
        Send = "send" ["p"],
        /// Books on the e-readers.
        Devices = "devices" ["P"],
        /// Groups of duplicates: merge, keep both or dismiss.
        Duplicates = "duplicates" ["D"],
        /// Fetch metadata online: a candidate picker, or certain matches on the
        /// marked books.
        FetchMetadata = "fetch_metadata" ["f"],
        /// Reload the list.
        Reload = "reload" ["r", "ctrl-l"],
        /// Key help.
        Help = "help" ["?"],
    }
}

actions! {
    /// EPUB reader.
    EpubAction: "epub" {
        /// Back to the library.
        Close = "close" ["q"],
        /// Next page.
        NextPage = "next_page" ["Space", "l", "Right", "PageDown", "ctrl-f", "ctrl-d"],
        /// Previous page.
        PreviousPage = "previous_page" ["h", "Left", "PageUp", "Backspace", "ctrl-b", "ctrl-u"],
        /// One line down.
        ScrollDown = "scroll_down" ["j", "Down"],
        /// One line up.
        ScrollUp = "scroll_up" ["k", "Up"],
        /// Next chapter.
        NextChapter = "next_chapter" ["]"],
        /// Previous chapter.
        PreviousChapter = "previous_chapter" ["["],
        /// Start of the book.
        Start = "start" ["g", "Home"],
        /// End of the book.
        End = "end" ["G", "End"],
        /// Table of contents.
        Contents = "contents" ["t"],
        /// Search the book.
        Search = "search" ["/"],
        /// Next search match.
        NextMatch = "next_match" ["n"],
        /// Previous search match.
        PreviousMatch = "previous_match" ["N"],
        /// Add a bookmark.
        Bookmark = "bookmark" ["m"],
        /// Bookmark list.
        Bookmarks = "bookmarks" ["b"],
        /// Links on screen, to follow or copy one.
        Links = "links" ["f"],
        /// Back to where a followed link was.
        Back = "back" ["ctrl-o", "alt-Left"],
        /// Wider text column.
        Wider = "wider" ["+", "="],
        /// Narrower text column.
        Narrower = "narrower" ["-"],
        /// Key help.
        Help = "help" ["?"],
    }
}

actions! {
    /// Comic reader.
    ComicAction: "comic" {
        /// Back to the library.
        Close = "close" ["q"],
        /// Next page.
        NextPage = "next_page" ["Space", "PageDown"],
        /// Previous page.
        PreviousPage = "previous_page" ["PageUp", "Backspace"],
        /// Page on the right: next page, previous one in manga order.
        PageRight = "page_right" ["Right"],
        /// Page on the left: previous page, next one in manga order.
        PageLeft = "page_left" ["Left"],
        /// Scroll down, or next page at the bottom.
        ScrollDown = "scroll_down" ["j", "Down"],
        /// Scroll up, or previous page at the top.
        ScrollUp = "scroll_up" ["k", "Up"],
        /// Scroll right.
        ScrollRight = "scroll_right" ["l"],
        /// Scroll left.
        ScrollLeft = "scroll_left" ["h"],
        /// First page.
        First = "first" ["Home"],
        /// Last page.
        Last = "last" ["End"],
        /// Go to a page number.
        GoTo = "go_to" ["g"],
        /// Fit page / width / height.
        Fit = "fit" ["f"],
        /// Zoom in.
        ZoomIn = "zoom_in" ["+", "="],
        /// Zoom out.
        ZoomOut = "zoom_out" ["-"],
        /// Back to 100 %.
        ZoomReset = "zoom_reset" ["0"],
        /// Double pages.
        Spread = "spread" ["d"],
        /// Manga order (right to left).
        Direction = "direction" ["r"],
        /// Thumbnail strip.
        Thumbnails = "thumbnails" ["t"],
        /// Add a bookmark.
        Bookmark = "bookmark" ["m"],
        /// Bookmark list.
        Bookmarks = "bookmarks" ["b"],
        /// Key help.
        Help = "help" ["?"],
    }
}
