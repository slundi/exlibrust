//! Which images of an EPUB are sent: all, the cover only, or a hand-picked
//! set from the book's image list.

use std::collections::BTreeSet;

/// An image of an EPUB, as listed to choose which ones to send.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookImage {
    /// Entry name in the EPUB; identifies the image in [`ImageChoice::Only`].
    pub name: String,
    /// Media type from the manifest (`image/png`…).
    pub media_type: String,
    /// Size in the book, in bytes.
    pub size: u64,
    /// It is the declared cover.
    pub cover: bool,
}

/// Which images of an EPUB go to the device. Comic pages are always sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum ImageChoice {
    /// Every image.
    #[default]
    All,
    /// The cover only.
    CoverOnly,
    /// These images only, by entry name ([`BookImage::name`]); the others
    /// are removed, the cover too when it is not listed.
    Only(BTreeSet<String>),
}

impl ImageChoice {
    /// The choice keeping `kept` among `images`, in its simplest form:
    /// [`All`](Self::All) when every image is kept (or the book has none),
    /// [`CoverOnly`](Self::CoverOnly) when only the cover is. Names that are
    /// not among `images` are ignored.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::collections::BTreeSet;
    ///
    /// use exlibrust_core::device::{BookImage, ImageChoice};
    ///
    /// let image = |name: &str, cover| BookImage {
    ///     name: name.to_owned(),
    ///     media_type: "image/png".to_owned(),
    ///     size: 10,
    ///     cover,
    /// };
    /// let images = [image("cover.png", true), image("map.png", false)];
    /// let kept = BTreeSet::from(["cover.png".to_owned()]);
    /// assert_eq!(ImageChoice::from_kept(&images, &kept), ImageChoice::CoverOnly);
    /// ```
    #[must_use]
    pub fn from_kept(images: &[BookImage], kept: &BTreeSet<String>) -> Self {
        let kept: BTreeSet<String> = images
            .iter()
            .filter(|image| kept.contains(&image.name))
            .map(|image| image.name.clone())
            .collect();
        if kept.len() == images.len() {
            Self::All
        } else if kept.len() == 1
            && images
                .iter()
                .any(|image| image.cover && kept.contains(&image.name))
        {
            Self::CoverOnly
        } else {
            Self::Only(kept)
        }
    }

    /// Whether `image` is sent.
    #[must_use]
    pub fn keeps(&self, image: &BookImage) -> bool {
        self.keeps_name(&image.name, image.cover)
    }

    /// Whether the image named `name` (the cover when `cover`) is sent.
    pub(crate) fn keeps_name(&self, name: &str, cover: bool) -> bool {
        match self {
            Self::All => true,
            Self::CoverOnly => cover,
            Self::Only(kept) => kept.contains(name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(name: &str, cover: bool) -> BookImage {
        BookImage {
            name: name.to_owned(),
            media_type: "image/jpeg".to_owned(),
            size: 1,
            cover,
        }
    }

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn test_from_kept_simplifies_all_and_cover_only() {
        let images = [
            image("c.jpg", true),
            image("a.jpg", false),
            image("b.jpg", false),
        ];
        assert_eq!(
            ImageChoice::from_kept(&images, &names(&["a.jpg", "b.jpg", "c.jpg", "zz"])),
            ImageChoice::All
        );
        assert_eq!(
            ImageChoice::from_kept(&images, &names(&["c.jpg", "zz"])),
            ImageChoice::CoverOnly
        );
        assert_eq!(
            ImageChoice::from_kept(&images, &names(&["a.jpg"])),
            ImageChoice::Only(names(&["a.jpg"]))
        );
        assert_eq!(
            ImageChoice::from_kept(&images, &BTreeSet::new()),
            ImageChoice::Only(BTreeSet::new())
        );
        assert_eq!(
            ImageChoice::from_kept(&[], &BTreeSet::new()),
            ImageChoice::All,
            "nothing to remove"
        );
        let coverless = [image("a.jpg", false), image("b.jpg", false)];
        assert_eq!(
            ImageChoice::from_kept(&coverless, &names(&["a.jpg"])),
            ImageChoice::Only(names(&["a.jpg"]))
        );
    }

    #[test]
    fn test_keeps_follows_the_choice() {
        let cover = image("c.jpg", true);
        let plate = image("p.jpg", false);
        assert!(ImageChoice::All.keeps(&cover) && ImageChoice::All.keeps(&plate));
        assert!(ImageChoice::CoverOnly.keeps(&cover) && !ImageChoice::CoverOnly.keeps(&plate));
        let only = ImageChoice::Only(names(&["p.jpg"]));
        assert!(!only.keeps(&cover) && only.keeps(&plate));
        assert_eq!(ImageChoice::default(), ImageChoice::All);
    }
}
