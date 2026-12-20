//! Comic page rendering: decoded-page cache, spreads, fit, zoom and pan.
//!
//! The visible part of the (virtual) spread is cut and scaled straight to
//! the viewport's pixel size, so zooming into a large scan never allocates
//! more than one screenful.

use std::{collections::VecDeque, sync::Arc};

use image::{DynamicImage, GenericImageView, Rgba, RgbaImage, imageops::FilterType};
use ratatui_image::FontSize;

/// Decoded pages kept for page turns back and forth.
const CACHE_PAGES: usize = 8;
/// Part of the viewport kept on screen when panning (the rest scrolls).
const PAN_OVERLAP: f32 = 0.2;

/// How the page (or spread) is scaled to the viewport.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fit {
    /// Whole page visible.
    #[default]
    Page,
    /// Page width fills the viewport; pan vertically.
    Width,
    /// Page height fills the viewport; pan horizontally.
    Height,
}

impl Fit {
    /// The next mode in the `f` key cycle.
    pub fn next(self) -> Self {
        match self {
            Self::Page => Self::Width,
            Self::Width => Self::Height,
            Self::Height => Self::Page,
        }
    }

    /// Name shown in the status line.
    pub fn name(self) -> &'static str {
        match self {
            Self::Page => "fit page",
            Self::Width => "fit width",
            Self::Height => "fit height",
        }
    }
}

/// What to draw: the pages, how, and where the window is.
#[derive(Debug, Clone, PartialEq)]
pub struct PageView {
    /// Number of the request; the reader drops older answers.
    pub generation: u64,
    /// One page, or two for a spread, in reading order.
    pub pages: Vec<usize>,
    /// Manga: the first page of a spread goes on the right.
    pub right_to_left: bool,
    /// Viewport in cells (columns, rows).
    pub size: (u16, u16),
    /// Scaling mode.
    pub fit: Fit,
    /// Zoom in percent of the fit (100 = fit).
    pub zoom: u16,
    /// Window position over the overflow, 0 (top, left) to 1 (bottom, right).
    pub pan: (f32, f32),
}

/// Result of [`compose`].
#[derive(Debug)]
pub struct Composed {
    /// The visible window, scaled to the viewport.
    pub image: DynamicImage,
    /// Pan increment per key press on each axis (0 when nothing overflows).
    pub pan_step: (f32, f32),
}

/// Recently decoded pages (least recently used dropped first).
#[derive(Debug, Default)]
pub struct PageCache {
    pages: VecDeque<(usize, Arc<DynamicImage>)>,
}

impl PageCache {
    /// Cached page, marked as recently used.
    pub fn get(&mut self, index: usize) -> Option<Arc<DynamicImage>> {
        let position = self.pages.iter().position(|(page, _)| *page == index)?;
        let entry = self.pages.remove(position)?;
        let image = Arc::clone(&entry.1);
        self.pages.push_back(entry);
        Some(image)
    }

    /// Whether `index` is cached (without touching the order).
    pub fn contains(&self, index: usize) -> bool {
        self.pages.iter().any(|(page, _)| *page == index)
    }

    /// Caches a page, evicting the least recently used beyond the capacity.
    pub fn insert(&mut self, index: usize, image: Arc<DynamicImage>) {
        self.pages.retain(|(page, _)| *page != index);
        self.pages.push_back((index, image));
        while self.pages.len() > CACHE_PAGES {
            self.pages.pop_front();
        }
    }
}

/// Pages actually shown for a requested spread: a landscape page (already a
/// double spread in the scan) is shown alone.
pub fn shown_pages(pages: &[(usize, Arc<DynamicImage>)]) -> usize {
    let landscape = |image: &DynamicImage| image.width() > image.height();
    if pages.len() > 1 && pages.iter().any(|(_, image)| landscape(image)) {
        1
    } else {
        pages.len()
    }
}

/// Cuts and scales the visible window of `pages` (in display order, left to
/// right) for a viewport of `size` cells.
pub fn compose(
    pages: &[&DynamicImage],
    size: (u16, u16),
    font: FontSize,
    fit: Fit,
    zoom: u16,
    pan: (f32, f32),
) -> Composed {
    let viewport_width = f64::from(size.0) * f64::from(font.width);
    let viewport_height = f64::from(size.1) * f64::from(font.height);
    // Virtual spread: every page scaled to the tallest page's height.
    let height = pages
        .iter()
        .map(|page| f64::from(page.height()))
        .fold(1.0, f64::max);
    let widths: Vec<f64> = pages
        .iter()
        .map(|page| f64::from(page.width()) * height / f64::from(page.height().max(1)))
        .collect();
    let width = widths.iter().sum::<f64>().max(1.0);

    let fit_scale = match fit {
        Fit::Page => (viewport_width / width).min(viewport_height / height),
        Fit::Width => viewport_width / width,
        Fit::Height => viewport_height / height,
    };
    let scale = fit_scale * f64::from(zoom.max(10)) / 100.0;
    let (content_width, content_height) = (width * scale, height * scale);
    let output_width = content_width.min(viewport_width).floor().max(1.0);
    let output_height = content_height.min(viewport_height).floor().max(1.0);
    let window_x = f64::from(pan.0.clamp(0.0, 1.0)) * (content_width - output_width).max(0.0);
    let window_y = f64::from(pan.1.clamp(0.0, 1.0)) * (content_height - output_height).max(0.0);

    let mut canvas = RgbaImage::from_pixel(
        to_pixels(output_width),
        to_pixels(output_height),
        Rgba([0, 0, 0, 255]),
    );
    let mut left = 0.0;
    for (page, page_width) in pages.iter().zip(&widths) {
        // Page rectangle in content coordinates, intersected with the window.
        let start_x = (left * scale).max(window_x);
        let end_x = ((left + page_width) * scale).min(window_x + output_width);
        let start_y = window_y;
        let end_y = content_height.min(window_y + output_height);
        let page_left = left;
        left += page_width;
        if end_x - start_x < 1.0 || end_y - start_y < 1.0 {
            continue;
        }
        // Back to source pixels of this page.
        let to_source = f64::from(page.height()) / height / scale;
        let source_x = (start_x - page_left * scale) * to_source;
        let source_y = start_y * to_source;
        let source_width = ((end_x - start_x) * to_source).max(1.0);
        let source_height = ((end_y - start_y) * to_source).max(1.0);
        let crop = page.view(
            to_pixels(source_x).min(page.width().saturating_sub(1)),
            to_pixels(source_y).min(page.height().saturating_sub(1)),
            to_pixels(source_width.ceil()).min(page.width()),
            to_pixels(source_height.ceil()).min(page.height()),
        );
        let scaled = image::imageops::resize(
            &*crop,
            to_pixels((end_x - start_x).round()).max(1),
            to_pixels((end_y - start_y).round()).max(1),
            FilterType::Triangle,
        );
        image::imageops::overlay(
            &mut canvas,
            &scaled,
            (start_x - window_x).round() as i64,
            (start_y - window_y).round() as i64,
        );
    }

    let step = |content: f64, output: f64| -> f32 {
        if content - output < 1.0 {
            0.0
        } else {
            let overflow = content - output;
            ((output * f64::from(1.0 - PAN_OVERLAP)) / overflow).min(1.0) as f32
        }
    };
    Composed {
        image: DynamicImage::ImageRgba8(canvas),
        pan_step: (
            step(content_width, output_width),
            step(content_height, output_height),
        ),
    }
}

/// Non-negative pixel count (saturating; inputs are small screen sizes).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn to_pixels(value: f64) -> u32 {
    value.max(0.0).min(f64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONT: FontSize = FontSize {
        width: 10,
        height: 20,
    };

    fn solid(width: u32, height: u32, red: u8) -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(width, height, Rgba([red, 0, 0, 255])))
    }

    #[test]
    fn test_fit_page_keeps_the_whole_page_inside_the_viewport() {
        let page = solid(600, 900, 200);
        // 40x20 cells = 400x400 px: height-limited.
        let composed = compose(&[&page], (40, 20), FONT, Fit::Page, 100, (0.0, 0.0));
        assert_eq!(composed.image.dimensions(), (266, 400));
        assert_eq!(composed.pan_step, (0.0, 0.0));
    }

    #[test]
    fn test_fit_width_overflows_vertically_and_pans() {
        let page = DynamicImage::ImageRgba8(RgbaImage::from_fn(100, 300, |_, row| {
            Rgba([if row < 150 { 10 } else { 250 }, 0, 0, 255])
        }));
        let top = compose(&[&page], (40, 10), FONT, Fit::Width, 100, (0.0, 0.0));
        assert_eq!(top.image.dimensions(), (400, 200));
        assert!(top.pan_step.0.abs() < f32::EPSILON && top.pan_step.1 > 0.0);
        let red = |image: &DynamicImage| image.get_pixel(200, 100).0[0];
        assert_eq!(red(&top.image), 10, "window at the top");
        let bottom = compose(&[&page], (40, 10), FONT, Fit::Width, 100, (0.0, 1.0));
        assert_eq!(red(&bottom.image), 250, "window at the bottom");
    }

    #[test]
    fn test_spread_places_pages_side_by_side() {
        let (left, right) = (solid(100, 150, 10), solid(100, 150, 250));
        let composed = compose(&[&left, &right], (40, 15), FONT, Fit::Page, 100, (0.0, 0.0));
        let (width, height) = composed.image.dimensions();
        assert_eq!((width, height), (400, 300));
        assert_eq!(composed.image.get_pixel(50, 150).0[0], 10);
        assert_eq!(composed.image.get_pixel(350, 150).0[0], 250);
    }

    #[test]
    fn test_zoom_crops_to_the_viewport() {
        let page = solid(400, 400, 100);
        let composed = compose(&[&page], (20, 10), FONT, Fit::Page, 300, (0.5, 0.5));
        assert_eq!(composed.image.dimensions(), (200, 200));
        assert!(composed.pan_step.0 > 0.0 && composed.pan_step.1 > 0.0);
        assert_eq!(composed.image.get_pixel(100, 100).0[0], 100);
    }

    #[test]
    fn test_landscape_page_is_shown_alone() {
        let portrait = Arc::new(solid(10, 20, 0));
        let landscape = Arc::new(solid(30, 20, 0));
        assert_eq!(shown_pages(&[(0, Arc::clone(&portrait))]), 1);
        assert_eq!(
            shown_pages(&[(1, Arc::clone(&portrait)), (2, Arc::clone(&portrait))]),
            2
        );
        assert_eq!(shown_pages(&[(1, portrait), (2, landscape)]), 1);
    }

    #[test]
    fn test_cache_evicts_least_recently_used() {
        let mut cache = PageCache::default();
        let image = Arc::new(solid(1, 1, 0));
        for page in 0..CACHE_PAGES {
            cache.insert(page, Arc::clone(&image));
        }
        assert!(cache.get(0).is_some(), "touch page 0");
        cache.insert(100, Arc::clone(&image));
        assert!(cache.contains(0), "recently used kept");
        assert!(!cache.contains(1), "oldest dropped");
        assert!(cache.get(1).is_none());
        cache.insert(100, image);
        assert_eq!(cache.pages.len(), CACHE_PAGES, "no duplicate");
    }

    #[test]
    fn test_fit_cycle_and_names() {
        assert_eq!(Fit::Page.next().next().next(), Fit::Page);
        assert_eq!(Fit::Width.name(), "fit width");
        assert_eq!(Fit::default(), Fit::Page);
    }
}
