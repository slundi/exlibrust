//! Writing metadata back into an EPUB: the OPF `<metadata>` is rewritten,
//! every other entry is copied byte for byte (same order, same
//! compression), and the file is replaced atomically (temporary file +
//! rename).

mod opf;
mod xml;

use std::{
    fs::{self, File},
    io::{BufReader, BufWriter, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{
    BookFormat, BookMetadata, EpubRecord, Error, Limits, Result, archive::Archive, device::TempFile,
};

/// Replaces the metadata of the EPUB at `path` (title, authors, language,
/// publisher, publication year, ISBN, synopsis, tags, series) with `metadata`. Fields that are
/// `None` keep the title and language of the file (both are required) and
/// remove the others. Other elements (identifiers, contributors, cover…)
/// are kept; EPUB 3's `dcterms:modified` is updated.
///
/// # Examples
///
/// ```no_run
/// use exlibrust_core::{BookMetadata, Limits, write_epub_metadata};
///
/// let metadata = BookMetadata {
///     title: Some("Dune".into()),
///     authors: vec!["Frank Herbert".into()],
///     ..BookMetadata::default()
/// };
/// write_epub_metadata("dune.epub".as_ref(), &metadata, Limits::default())?;
/// # Ok::<(), exlibrust_core::Error>(())
/// ```
///
/// # Errors
///
/// [`Error::Malformed`] when the EPUB or its package document cannot be
/// parsed, [`Error::LimitExceeded`], I/O errors. The file is left untouched
/// on error.
pub fn write_epub_metadata(path: &Path, metadata: &BookMetadata, limits: Limits) -> Result<()> {
    let package = {
        let record = EpubRecord::open_with_limits(path, limits)?;
        record
            .epub()
            .package()
            .location()
            .path()
            .decode()
            .trim_start_matches('/')
            .to_owned()
    };
    let original = Archive::open(path, BookFormat::Epub, limits)?.read_entry(&package)?;
    let rewritten = opf::rewrite(&original, metadata, &timestamp(SystemTime::now()))
        .map_err(|message| Error::malformed(path, format!("{package}: {message}")))?;

    let parent = path
        .parent()
        .ok_or_else(|| Error::InvalidPath(path.to_path_buf()))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = TempFile(parent.join(format!(".{name}.exlibrust-part")));
    let zip_error = |error: zip::result::ZipError| Error::malformed(path, error);
    let mut archive = ZipArchive::new(BufReader::new(File::open(path)?)).map_err(zip_error)?;
    let mut zip = ZipWriter::new(BufWriter::new(File::create(&temporary.0)?));
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(zip_error)?;
        let entry_name = entry.name().map_err(zip_error)?.into_owned();
        if entry_name.replace('\\', "/") == package {
            drop(entry);
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zip.start_file(entry_name.as_str(), options)
                .map_err(zip_error)?;
            zip.write_all(&rewritten)?;
        } else {
            zip.raw_copy_file(entry).map_err(zip_error)?;
        }
    }
    let file = zip
        .finish()
        .map_err(zip_error)?
        .into_inner()
        .map_err(|error| error.into_error())?;
    file.sync_all()?;
    drop(file);
    fs::set_permissions(&temporary.0, fs::metadata(path)?.permissions())?;
    fs::rename(&temporary.0, path)?;
    log::info!("metadata written into {}", path.display());
    Ok(())
}

/// `YYYY-MM-DDThh:mm:ssZ` (UTC), the `dcterms:modified` format.
fn timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let of_day = seconds % 86_400;
    // Days → civil date (Howard Hinnant's algorithm).
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

#[cfg(test)]
mod tests;
