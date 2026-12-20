//! Comic rebuilt as a CBZ for a reader: pages renamed `0001.jpg`, `0002.jpg`…
//! in reading order (readers sort names naively), re-encoded for the screen,
//! `ComicInfo.xml` kept.

use std::{
    io::{Seek, Write},
    path::Path,
};

use rayon::prelude::*;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::{
    Preparation,
    image::{process, sniff},
    prefer,
};
use crate::{
    BookFormat, ComicRecord, Error, Limits, Result, archive::Archive, comic::find_comic_info,
};

/// Pages processed together (bounds memory for large volumes).
const BATCH: usize = 16;

pub(super) fn rewrite<W: Write + Seek>(
    source: &Path,
    format: BookFormat,
    preparation: &Preparation,
    limits: Limits,
    output: W,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<W> {
    let record = ComicRecord::open_with_limits(source, limits)?;
    let pages = record.page_names();
    let mut archive = Archive::open(source, record_format(format), limits)?;
    let comic_info = find_comic_info(archive.entries()).map(str::to_owned);
    let total = pages.len() as u64;
    let width = pages.len().to_string().len().max(4);

    let mut zip = ZipWriter::new(output);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let zip_error = |error: zip::result::ZipError| Error::malformed(source, error);
    if let Some(name) = comic_info {
        let data = archive.read(&name, limits.max_metadata_size)?;
        zip.start_file("ComicInfo.xml", SimpleFileOptions::default())
            .map_err(zip_error)?;
        zip.write_all(&data)?;
    }
    let mut done = 0;
    for (batch_index, batch) in pages.chunks(BATCH).enumerate() {
        let mut contents = Vec::with_capacity(batch.len());
        for name in batch {
            contents.push((name.as_str(), archive.read_entry(name)?));
        }
        let prepared: Vec<(Vec<u8>, String)> = contents
            .into_par_iter()
            .map(|(name, data)| prepare_page(name, data, preparation))
            .collect();
        for (offset, (data, extension)) in prepared.into_iter().enumerate() {
            let number = batch_index * BATCH + offset + 1;
            zip.start_file(format!("{number:0width$}.{extension}"), stored)
                .map_err(zip_error)?;
            zip.write_all(&data)?;
            done += 1;
            progress(done, total);
        }
    }
    zip.finish().map_err(zip_error)
}

/// An EPUB read as a comic is a zip.
fn record_format(format: BookFormat) -> BookFormat {
    match format {
        BookFormat::Epub => BookFormat::Cbz,
        other => other,
    }
}

/// The page bytes to store and their extension.
fn prepare_page(name: &str, data: Vec<u8>, preparation: &Preparation) -> (Vec<u8>, String) {
    let original_extension = name.rsplit_once('.').map_or_else(
        || "jpg".to_owned(),
        |(_, extension)| extension.to_ascii_lowercase(),
    );
    let Some(settings) = preparation.images else {
        return (data, original_extension);
    };
    match process(&data, preparation.page_format, settings) {
        Ok(processed) if prefer(data.len(), &processed) => (
            processed.data,
            preparation.page_format.extension().to_owned(),
        ),
        Ok(_) => {
            let extension =
                sniff(&data).map_or(original_extension, |format| format.extension().to_owned());
            (data, extension)
        }
        Err(error) => {
            log::warn!("page {name} kept as is: {error}");
            (data, original_extension)
        }
    }
}
