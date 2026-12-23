//! Merging duplicates into one book: its missing metadata filled from the
//! others, reading state, device copies and cover moved over, then the
//! others removed or attached as more formats.

use std::{collections::HashSet, fs, path::PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::{
    BookFormat, BookMetadata, Error, Result,
    library::{
        Book, BookId, FieldSet, FileRename, Library, LibraryMode, Pattern, RemoveFiles, cover_file,
        files::{commit_or_undo, remove_empty_parents, remove_if_exists},
        rename::{self, Planned},
        store::{delete_orphans, read_book, write_metadata},
    },
};

/// What happens to the other books of a merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum MergeOthers {
    /// Remove them, keeping or deleting their files.
    Remove(RemoveFiles),
    /// Give their files to the kept book as other formats (one file per
    /// format), then remove them.
    Attach,
}

/// What [`Library::merge_books`] does, or did.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MergePlan {
    /// The book kept.
    pub keep: BookId,
    /// The books merged into it and removed, in priority order.
    pub removed: Vec<BookId>,
    /// Metadata of the kept book after the merge.
    pub metadata: BookMetadata,
    /// Fields that were empty and are filled from the other books.
    pub filled: FieldSet,
    /// Book whose reading position moves over (the kept book had none; the
    /// most recent one is taken).
    pub progress_from: Option<BookId>,
    /// Bookmarks moved over.
    pub bookmarks: usize,
    /// Devices whose copy now counts as the kept book's (it had none there).
    pub devices: Vec<String>,
    /// Book whose cover thumbnail moves over (the kept book had none).
    pub cover_from: Option<BookId>,
    /// Files now belonging to the kept book ([`MergeOthers::Attach`]).
    pub attached: Vec<PathBuf>,
    /// Files deleted from disk ([`RemoveFiles::Delete`]).
    pub deleted: Vec<PathBuf>,
    /// Library copies renamed after the pattern.
    pub renamed: Vec<FileRename>,
}

impl Library {
    /// Dry run of [`Library::merge_books`]: what it would do, nothing
    /// changed.
    ///
    /// # Errors
    ///
    /// See [`Library::merge_books`].
    pub fn plan_merge(
        &self,
        keep: BookId,
        others: &[BookId],
        action: MergeOthers,
    ) -> Result<MergePlan> {
        // Rolled back when dropped.
        let transaction = self.connection.unchecked_transaction()?;
        let (plan, _) = merge_in(
            &transaction,
            &self.root,
            self.mode,
            &self.pattern,
            keep,
            others,
            action,
        )?;
        Ok(plan)
    }

    /// Merges `others` into `keep`, never automatically: call
    /// [`Library::plan_merge`] first and let the user confirm.
    ///
    /// The kept book's empty fields are filled from the others in the order
    /// given (their locks come along); its reading position, if it has none,
    /// is the most recent of theirs; their bookmarks, their device copies
    /// (on devices where it has none) and a cover thumbnail it lacks move
    /// over. The others are then removed, or their files attached to it. In
    /// a managed library its copies are renamed after the pattern.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{Library, Limits, MergeOthers, RemoveFiles};
    ///
    /// let mut library = Library::open("/srv/books".as_ref())?;
    /// for group in library.find_duplicates(Limits::DEFAULT, &|_, _| {})? {
    ///     let ids: Vec<_> = group.copies.iter().map(|copy| copy.book.id).collect();
    ///     let (keep, others) = ids.split_first().expect("groups have two books or more");
    ///     let action = MergeOthers::Remove(RemoveFiles::Delete);
    ///     let plan = library.plan_merge(*keep, others, action)?;
    ///     println!("{plan:?}");
    ///     library.merge_books(*keep, others, action)?;
    /// }
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], [`Error::FormatConflict`] when attaching a
    /// format the kept book already has, database or I/O errors: nothing is
    /// changed then. Files that cannot be deleted afterwards are logged and
    /// left out of [`MergePlan::deleted`].
    pub fn merge_books(
        &mut self,
        keep: BookId,
        others: &[BookId],
        action: MergeOthers,
    ) -> Result<MergePlan> {
        let roots = [self.root.as_path()];
        let transaction = self.connection.transaction()?;
        let (mut plan, planned) = merge_in(
            &transaction,
            &self.root,
            self.mode,
            &self.pattern,
            keep,
            others,
            action,
        )?;
        let moves = rename::apply(&transaction, &roots, &planned)?;
        commit_or_undo(transaction, &roots, &moves)?;

        if let Some(from) = plan.cover_from {
            let moved = fs::rename(cover_file(&self.root, from), cover_file(&self.root, keep));
            if let Err(error) = moved {
                log::warn!("cannot move the cover of book {from} to book {keep}: {error}");
                self.connection
                    .execute("UPDATE books SET has_cover = 0 WHERE id = ?1", [keep.0])?;
                plan.cover_from = None;
            }
        }
        for id in &plan.removed {
            if let Err(error) = remove_if_exists(&cover_file(&self.root, *id)) {
                log::warn!("cannot remove the cover of book {id}: {error}");
            }
        }
        plan.deleted.retain(|path| match remove_if_exists(path) {
            Ok(()) => {
                remove_empty_parents(&self.root, path);
                true
            }
            Err(error) => {
                log::error!("cannot delete {}: {error}", path.display());
                false
            }
        });
        log::info!("merged books {:?} into book {keep}", plan.removed);
        Ok(plan)
    }
}

/// Applies a merge inside `transaction`, except the file moves of the
/// returned rename plan and the work done after the commit.
fn merge_in(
    transaction: &Transaction<'_>,
    root: &std::path::Path,
    mode: LibraryMode,
    pattern: &Pattern,
    keep: BookId,
    others: &[BookId],
    action: MergeOthers,
) -> Result<(MergePlan, Vec<Planned>)> {
    let kept = read_book(transaction, root, keep)?;
    let mut ids: Vec<BookId> = Vec::new();
    for id in others {
        if *id != keep && !ids.contains(id) {
            ids.push(*id);
        }
    }
    let books: Vec<Book> = ids
        .iter()
        .map(|id| read_book(transaction, root, *id))
        .collect::<Result<_>>()?;
    let mut plan = MergePlan {
        keep,
        removed: ids,
        metadata: kept.metadata.clone(),
        filled: FieldSet::EMPTY,
        progress_from: None,
        bookmarks: 0,
        devices: Vec::new(),
        cover_from: None,
        attached: Vec::new(),
        deleted: Vec::new(),
        renamed: Vec::new(),
    };
    if books.is_empty() {
        return Ok((plan, Vec::new()));
    }

    let mut locked = kept.locked;
    for book in &books {
        let before = plan.metadata.clone();
        plan.metadata.fill_missing_from(book.metadata.clone());
        let changed = FieldSet::changed(&before, &plan.metadata);
        plan.filled |= changed;
        locked |= changed.intersection(book.locked);
    }
    if !plan.filled.is_empty() {
        write_metadata(transaction, keep, &plan.metadata, false)?;
        transaction.execute(
            "UPDATE books SET locked = ?1 WHERE id = ?2",
            params![locked.bits(), keep.0],
        )?;
    }

    move_reading_state(transaction, &mut plan)?;
    move_device_copies(transaction, &mut plan)?;
    if !kept.has_cover
        && let Some(book) = books.iter().find(|book| book.has_cover)
    {
        plan.cover_from = Some(book.id);
        transaction.execute("UPDATE books SET has_cover = 1 WHERE id = ?1", [keep.0])?;
    }

    match action {
        MergeOthers::Attach => {
            let mut formats: HashSet<BookFormat> =
                kept.files.iter().map(|file| file.format).collect();
            for book in &books {
                for file in &book.files {
                    if !formats.insert(file.format) {
                        return Err(Error::FormatConflict {
                            book: keep.0,
                            format: file.format.extension(),
                        });
                    }
                    plan.attached.push(file.path.clone());
                }
                transaction.execute(
                    "UPDATE files SET book_id = ?1 WHERE book_id = ?2",
                    params![keep.0, book.id.0],
                )?;
            }
        }
        MergeOthers::Remove(RemoveFiles::Delete) => {
            plan.deleted = books
                .iter()
                .flat_map(|book| book.files.iter().map(|file| file.path.clone()))
                .collect();
        }
        MergeOthers::Remove(RemoveFiles::Keep) => {}
    }

    for id in &plan.removed {
        transaction.execute("DELETE FROM books WHERE id = ?1", [id.0])?;
        transaction.execute("DELETE FROM books_fts WHERE rowid = ?1", [id.0])?;
    }
    delete_orphans(transaction)?;

    let planned = if mode == LibraryMode::Managed {
        rename::plan(transaction, root, pattern, &[keep], None)?
    } else {
        Vec::new()
    };
    plan.renamed = planned.iter().map(|item| item.rename.clone()).collect();
    Ok((plan, planned))
}

/// Moves the most recent reading position (if the kept book has none) and
/// every bookmark.
fn move_reading_state(connection: &Connection, plan: &mut MergePlan) -> Result<()> {
    let has_progress = connection
        .query_row(
            "SELECT 1 FROM reading_progress WHERE book_id = ?1",
            [plan.keep.0],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !has_progress {
        let mut latest: Option<(i64, BookId)> = None;
        for id in &plan.removed {
            let updated: Option<i64> = connection
                .query_row(
                    "SELECT updated_at FROM reading_progress WHERE book_id = ?1",
                    [id.0],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(updated) = updated
                && latest.is_none_or(|(time, _)| updated > time)
            {
                latest = Some((updated, *id));
            }
        }
        if let Some((_, from)) = latest {
            connection.execute(
                "UPDATE reading_progress SET book_id = ?1 WHERE book_id = ?2",
                params![plan.keep.0, from.0],
            )?;
            plan.progress_from = Some(from);
        }
    }
    for id in &plan.removed {
        plan.bookmarks += connection.execute(
            "UPDATE bookmarks SET book_id = ?1 WHERE book_id = ?2",
            params![plan.keep.0, id.0],
        )?;
    }
    Ok(())
}

/// Gives the kept book the others' device copies on devices where it has
/// none; the rest go with their book.
fn move_device_copies(connection: &Connection, plan: &mut MergePlan) -> Result<()> {
    let mut held: HashSet<String> = devices_of(connection, plan.keep)?.into_iter().collect();
    for id in &plan.removed {
        for device in devices_of(connection, *id)? {
            if held.insert(device.clone()) {
                connection.execute(
                    "UPDATE device_copies SET book_id = ?1 WHERE device = ?2 AND book_id = ?3",
                    params![plan.keep.0, device, id.0],
                )?;
                plan.devices.push(device);
            }
        }
    }
    Ok(())
}

fn devices_of(connection: &Connection, id: BookId) -> Result<Vec<String>> {
    Ok(connection
        .prepare_cached("SELECT device FROM device_copies WHERE book_id = ?1 ORDER BY device")?
        .query_map([id.0], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
