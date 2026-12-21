//! On-disk cache of provider answers: one file per request, named by a hash
//! of the request (so API keys in URLs never reach the disk), in a folder per
//! provider.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::Result;

/// Format marker and version at the start of every entry.
const MAGIC: &[u8; 8] = b"exlrc\0\0\x01";
/// Marker, storage time (seconds since the epoch, little endian), status.
const HEADER: usize = MAGIC.len() + 8 + 2;
/// Suffix of files being written.
const PARTIAL: &str = "partial";
/// A partial file older than this belongs to a writer that died.
const ABANDONED: Duration = Duration::from_secs(3600);

/// Distinguishes the partial files of concurrent writers.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// A cached answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedResponse {
    /// When the answer was received.
    pub stored: SystemTime,
    /// Its HTTP status (always a success).
    pub status: u16,
    /// Its body.
    pub body: Vec<u8>,
}

impl CachedResponse {
    /// Time since the answer was received; a storage time in the future (the
    /// clock went back) counts as infinitely old, so the entry is refreshed.
    #[must_use]
    pub fn age(&self) -> Duration {
        SystemTime::now()
            .duration_since(self.stored)
            .unwrap_or(Duration::MAX)
    }
}

/// Answers of the online providers kept on disk, so repeated lookups stay
/// within the providers' quotas and work offline.
///
/// Reading never fails: a missing, unreadable or corrupt entry is a miss.
///
/// # Examples
///
/// ```
/// use exlibrust_core::http::ResponseCache;
///
/// let folder = std::env::temp_dir().join(format!("exlibrust-doc-cache-{}", std::process::id()));
/// let cache = ResponseCache::new(&folder);
/// cache.put("openlibrary", 42, 200, b"{}")?;
/// let entry = cache.get("openlibrary", 42, 1 << 20).expect("just stored");
/// assert_eq!(entry.body, b"{}");
/// # std::fs::remove_dir_all(&folder)?;
/// # Ok::<(), exlibrust_core::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseCache {
    root: PathBuf,
}

impl ResponseCache {
    /// A cache in `root` (created on the first write).
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The cache folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The entry for `key` of `service`, unless it is missing, corrupt or
    /// larger than `max_body` bytes.
    #[must_use]
    pub fn get(&self, service: &str, key: u128, max_body: u64) -> Option<CachedResponse> {
        let path = self.path(service, key);
        match read_entry(&path, max_body) {
            Ok(entry) => entry,
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                log::debug!("cache entry {} unusable: {error}", path.display());
                None
            }
        }
    }

    /// Stores an answer, replacing any previous one.
    ///
    /// # Errors
    ///
    /// I/O errors (full disk, read-only folder…).
    pub fn put(&self, service: &str, key: u128, status: u16, body: &[u8]) -> Result<()> {
        let path = self.path(service, key);
        let Some(folder) = path.parent() else {
            return Ok(());
        };
        fs::create_dir_all(folder)?;
        let stored = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let mut content = Vec::with_capacity(HEADER + body.len());
        content.extend_from_slice(MAGIC);
        content.extend_from_slice(&stored.to_le_bytes());
        content.extend_from_slice(&status.to_le_bytes());
        content.extend_from_slice(body);
        let partial = folder.join(format!(
            "{key:032x}.{}-{}.{PARTIAL}",
            std::process::id(),
            WRITES.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&partial, content)?;
        if let Err(error) = fs::rename(&partial, &path) {
            remove_quietly(&partial);
            return Err(error.into());
        }
        Ok(())
    }

    /// Deletes the entries stored more than `max_age` ago, the corrupt ones
    /// and the leftovers of interrupted writes. Returns how many files were
    /// deleted.
    ///
    /// # Errors
    ///
    /// I/O errors listing the folders; a file that cannot be deleted is
    /// skipped.
    pub fn prune(&self, max_age: Duration) -> Result<usize> {
        let services = match fs::read_dir(&self.root) {
            Ok(services) => services,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        let mut removed = 0;
        for service in services {
            let service = service?;
            if !service.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(service.path())? {
                let path = entry?.path();
                if is_expired(&path, max_age) && fs::remove_file(&path).is_ok() {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    /// `<root>/<service>/<key as 32 hex digits>`.
    fn path(&self, service: &str, key: u128) -> PathBuf {
        self.root
            .join(folder_name(service))
            .join(format!("{key:032x}"))
    }
}

/// A provider name usable as a folder name on every platform.
fn folder_name(service: &str) -> String {
    let name: String = service
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "_".to_owned()
    } else {
        name
    }
}

/// Reads an entry; `Ok(None)` when it is corrupt or too large.
fn read_entry(path: &Path, max_body: u64) -> io::Result<Option<CachedResponse>> {
    let mut file = fs::File::open(path)?;
    let length = file.metadata()?.len();
    if length < HEADER as u64 || length - HEADER as u64 > max_body {
        return Ok(None);
    }
    let mut content = Vec::new();
    file.read_to_end(&mut content)?;
    let Some((stored, status)) = header(&content) else {
        return Ok(None);
    };
    Ok(Some(CachedResponse {
        stored,
        status,
        body: content.split_off(HEADER),
    }))
}

/// Storage time and status, when `content` starts with a valid header.
fn header(content: &[u8]) -> Option<(SystemTime, u16)> {
    let rest = content.strip_prefix(MAGIC)?;
    let seconds = u64::from_le_bytes(rest.get(..8)?.try_into().ok()?);
    let status = u16::from_le_bytes(rest.get(8..10)?.try_into().ok()?);
    let stored = UNIX_EPOCH.checked_add(Duration::from_secs(seconds))?;
    Some((stored, status))
}

/// Whether [`ResponseCache::prune`] deletes `path`.
fn is_expired(path: &Path, max_age: Duration) -> bool {
    let is_partial = path
        .extension()
        .is_some_and(|extension| extension == PARTIAL);
    if is_partial {
        return fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > ABANDONED));
    }
    let mut start = [0; HEADER];
    let read = fs::File::open(path).and_then(|mut file| file.read_exact(&mut start));
    match read.ok().and_then(|()| header(&start)) {
        Some((stored, _)) => SystemTime::now()
            .duration_since(stored)
            .is_ok_and(|age| age > max_age),
        None => true,
    }
}

fn remove_quietly(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        log::debug!("cannot remove {}: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("exlibrust-cache-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        folder
    }

    /// Rewrites the storage time of an entry.
    fn age_entry(cache: &ResponseCache, service: &str, key: u128, age: Duration) {
        let path = cache.path(service, key);
        let mut content = fs::read(&path).unwrap();
        let stored = SystemTime::now()
            .checked_sub(age)
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        content[MAGIC.len()..MAGIC.len() + 8].copy_from_slice(&stored.to_le_bytes());
        fs::write(path, content).unwrap();
    }

    #[test]
    fn test_put_then_get_returns_the_answer() {
        let root = folder("roundtrip");
        let cache = ResponseCache::new(&root);
        assert_eq!(cache.root(), root);
        assert_eq!(cache.get("anilist", 7, 100), None);

        cache.put("anilist", 7, 203, b"{\"data\":1}").unwrap();
        let entry = cache.get("anilist", 7, 100).unwrap();
        assert_eq!(entry.status, 203);
        assert_eq!(entry.body, b"{\"data\":1}");
        assert!(entry.age() < Duration::from_secs(60));
        // Another key, another provider: misses.
        assert_eq!(cache.get("anilist", 8, 100), None);
        assert_eq!(cache.get("jikan", 7, 100), None);

        cache.put("anilist", 7, 200, b"new").unwrap();
        assert_eq!(cache.get("anilist", 7, 100).unwrap().body, b"new");
        // No partial file is left behind.
        assert_eq!(fs::read_dir(root.join("anilist")).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn test_corrupt_or_oversized_entries_are_misses() {
        let root = folder("corrupt");
        let cache = ResponseCache::new(&root);
        cache.put("mangadex", 1, 200, b"0123456789").unwrap();
        assert_eq!(cache.get("mangadex", 1, 9), None, "larger than the limit");
        assert!(cache.get("mangadex", 1, 10).is_some());

        fs::write(cache.path("mangadex", 2), b"not a cache entry, but long").unwrap();
        assert_eq!(cache.get("mangadex", 2, 100), None);
        fs::write(cache.path("mangadex", 3), b"short").unwrap();
        assert_eq!(cache.get("mangadex", 3, 100), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn test_entries_from_the_future_are_infinitely_old() {
        let entry = CachedResponse {
            stored: SystemTime::now() + Duration::from_secs(3600),
            status: 200,
            body: Vec::new(),
        };
        assert_eq!(entry.age(), Duration::MAX);
    }

    #[test]
    fn test_prune_removes_old_corrupt_and_abandoned_files() {
        let root = folder("prune");
        let cache = ResponseCache::new(&root);
        assert_eq!(cache.prune(Duration::ZERO).unwrap(), 0, "no folder yet");

        cache.put("openlibrary", 1, 200, b"fresh").unwrap();
        cache.put("openlibrary", 2, 200, b"old").unwrap();
        age_entry(&cache, "openlibrary", 2, Duration::from_secs(40 * 86_400));
        fs::write(cache.path("openlibrary", 3), b"garbage").unwrap();
        // A write in progress is kept, a file outside a provider folder too.
        let partial = root.join("openlibrary").join(format!("4.1-1.{PARTIAL}"));
        fs::write(&partial, b"").unwrap();
        fs::write(root.join("stray"), b"").unwrap();

        let removed = cache.prune(Duration::from_secs(30 * 86_400)).unwrap();
        assert_eq!(removed, 2);
        assert!(cache.get("openlibrary", 1, 100).is_some());
        assert!(cache.get("openlibrary", 2, 100).is_none());
        assert!(partial.exists());
        assert!(!is_expired(
            &root.join("openlibrary/missing.partial"),
            Duration::ZERO
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn test_service_names_become_safe_folder_names() {
        assert_eq!(folder_name("google-books"), "google-books");
        assert_eq!(folder_name("../comic vine"), "___comic_vine");
        assert_eq!(folder_name(""), "_");
    }

    #[test]
    fn test_put_into_an_unwritable_place_fails() {
        let root = folder("unwritable");
        fs::write(&root, b"a file, not a folder").unwrap();
        let cache = ResponseCache::new(&root);
        assert!(cache.put("jikan", 1, 200, b"").is_err());
        assert_eq!(cache.get("jikan", 1, 100), None);
        fs::remove_file(root).unwrap();
    }
}
