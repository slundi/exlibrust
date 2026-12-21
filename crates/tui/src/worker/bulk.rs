//! Actions on many books: rename previews and metadata written into many
//! EPUB files.

use std::{path::PathBuf, sync::Mutex};

use anyhow::{Result, anyhow};
use exlibrust_core::{BookFormat, BookId, Library, Limits, RenameOptions};
use tokio::sync::mpsc::UnboundedSender;

use super::{Message, RenamePlan, Response, send};

/// The moves a rename would make, and how many files of these books are
/// outside the library (moved only under a chosen folder).
pub(super) fn plan(
    library: &Library,
    ids: Vec<BookId>,
    folder: Option<PathBuf>,
) -> Result<Response> {
    let options = RenameOptions {
        referenced_root: folder.clone(),
    };
    let renames = library.plan_renames(&ids, &options)?;
    let mut referenced = 0;
    for id in &ids {
        referenced += library
            .book(*id)?
            .files
            .iter()
            .filter(|file| !file.managed)
            .count();
    }
    Ok(Response::RenamePlan(Box::new(RenamePlan {
        ids,
        folder,
        pattern: library.pattern().as_str().to_owned(),
        renames,
        referenced,
    })))
}

/// Writes the library metadata into the EPUB file of each book, reporting
/// progress. The library is locked one book at a time, so browsing goes on.
/// Books without an EPUB file on disk are skipped; failures are logged and
/// counted.
pub(super) fn write_many(
    library: &Mutex<Library>,
    ids: Vec<BookId>,
    limits: Limits,
    messages: &UnboundedSender<Message>,
) -> Result<Response> {
    let total = ids.len();
    let (mut written, mut skipped, mut failed) = (0, 0, 0);
    for (done, id) in ids.iter().enumerate() {
        let mut library = library
            .lock()
            .map_err(|_| anyhow!("the library is unusable after a crash in another task"))?;
        let has_epub = library.book(*id).is_ok_and(|book| {
            book.files
                .iter()
                .any(|file| file.format == BookFormat::Epub && !file.missing)
        });
        if has_epub {
            match library.write_metadata_to_file(*id, limits) {
                Ok(path) => {
                    log::info!("book {id}: metadata written into {}", path.display());
                    written += 1;
                }
                Err(error) => {
                    log::warn!("book {id}: cannot write the metadata into the file: {error}");
                    failed += 1;
                }
            }
        } else {
            skipped += 1;
        }
        drop(library);
        send(
            messages,
            Response::WriteProgress {
                done: done + 1,
                total,
            },
        );
    }
    log::info!("metadata written into {written} files, {skipped} skipped, {failed} failed");
    Ok(Response::MetadataWrittenMany {
        ids,
        written,
        skipped,
        failed,
    })
}
