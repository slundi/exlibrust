//! Image checklist of the send dialog (`i`): the EPUB's images with their
//! sizes and a thumbnail of the highlighted one; Space keeps or drops one,
//! `a` / `n` / `c` keep all, none or the cover only. The choice is the
//! dialog's [`ImageChoice`], so the size estimate follows it.

use std::collections::{BTreeSet, HashMap};

use exlibrust_core::{BookId, BookImage, ImageChoice};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Stylize,
    text::{Line, Span},
    widgets::Paragraph,
};
use ratatui_image::Image;

use super::{
    KeyCode, KeyEvent,
    popup::{open_popup, popup},
    view::human_size,
};
use crate::{
    mouse::{Hits, Target},
    theme::{Themed, theme},
    worker::{Picture, Request},
};

/// Size of the thumbnail of the highlighted image (columns, rows).
pub(super) const THUMBNAIL: (u16, u16) = (30, 15);
/// Narrowest checklist showing the thumbnail beside the list.
const MIN_WIDTH_WITH_THUMBNAIL: u16 = 70;
/// Rows moved by Page Up / Page Down.
const PAGE: usize = 10;
/// Status when the book has no image to choose.
const NO_IMAGES: &str = "No images to choose from";

/// Key hints of the checklist.
pub(super) const IMAGE_KEYS: &[(&str, &str)] = &[
    ("Space", "keep / drop"),
    ("a n c", "all / none / cover"),
    ("j k", "move"),
    ("Enter", "done"),
];

/// The book's images and the checklist state.
#[derive(Debug, Default)]
pub(super) struct ImageList {
    /// `None` until listed (on the first `i`).
    images: Option<Result<Vec<BookImage>, String>>,
    /// Thumbnails asked for, by entry name.
    thumbnails: HashMap<String, Thumbnail>,
    /// Highlighted image while the checklist is open.
    open: Option<usize>,
}

/// A thumbnail asked for.
#[derive(Debug)]
enum Thumbnail {
    /// Not answered yet.
    Drawing,
    /// Ready to draw.
    Drawn(Picture),
    /// The image cannot be decoded.
    Failed,
}

/// Columns of the marker and the checkbox starting an image row: a click
/// there keeps or drops the image.
pub(super) const CHECKBOX_COLUMNS: u16 = 5;

/// What a key did in the checklist.
#[derive(Debug, Default)]
pub(super) struct KeyOutcome {
    /// The choice changed: the estimate is stale.
    pub changed: bool,
    /// Work for the worker (thumbnails).
    pub requests: Vec<Request>,
}

impl ImageList {
    /// Whether the checklist has the keyboard.
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens the checklist, listing the images the first time (and again
    /// after a failure); refuses when the book has none.
    pub(super) fn open(&mut self, id: BookId) -> Result<Vec<Request>, &'static str> {
        match &self.images {
            Some(Ok(list)) if list.is_empty() => Err(NO_IMAGES),
            Some(Ok(_)) => {
                self.open = Some(0);
                Ok(self.thumbnail_request(id).into_iter().collect())
            }
            None | Some(Err(_)) => {
                self.images = None;
                self.open = Some(0);
                Ok(vec![Request::BookImages(id)])
            }
        }
    }

    /// Stores the listing. Returns the requests to make and, when there is
    /// nothing to choose from, why (the checklist is closed then).
    pub(super) fn set_images(
        &mut self,
        id: BookId,
        images: Result<Vec<BookImage>, String>,
    ) -> (Vec<Request>, Option<String>) {
        let problem = match &images {
            Err(message) => Some(format!("Cannot list the images: {message}")),
            Ok(list) if list.is_empty() => Some(NO_IMAGES.to_owned()),
            Ok(_) => None,
        };
        self.images = Some(images);
        if problem.is_some() {
            self.open = None;
            return (Vec::new(), problem);
        }
        (self.thumbnail_request(id).into_iter().collect(), None)
    }

    /// Stores a drawn thumbnail (`None`: it cannot be drawn).
    pub(super) fn set_thumbnail(&mut self, name: String, picture: Option<Picture>) {
        if let Some(slot) = self.thumbnails.get_mut(&name) {
            *slot = picture.map_or(Thumbnail::Failed, Thumbnail::Drawn);
        }
    }

    fn listed(&self) -> &[BookImage] {
        match &self.images {
            Some(Ok(list)) => list,
            _ => &[],
        }
    }

    /// Asks for the thumbnail of the highlighted image once.
    fn thumbnail_request(&mut self, id: BookId) -> Option<Request> {
        let image = self.listed().get(self.open?)?;
        if self.thumbnails.contains_key(&image.name) {
            return None;
        }
        let name = image.name.clone();
        self.thumbnails.insert(name.clone(), Thumbnail::Drawing);
        Some(Request::ImageThumbnail {
            id,
            name,
            size: THUMBNAIL,
        })
    }

    /// Handles a key while the checklist is open.
    pub(super) fn on_key(
        &mut self,
        key: KeyEvent,
        choice: &mut ImageChoice,
        id: BookId,
    ) -> KeyOutcome {
        let Some(selected) = self.open else {
            return KeyOutcome::default();
        };
        let count = self.listed().len();
        let last = count.saturating_sub(1);
        let mut outcome = KeyOutcome::default();
        let previous = choice.clone();
        match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | 'i') => {
                self.open = None;
                return outcome;
            }
            KeyCode::Char('j') | KeyCode::Down => self.open = Some((selected + 1).min(last)),
            KeyCode::Char('k') | KeyCode::Up => self.open = Some(selected.saturating_sub(1)),
            KeyCode::PageDown => self.open = Some((selected + PAGE).min(last)),
            KeyCode::PageUp => self.open = Some(selected.saturating_sub(PAGE)),
            KeyCode::Home | KeyCode::Char('g') => self.open = Some(0),
            KeyCode::End | KeyCode::Char('G') => self.open = Some(last),
            KeyCode::Char(' ' | 'x') => {
                if let Some(image) = self.listed().get(selected) {
                    let mut kept = kept(self.listed(), choice);
                    if !kept.remove(&image.name) {
                        kept.insert(image.name.clone());
                    }
                    *choice = ImageChoice::from_kept(self.listed(), &kept);
                }
            }
            KeyCode::Char('a') => *choice = ImageChoice::All,
            KeyCode::Char('n') => *choice = ImageChoice::from_kept(self.listed(), &BTreeSet::new()),
            KeyCode::Char('c') if self.listed().iter().any(|image| image.cover) => {
                *choice = ImageChoice::CoverOnly;
            }
            _ => {}
        }
        outcome.changed = *choice != previous;
        outcome.requests.extend(self.thumbnail_request(id));
        outcome
    }

    /// A click on image `index`: highlights it and, with `toggle`, keeps or
    /// drops it (as Space).
    pub(super) fn click(
        &mut self,
        index: usize,
        toggle: bool,
        choice: &mut ImageChoice,
        id: BookId,
    ) -> KeyOutcome {
        if self.open.is_none() || index >= self.listed().len() {
            return KeyOutcome::default();
        }
        self.open = Some(index);
        // Null moves nothing: only the thumbnail of the new image is asked.
        let key = if toggle {
            KeyCode::Char(' ')
        } else {
            KeyCode::Null
        };
        self.on_key(KeyEvent::from(key), choice, id)
    }

    /// The "choose images" line of the send dialog.
    pub(super) fn summary(&self, choice: &ImageChoice) -> Line<'static> {
        let text = match (&self.images, choice) {
            (Some(Err(message)), _) => message.clone().error(),
            (Some(Ok(list)), _) if list.is_empty() => "none to choose from".muted(),
            (Some(Ok(list)), choice) => counts(list, choice).into(),
            (None, ImageChoice::All) => "all kept".into(),
            (None, ImageChoice::CoverOnly) => "the cover only".into(),
            (None, ImageChoice::Only(kept)) => format!("{} kept", kept.len()).into(),
        };
        Line::from(vec![
            Span::from("    "),
            "i".bold().accent(),
            " choose images: ".into(),
            text,
        ])
    }

    /// Draws the checklist over the send dialog.
    pub(super) fn render(
        &self,
        frame: &mut Frame,
        area: Rect,
        title: &str,
        choice: &ImageChoice,
        estimate: Line<'_>,
        hits: &Hits,
    ) {
        let rect = popup(
            area,
            area.width.saturating_sub(4).min(110),
            area.height.saturating_sub(2),
        );
        let inner = open_popup(frame, rect, " Images to send ");
        let [header, _, body, _, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(inner);
        let list = match &self.images {
            Some(Ok(list)) => list,
            Some(Err(message)) => {
                frame.render_widget(Paragraph::new(message.clone().error()), inner);
                return;
            }
            None => {
                frame.render_widget(Paragraph::new("Listing the images…".muted()), inner);
                return;
            }
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                title.to_owned().bold(),
                format!("  {}", counts(list, choice)).muted(),
            ])),
            header,
        );
        frame.render_widget(Paragraph::new(estimate), footer);
        let (rows_area, preview) = if body.width >= MIN_WIDTH_WITH_THUMBNAIL {
            let [rows, _, preview] = Layout::horizontal([
                Constraint::Fill(1),
                Constraint::Length(1),
                Constraint::Length(THUMBNAIL.0),
            ])
            .areas(body);
            (rows, Some(preview))
        } else {
            (body, None)
        };
        let selected = self.open.unwrap_or(0);
        let rows = usize::from(rows_area.height.max(1));
        let first = selected.saturating_sub(rows - 1);
        hits.rows(rows_area, first, list.len(), Target::Row);
        let prefix = common_folder(list);
        let lines: Vec<Line<'_>> = list
            .iter()
            .enumerate()
            .skip(first)
            .take(rows)
            .map(|(index, image)| {
                image_line(
                    image,
                    &image.name[prefix..],
                    choice.keeps(image),
                    index == selected,
                    rows_area.width,
                )
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), rows_area);
        if let (Some(preview), Some(image)) = (preview, list.get(selected)) {
            match self.thumbnails.get(&image.name) {
                Some(Thumbnail::Drawn(picture)) => {
                    frame.render_widget(Image::new(&picture.0), preview);
                }
                Some(Thumbnail::Failed) => frame.render_widget(
                    Paragraph::new("Cannot draw this image".muted()).centered(),
                    preview,
                ),
                _ => frame.render_widget(Paragraph::new("Drawing…".muted()).centered(), preview),
            }
        }
    }
}

/// Names of the images the choice keeps.
fn kept(images: &[BookImage], choice: &ImageChoice) -> BTreeSet<String> {
    images
        .iter()
        .filter(|image| choice.keeps(image))
        .map(|image| image.name.clone())
        .collect()
}

/// "2 of 5 kept · 1.2 MiB of 4.0 MiB" and its short forms.
fn counts(images: &[BookImage], choice: &ImageChoice) -> String {
    let total: u64 = images.iter().map(|image| image.size).sum();
    let kept: Vec<&BookImage> = images.iter().filter(|image| choice.keeps(image)).collect();
    let kept_size: u64 = kept.iter().map(|image| image.size).sum();
    let what = match choice {
        ImageChoice::All => format!("all {} kept", images.len()),
        ImageChoice::CoverOnly => "the cover only".to_owned(),
        ImageChoice::Only(_) if kept.is_empty() => "none kept".to_owned(),
        ImageChoice::Only(_) => format!("{} of {} kept", kept.len(), images.len()),
    };
    format!(
        "{what} · {} of {}",
        human_size(kept_size),
        human_size(total)
    )
}

/// Length of the folder all image names share (`OEBPS/images/`), hidden in
/// the list.
fn common_folder(images: &[BookImage]) -> usize {
    let Some((first, others)) = images.split_first() else {
        return 0;
    };
    let mut folder = first.name.rfind('/').map_or(0, |slash| slash + 1);
    for image in others {
        while folder > 0 && !image.name.starts_with(&first.name[..folder]) {
            folder = first.name[..folder - 1]
                .rfind('/')
                .map_or(0, |slash| slash + 1);
        }
    }
    folder
}

fn image_line(
    image: &BookImage,
    name: &str,
    kept: bool,
    selected: bool,
    width: u16,
) -> Line<'static> {
    const SIZE: usize = 10;
    const COVER: &str = "  cover";
    let checkbox = if kept { "[x] " } else { "[ ] " };
    let marker = if selected { "▌" } else { " " };
    let room = usize::from(width)
        .saturating_sub(marker.chars().count() + checkbox.len() + SIZE + COVER.len())
        .max(8);
    let shown = if name.chars().count() > room {
        let cut: String = name.chars().take(room - 1).collect();
        format!("{cut}…")
    } else {
        name.to_owned()
    };
    let mut spans = vec![
        Span::from(format!("{marker}{checkbox}")),
        Span::from(format!("{shown:<room$}")),
        format!("{:>SIZE$}", human_size(image.size)).muted(),
    ];
    if image.cover {
        spans.push(COVER.accent());
    }
    let line = Line::from(spans);
    if selected {
        line.style(theme().selection)
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(name: &str, size: u64, cover: bool) -> BookImage {
        BookImage {
            name: name.to_owned(),
            media_type: "image/png".to_owned(),
            size,
            cover,
        }
    }

    #[test]
    fn test_common_folder_is_hidden_up_to_a_slash() {
        let names = |list: &[&str]| -> Vec<BookImage> {
            list.iter().map(|name| image(name, 1, false)).collect()
        };
        assert_eq!(
            common_folder(&names(&["OEBPS/img/a.png", "OEBPS/img/b.png"])),
            10
        );
        assert_eq!(
            common_folder(&names(&["OEBPS/img/a.png", "OEBPS/x/b.png"])),
            6
        );
        assert_eq!(
            common_folder(&names(&["OEBPS/imgs/a.png", "OEBPS/img/b.png"])),
            6
        );
        assert_eq!(common_folder(&names(&["a.png", "OEBPS/b.png"])), 0);
        assert_eq!(common_folder(&names(&["OEBPS/a.png"])), 6);
        assert_eq!(common_folder(&[]), 0);
    }

    #[test]
    fn test_counts_describe_the_choice() {
        let list = [
            image("c.png", 1024, true),
            image("a.png", 2048, false),
            image("b.png", 1024, false),
        ];
        assert_eq!(
            counts(&list, &ImageChoice::All),
            "all 3 kept · 4.0 KiB of 4.0 KiB"
        );
        assert_eq!(
            counts(&list, &ImageChoice::CoverOnly),
            "the cover only · 1.0 KiB of 4.0 KiB"
        );
        assert_eq!(
            counts(&list, &ImageChoice::Only(BTreeSet::new())),
            "none kept · 0 B of 4.0 KiB"
        );
        let kept = BTreeSet::from(["a.png".to_owned(), "b.png".to_owned()]);
        assert_eq!(
            counts(&list, &ImageChoice::Only(kept)),
            "2 of 3 kept · 3.0 KiB of 4.0 KiB"
        );
    }

    #[test]
    fn test_long_names_are_cut() {
        let line = image_line(
            &image("a-very-long-image-name.png", 10, true),
            "a-very-long-image-name.png",
            true,
            true,
            30,
        );
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        // 30 columns: marker 1, checkbox 4, size 10, cover 7, name 8.
        assert!(text.starts_with("▌[x] a-very-…   "), "{text}");
        assert!(text.ends_with("  cover"), "{text}");
    }
}
