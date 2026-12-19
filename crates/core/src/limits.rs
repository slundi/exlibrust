//! Resource limits applied when reading untrusted book files.

/// Bounds enforced while reading archives, so a hostile file (zip bomb,
/// millions of entries) fails fast instead of exhausting memory.
///
/// Sizes are checked against the sizes declared in the archive *and* while
/// decompressing (where the backend allows it), so a lying header does not
/// get around them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum number of entries in an archive.
    pub max_entries: u64,
    /// Maximum uncompressed size of a single entry (page, image…), in bytes.
    pub max_entry_size: u64,
    /// Maximum size of a metadata file (`ComicInfo.xml`), in bytes.
    pub max_metadata_size: u64,
}

impl Limits {
    /// Default: 10 000 entries, 256 MiB per entry, 1 MiB per metadata file.
    pub const DEFAULT: Self = Self {
        max_entries: 10_000,
        max_entry_size: 256 * 1024 * 1024,
        max_metadata_size: 1024 * 1024,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_matches_const() {
        assert_eq!(Limits::default(), Limits::DEFAULT);
        const { assert!(Limits::DEFAULT.max_metadata_size < Limits::DEFAULT.max_entry_size) };
    }
}
