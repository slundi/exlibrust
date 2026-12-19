//! Filesystem side of managed libraries: renaming copies when metadata
//! changes, undoing renames when the database commit fails, and pruning
//! folders left empty; for every library, tracking missing files.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use rusqlite::{Transaction, params};

use super::{
    BookId, FileCheck, Library, LibraryMode,
    import::{from_i64, hash_file, walk_files},
    layout, path_str,
};
use crate::{BookFormat, BookMetadata, Result};

/// A file renamed on disk inside a pending transaction: `(from, to)`.
pub(crate) type Move = (PathBuf, PathBuf);

/// Renames the managed files of a book to match `metadata`. Books without a
/// title keep their current names.
pub(crate) fn relocate(
    transaction: &Transaction<'_>,
    root: &Path,
    mode: LibraryMode,
    id: BookId,
    metadata: &BookMetadata,
) -> Result<Vec<Move>> {
    if mode != LibraryMode::Managed || metadata.title.is_none() {
        return Ok(Vec::new());
    }
    let files: Vec<(i64, String, String)> = transaction
        .prepare("SELECT id, path, format FROM files WHERE book_id = ?1")?
        .query_map([id.0], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut moves = Vec::new();
    for (file_id, stored, format) in files {
        let Some(format) = BookFormat::from_extension(&format) else {
            continue;
        };
        if Path::new(&stored).is_absolute() {
            continue; // not a library copy
        }
        let target = layout::managed_path(id.0, metadata, format, "");
        if target == Path::new(&stored) {
            continue;
        }
        let (from, to) = (root.join(&stored), root.join(&target));
        let result = (|| -> Result<()> {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(&from, &to)?;
            transaction.execute(
                "UPDATE files SET path = ?1 WHERE id = ?2",
                params![path_str(&target)?, file_id],
            )?;
            Ok(())
        })();
        if let Err(error) = result {
            undo_moves(root, &moves);
            if to.exists()
                && !from.exists()
                && let Err(undo) = fs::rename(&to, &from)
            {
                log::error!(
                    "could not move {} back to {}: {undo}",
                    to.display(),
                    from.display()
                );
            }
            return Err(error);
        }
        moves.push((from, to));
    }
    Ok(moves)
}

/// Commits, or puts renamed files back if the commit fails.
pub(crate) fn commit_or_undo(
    transaction: Transaction<'_>,
    root: &Path,
    moves: &[Move],
) -> Result<()> {
    match transaction.commit() {
        Ok(()) => {
            for (from, _) in moves {
                remove_empty_parents(root, from);
            }
            Ok(())
        }
        Err(error) => {
            undo_moves(root, moves);
            Err(error.into())
        }
    }
}

fn undo_moves(root: &Path, moves: &[Move]) {
    for (from, to) in moves.iter().rev() {
        if let Err(error) = fs::rename(to, from) {
            log::error!(
                "could not move {} back to {}: {error}",
                to.display(),
                from.display()
            );
        } else {
            remove_empty_parents(root, to);
        }
    }
}

pub(crate) fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Removes the empty folders between `file` and the library root (the
/// `<Title> (<id>)` and `<Author>` folders of a managed copy).
pub(crate) fn remove_empty_parents(root: &Path, file: &Path) {
    let mut current = file.parent();
    while let Some(folder) = current {
        if folder == root || !folder.starts_with(root) || fs::remove_dir(folder).is_err() {
            break; // not empty, or outside the library
        }
        current = folder.parent();
    }
}

impl Library {
    /// Checks that every file exists and updates the `missing` flags.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn check_files(&mut self) -> Result<FileCheck> {
        let files: Vec<(i64, i64, String, bool)> = self
            .connection
            .prepare("SELECT id, book_id, path, missing FROM files ORDER BY id")?
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut check = FileCheck::default();
        let transaction = self.connection.transaction()?;
        for (file_id, book_id, stored, was_missing) in files {
            let path = self.root.join(&stored);
            let missing = !path.is_file();
            if missing != was_missing {
                transaction.execute(
                    "UPDATE files SET missing = ?1 WHERE id = ?2",
                    params![missing, file_id],
                )?;
                if !missing {
                    check.restored.push((BookId(book_id), path.clone()));
                }
            }
            if missing {
                check.missing.push((BookId(book_id), path));
            }
        }
        transaction.commit()?;
        Ok(check)
    }

    /// Searches `search_roots` for files marked missing (see
    /// [`Library::check_files`]) and re-links those found, matching by size
    /// then content hash. Returns the re-linked files.
    ///
    /// # Errors
    ///
    /// Database errors; unreadable candidates are skipped.
    pub fn relocate_missing(&mut self, search_roots: &[PathBuf]) -> Result<Vec<(BookId, PathBuf)>> {
        let mut missing: Vec<(i64, i64, u64, String)> = self
            .connection
            .prepare("SELECT id, book_id, size, hash FROM files WHERE missing = 1")?
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, from_i64(row.get(2)?), row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut relinked = Vec::new();
        if missing.is_empty() {
            return Ok(relinked);
        }
        let mut ignored = Vec::new();
        let candidates = walk_files(search_roots, |_| true, &mut ignored);
        for candidate in candidates {
            let Ok(size) = fs::metadata(&candidate).map(|metadata| metadata.len()) else {
                continue;
            };
            if !missing.iter().any(|(_, _, wanted, _)| *wanted == size) {
                continue;
            }
            let Ok(hash) = hash_file(&candidate) else {
                continue;
            };
            let Some(position) = missing
                .iter()
                .position(|(_, _, wanted, digest)| *wanted == size && *digest == hash)
            else {
                continue;
            };
            let (file_id, book_id, _, _) = missing.swap_remove(position);
            self.connection.execute(
                "UPDATE files SET path = ?1, missing = 0 WHERE id = ?2",
                params![path_str(&candidate)?, file_id],
            )?;
            relinked.push((BookId(book_id), candidate));
            if missing.is_empty() {
                break;
            }
        }
        Ok(relinked)
    }
}
