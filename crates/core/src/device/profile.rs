//! Device profiles: screen, colour, supported formats and target folder,
//! from built-in presets or `[devices.<name>]` tables in the configuration.

use std::path::PathBuf;

use toml_span::value::Table;

use crate::{BookFormat, Result, config::Reader, config::expand_home};

/// Preset names, in detection order (Kindle before PocketBook: both have a
/// `system` folder).
pub const PRESETS: [&str; 5] = ["kobo", "kindle", "pocketbook", "boox", "generic"];

/// Encoding of optimised comic pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum ImageFormat {
    /// Lossy, small for scans and photos.
    Jpeg,
    /// Lossless; with `grey_levels` the palette is reduced first, which
    /// suits line art on e-ink.
    Png,
}

impl ImageFormat {
    /// File extension.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "jpeg" | "jpg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            _ => None,
        }
    }
}

/// What a reader accepts and how books are prepared for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DeviceProfile {
    /// Profile name (preset name or configuration table name).
    pub name: String,
    /// Screen width in pixels (portrait).
    pub width: u32,
    /// Screen height in pixels (portrait).
    pub height: u32,
    /// Colour screen; otherwise images are turned to greyscale.
    pub colour: bool,
    /// Formats the reader opens; comics in other archive formats are
    /// rebuilt as CBZ when CBZ is supported.
    pub formats: Vec<BookFormat>,
    /// Folder for books, relative to the device root (empty: the root).
    pub folder: String,
    /// Paths (relative to a mount point) that must all exist for the device
    /// to be recognised; empty: never detected, only used with `path`.
    pub markers: Vec<String>,
    /// Fixed mount point, for readers without markers.
    pub path: Option<PathBuf>,
    /// Encoding of optimised comic pages (EPUB images keep their format).
    pub image_format: ImageFormat,
    /// JPEG quality, 1–100.
    pub jpeg_quality: u8,
    /// Grey levels of PNG images on greyscale screens (0: no reduction).
    pub grey_levels: u8,
}

impl DeviceProfile {
    /// A built-in preset by name.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{BookFormat, DeviceProfile};
    ///
    /// let kobo = DeviceProfile::preset("kobo").unwrap();
    /// assert!(kobo.supports(BookFormat::Epub) && !kobo.colour);
    /// assert!(DeviceProfile::preset("tablet").is_none());
    /// ```
    #[must_use]
    pub fn preset(name: &str) -> Option<Self> {
        let base = Self::generic(name);
        let comics = vec![BookFormat::Epub, BookFormat::Cbz, BookFormat::Cbr];
        Some(match name {
            "kobo" => Self {
                formats: comics,
                folder: "Books".into(),
                markers: vec![".kobo".into()],
                ..base
            },
            // Kindles open neither EPUB nor CBZ over USB (KOReader does:
            // set `formats` in the configuration).
            "kindle" => Self {
                width: 1236,
                height: 1648,
                formats: Vec::new(),
                folder: "documents".into(),
                markers: vec!["documents".into(), "system".into()],
                ..base
            },
            "pocketbook" => Self {
                formats: comics,
                folder: "Books".into(),
                markers: vec!["system/config".into()],
                ..base
            },
            "boox" => Self {
                width: 1404,
                height: 1872,
                formats: vec![
                    BookFormat::Epub,
                    BookFormat::Cbz,
                    BookFormat::Cbr,
                    BookFormat::Cb7,
                ],
                folder: "Books".into(),
                ..base
            },
            "generic" => base,
            _ => return None,
        })
    }

    /// All built-in presets.
    #[must_use]
    pub fn presets() -> Vec<Self> {
        PRESETS
            .iter()
            .filter_map(|name| Self::preset(name))
            .collect()
    }

    /// Whether the reader opens `format`.
    #[must_use]
    pub fn supports(&self, format: BookFormat) -> bool {
        self.formats.contains(&format)
    }
}

/// Parses the `[devices]` table: one sub-table per profile.
pub(crate) fn parse_devices(
    reader: &Reader<'_>,
    devices: &Table<'_>,
) -> Result<Vec<DeviceProfile>> {
    const KEYS: [&str; 11] = [
        "preset",
        "width",
        "height",
        "colour",
        "formats",
        "folder",
        "markers",
        "path",
        "image_format",
        "jpeg_quality",
        "grey_levels",
    ];
    // The table is sorted by name; keep the order of the file (it is the
    // detection priority).
    let mut keys: Vec<_> = devices.keys().collect();
    keys.sort_by_key(|key| key.span.start);
    let mut profiles = Vec::new();
    for key in keys {
        let name = key.name.as_ref();
        let prefix = format!("devices.{name}.");
        let Some(table) = reader.table(devices, name)? else {
            continue;
        };
        reader.only_keys(table, &prefix, &KEYS)?;
        let mut profile = match reader.string(table, "preset")? {
            Some((preset, span)) => DeviceProfile::preset(preset).ok_or_else(|| {
                reader.error(
                    span,
                    &format!(
                        "{prefix}preset: \"{preset}\" is not one of {}",
                        PRESETS.join(", ")
                    ),
                )
            })?,
            None => DeviceProfile::preset(name).unwrap_or_else(|| DeviceProfile::generic(name)),
        };
        profile.name = name.to_owned();
        if let Some(width) = reader.integer::<u32>(table, "width", 100)? {
            profile.width = width;
        }
        if let Some(height) = reader.integer::<u32>(table, "height", 100)? {
            profile.height = height;
        }
        if let Some(colour) = reader.boolean(table, "colour")? {
            profile.colour = colour;
        }
        if let Some(formats) = reader.strings(table, "formats")? {
            profile.formats = formats
                .iter()
                .map(|format| {
                    BookFormat::from_extension(format).ok_or_else(|| {
                        let span = table
                            .get("formats")
                            .map(|value| value.span)
                            .unwrap_or_default();
                        reader.error(
                            span,
                            &format!("{prefix}formats: unknown format \"{format}\""),
                        )
                    })
                })
                .collect::<Result<_>>()?;
        }
        if let Some((folder, _)) = reader.string(table, "folder")? {
            profile.folder = folder.trim_matches(['/', '\\']).to_owned();
        }
        if let Some(markers) = reader.strings(table, "markers")? {
            profile.markers = markers;
        }
        if let Some((path, _)) = reader.string(table, "path")? {
            profile.path = Some(expand_home(path));
        }
        if let Some((format, span)) = reader.string(table, "image_format")? {
            profile.image_format = ImageFormat::parse(format).ok_or_else(|| {
                reader.error(
                    span,
                    &format!("{prefix}image_format: \"{format}\" is not \"jpeg\" or \"png\""),
                )
            })?;
        }
        if let Some(quality) = reader.integer::<u8>(table, "jpeg_quality", 1)? {
            profile.jpeg_quality = quality.min(100);
        }
        if let Some(levels) = reader.integer::<u8>(table, "grey_levels", 0)? {
            profile.grey_levels = levels;
        }
        profiles.push(profile);
    }
    Ok(profiles)
}

impl DeviceProfile {
    /// The `generic` preset under another name: 1072×1448 greyscale, EPUB and
    /// CBZ, books at the root, no markers.
    pub(crate) fn generic(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            width: 1072,
            height: 1448,
            colour: false,
            formats: vec![BookFormat::Epub, BookFormat::Cbz],
            folder: String::new(),
            markers: Vec::new(),
            path: None,
            image_format: ImageFormat::Jpeg,
            jpeg_quality: 80,
            grey_levels: 16,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_presets_exist_and_have_markers_where_detectable() {
        let presets = DeviceProfile::presets();
        assert_eq!(presets.len(), PRESETS.len());
        let kobo = &presets[0];
        assert_eq!(
            (kobo.markers.as_slice(), kobo.folder.as_str()),
            (&[".kobo".to_owned()][..], "Books")
        );
        assert!(kobo.supports(BookFormat::Cbr) && !kobo.supports(BookFormat::Cb7));
        let kindle = DeviceProfile::preset("kindle").unwrap();
        assert!(kindle.formats.is_empty());
        assert!(DeviceProfile::preset("boox").unwrap().markers.is_empty());
        assert_eq!(
            DeviceProfile::preset("generic").unwrap(),
            DeviceProfile::generic("generic")
        );
    }

    fn config_error(content: &str) -> String {
        match crate::Config::parse(content) {
            Err(crate::Error::Config(message)) => message,
            other => panic!("expected a config error, got {other:?}"),
        }
    }

    #[test]
    fn test_devices_config_overrides_presets() {
        let config = crate::Config::parse(
            r#"
            [devices.kobo]
            jpeg_quality = 250
            [devices.tablet]
            preset = "boox"
            colour = true
            width = 1600
            height = 2560
            formats = ["epub", "cb7"]
            folder = "/Books/"
            markers = ["tablet.txt"]
            path = "~/tablet"
            image_format = "png"
            grey_levels = 4
            [devices.stick]
            "#,
        )
        .unwrap();
        let [kobo, tablet, stick] = config.devices.as_slice() else {
            panic!("three profiles expected, got {:?}", config.devices);
        };
        let mut expected = DeviceProfile::preset("kobo").unwrap();
        expected.jpeg_quality = 100;
        assert_eq!(
            kobo, &expected,
            "named after a preset: it starts from it; quality capped"
        );
        assert_eq!(tablet.name, "tablet");
        assert!(tablet.colour);
        assert_eq!((tablet.width, tablet.height), (1600, 2560));
        assert_eq!(tablet.formats, [BookFormat::Epub, BookFormat::Cb7]);
        assert_eq!(tablet.folder, "Books");
        assert_eq!(tablet.markers, ["tablet.txt"]);
        if let Some(home) = std::env::home_dir() {
            assert_eq!(tablet.path, Some(home.join("tablet")));
        }
        assert_eq!(
            (tablet.image_format, tablet.grey_levels),
            (ImageFormat::Png, 4)
        );
        assert_eq!(stick, &DeviceProfile::generic("stick"));
    }

    #[test]
    fn test_devices_config_errors_name_the_key() {
        assert!(
            config_error("[devices.a]\npreset = \"nook\"")
                .contains("devices.a.preset: \"nook\" is not one of kobo")
        );
        assert!(
            config_error("[devices.a]\nformats = [\"pdf\"]")
                .contains("devices.a.formats: unknown format \"pdf\"")
        );
        assert!(
            config_error("[devices.a]\nformats = \"epub\"")
                .contains("`formats` must be a list of strings")
        );
        assert!(
            config_error("[devices.a]\nmarkers = [1]")
                .contains("`markers` must be a list of strings")
        );
        assert!(
            config_error("[devices.a]\nimage_format = \"gif\"").contains("not \"jpeg\" or \"png\"")
        );
        assert!(config_error("[devices.a]\nwidth = 10").contains("at least 100"));
        assert!(config_error("[devices.a]\njpeg_quality = 0").contains("at least 1"));
        assert!(config_error("[devices.a]\nsize = 1").contains("unknown key `devices.a.size`"));
        assert!(config_error("[devices]\na = 1").contains("`a` must be a table"));
    }

    #[test]
    fn test_image_format_names() {
        assert_eq!(ImageFormat::parse("JPG"), Some(ImageFormat::Jpeg));
        assert_eq!(ImageFormat::parse("png"), Some(ImageFormat::Png));
        assert_eq!(ImageFormat::parse("gif"), None);
        assert_eq!(ImageFormat::Png.extension(), "png");
    }
}
