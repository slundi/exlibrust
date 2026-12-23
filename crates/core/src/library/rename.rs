//! Renaming book files after the library's [`Pattern`]: a plan (dry run)
//! that resolves collisions with numbered suffixes, then moves recorded in
//! the catalogue and undone if anything fails.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{
    BookId, Library, Pattern,
    files::{Move, commit_or_undo, prune, undo_moves},
    path_str, schema,
    store::read_book,
};
use crate::{BookFormat, Error, Result};

/// Key of the pattern in the library's `settings` table.
pub(crate) const PATTERN_KEY: &str = "pattern";

/// One file moved (or to be moved) by a rename. Paths are absolute.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FileRename {
    /// Book the file belongs to.
    pub book: BookId,
    /// Current path.
    pub from: PathBuf,
    /// New path.
    pub to: PathBuf,
}

/// Which files [`Library::plan_renames`] and [`Library::rename_files`] move.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenameOptions {
    /// Folder under which referenced files (those outside the library
    /// folder) are laid out after the pattern. `None`, the default, leaves
    /// them where they are. Copies owned by the library are always renamed.
    pub referenced_root: Option<PathBuf>,
}

/// A planned move and the catalogue row it updates.
pub(crate) struct Planned {
    file_id: i64,
    /// New value of `files.path` (relative for library copies).
    stored: String,
    pub(crate) rename: FileRename,
}

impl Library {
    /// The pattern naming book files (see [`Library::set_pattern`]).
    #[must_use]
    pub fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    /// Sets the pattern naming book files, usually from the configuration
    /// (`[library] pattern`). The library remembers it, so other connections
    /// (a background import) use it too. Nothing is renamed now: copies move
    /// at their next metadata edit, or with [`Library::rename_files`].
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn set_pattern(&mut self, pattern: Pattern) -> Result<()> {
        if pattern != self.pattern {
            schema::set_setting(&self.connection, PATTERN_KEY, pattern.as_str())?;
            self.pattern = pattern;
        }
        Ok(())
    }

    /// Dry run of [`Library::rename_files`]: the moves it would make, in
    /// order. Files already named after the pattern are not listed.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{BookQuery, Library, RenameOptions};
    ///
    /// let library = Library::open("/srv/books".as_ref())?;
    /// let ids: Vec<_> = library.books(&BookQuery::default())?.iter().map(|book| book.id).collect();
    /// for rename in library.plan_renames(&ids, &RenameOptions::default())? {
    ///     println!("{} → {}", rename.from.display(), rename.to.display());
    /// }
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], [`Error::InvalidPath`], I/O or database
    /// errors.
    pub fn plan_renames(
        &self,
        books: &[BookId],
        options: &RenameOptions,
    ) -> Result<Vec<FileRename>> {
        let referenced_root = absolute_root(options)?;
        let planned = plan(
            &self.connection,
            &self.root,
            &self.pattern,
            books,
            referenced_root.as_deref(),
        )?;
        Ok(planned.into_iter().map(|item| item.rename).collect())
    }

    /// Renames the files of `books` after the [pattern](Library::pattern)
    /// and returns the moves made.
    ///
    /// A path held by another file of the library, or by any file on disk,
    /// is never taken: a numbered suffix is added instead (`Dune (2).epub`).
    /// Books without a title keep their names. Folders left empty are
    /// removed (inside the library folder or `referenced_root` only). If a
    /// move or the catalogue update fails, every file is moved back.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], [`Error::InvalidPath`], I/O or database
    /// errors; nothing is changed then.
    pub fn rename_files(
        &mut self,
        books: &[BookId],
        options: &RenameOptions,
    ) -> Result<Vec<FileRename>> {
        let referenced_root = absolute_root(options)?;
        let mut roots = vec![self.root.as_path()];
        roots.extend(referenced_root.as_deref());
        let transaction = self.connection.transaction()?;
        let planned = plan(
            &transaction,
            &self.root,
            &self.pattern,
            books,
            referenced_root.as_deref(),
        )?;
        let moves = apply(&transaction, &roots, &planned)?;
        commit_or_undo(transaction, &roots, &moves)?;
        log::info!("renamed {} files", moves.len());
        Ok(planned.into_iter().map(|item| item.rename).collect())
    }
}

/// Reads the stored pattern; an unreadable one falls back to the default.
pub(crate) fn stored_pattern(connection: &Connection) -> Result<Pattern> {
    let Some(source) = schema::setting(connection, PATTERN_KEY)? else {
        return Ok(Pattern::default());
    };
    Ok(Pattern::parse(&source).unwrap_or_else(|error| {
        log::warn!("ignoring the stored rename pattern {source:?}: {error}");
        Pattern::default()
    }))
}

fn absolute_root(options: &RenameOptions) -> Result<Option<PathBuf>> {
    Ok(options
        .referenced_root
        .as_deref()
        .map(std::path::absolute)
        .transpose()?)
}

/// Moves needed to name the files of `books` after `pattern`, in book then
/// file order.
pub(crate) fn plan(
    connection: &Connection,
    root: &Path,
    pattern: &Pattern,
    books: &[BookId],
    referenced_root: Option<&Path>,
) -> Result<Vec<Planned>> {
    let held: HashSet<PathBuf> = connection
        .prepare("SELECT path FROM files")?
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|stored| stored.map(|stored| root.join(stored)))
        .collect::<rusqlite::Result<_>>()?;
    let mut ids = books.to_vec();
    ids.sort_unstable();
    ids.dedup();

    let mut claimed = HashSet::new();
    let mut planned = Vec::new();
    for id in ids {
        let book = read_book(connection, root, id)?;
        if book.metadata.title.is_none() {
            continue;
        }
        let files: Vec<(i64, String, String)> = connection
            .prepare_cached("SELECT id, path, format FROM files WHERE book_id = ?1 ORDER BY id")?
            .query_map([id.0], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (file_id, stored, format) in files {
            let Some(format) = BookFormat::from_extension(&format) else {
                continue;
            };
            let managed = Path::new(&stored).is_relative();
            let base = match (managed, referenced_root) {
                (true, _) => root,
                (false, Some(folder)) => folder,
                (false, None) => continue,
            };
            let current = root.join(&stored);
            let wanted = base.join(pattern.render(&book.metadata, format));
            let target = free_path(&wanted, Some(&current), &claimed, |path| {
                Ok(held.contains(path))
            })?;
            claimed.insert(case_key(&target));
            if target == current {
                continue;
            }
            let stored = if managed {
                let relative = target
                    .strip_prefix(root)
                    .map_err(|_| Error::InvalidPath(target.clone()))?;
                path_str(relative)?.to_owned()
            } else {
                path_str(&target)?.to_owned()
            };
            planned.push(Planned {
                file_id,
                stored,
                rename: FileRename {
                    book: id,
                    from: current,
                    to: target,
                },
            });
        }
    }
    Ok(planned)
}

/// Moves the files and updates their rows. On failure, moves already made
/// are undone and the error returned (the caller drops the transaction).
pub(crate) fn apply(
    transaction: &Transaction<'_>,
    roots: &[&Path],
    planned: &[Planned],
) -> Result<Vec<Move>> {
    let mut moves = Vec::new();
    for item in planned {
        let (from, to) = (&item.rename.from, &item.rename.to);
        let result = (|| -> Result<()> {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            // `rename` replaces an existing file on Unix: never lose one that
            // appeared since the plan was made.
            if exists(to) && case_key(to) != case_key(from) {
                return Err(Error::Io(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} already exists", to.display()),
                )));
            }
            fs::rename(from, to)?;
            transaction.execute(
                "UPDATE files SET path = ?1 WHERE id = ?2",
                params![item.stored, item.file_id],
            )?;
            Ok(())
        })();
        if let Err(error) = result {
            // The rename itself may have succeeded before the update failed.
            let mut undo = moves;
            if !exists(from) && exists(to) {
                undo.push((from.clone(), to.clone()));
            } else {
                prune(roots, to);
            }
            undo_moves(roots, &undo);
            return Err(error);
        }
        moves.push((from.clone(), to.clone()));
    }
    Ok(moves)
}

/// Path of a library copy for a new book: the pattern's path, with a
/// numbered suffix if a catalogued or existing file holds it.
pub(crate) fn import_target(
    connection: &Connection,
    root: &Path,
    wanted: &Path,
) -> Result<PathBuf> {
    let target = free_path(&root.join(wanted), None, &HashSet::new(), |path| {
        let relative = path
            .strip_prefix(root)
            .map_err(|_| Error::InvalidPath(path.to_path_buf()))?;
        Ok(connection
            .query_row(
                "SELECT 1 FROM files WHERE path = ?1",
                [path_str(relative)?],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    })?;
    target
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .map_err(|_| Error::InvalidPath(target.clone()))
}

/// First of `wanted`, `wanted (2)`, `wanted (3)`… that is not claimed by
/// this run (case ignored, for case-insensitive file systems), and is
/// either the file's own `current` path or neither held by a catalogued
/// file nor present on disk.
fn free_path(
    wanted: &Path,
    current: Option<&Path>,
    claimed: &HashSet<String>,
    is_held: impl Fn(&Path) -> Result<bool>,
) -> Result<PathBuf> {
    let own = current.map(case_key);
    let mut number = 1_u32;
    loop {
        let candidate = numbered(wanted, number);
        number += 1;
        let key = case_key(&candidate);
        if claimed.contains(&key) {
            continue;
        }
        if own.as_ref() == Some(&key) {
            return Ok(candidate);
        }
        if !is_held(&candidate)? && !exists(&candidate) {
            return Ok(candidate);
        }
    }
}

/// `path` with ` (<number>)` before its extension; unchanged for 1.
fn numbered(path: &Path, number: u32) -> PathBuf {
    if number == 1 {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    let name = match path.extension() {
        Some(extension) => format!("{stem} ({number}).{}", extension.to_string_lossy()),
        None => format!("{stem} ({number})"),
    };
    path.with_file_name(name)
}

fn case_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Exists on disk, a dangling symlink included.
fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_numbered_inserts_the_number_before_the_extension() {
        let path = Path::new("a/Dune.epub");
        assert_eq!(numbered(path, 1), PathBuf::from("a/Dune.epub"));
        assert_eq!(numbered(path, 3), PathBuf::from("a/Dune (3).epub"));
        assert_eq!(
            numbered(Path::new("a/Dune"), 2),
            PathBuf::from("a/Dune (2)")
        );
    }

    #[test]
    fn test_free_path_skips_claimed_and_held_paths() {
        let claimed = HashSet::from([case_key(Path::new("/none/dune.epub"))]);
        let held = |path: &Path| Ok(path == Path::new("/none/Dune (2).epub"));
        assert_eq!(
            free_path(Path::new("/none/Dune.epub"), None, &claimed, held).unwrap(),
            PathBuf::from("/none/Dune (3).epub")
        );
    }

    #[test]
    fn test_free_path_keeps_the_own_path_even_if_held() {
        let own = Path::new("/none/Dune (2).epub");
        let held = |_: &Path| Ok(true);
        let claimed = HashSet::from([case_key(Path::new("/none/Dune.epub"))]);
        assert_eq!(
            free_path(Path::new("/none/Dune.epub"), Some(own), &claimed, held).unwrap(),
            own
        );
        let case_only = Path::new("/none/dune.EPUB");
        assert_eq!(
            free_path(
                Path::new("/none/Dune.epub"),
                Some(case_only),
                &HashSet::new(),
                held
            )
            .unwrap(),
            PathBuf::from("/none/Dune.epub"),
            "a change of case only is not a collision"
        );
    }

    #[test]
    fn test_free_path_propagates_errors() {
        let failing = |_: &Path| Err(Error::Database("locked".into()));
        assert!(free_path(Path::new("/none/x.epub"), None, &HashSet::new(), failing).is_err());
    }
}
