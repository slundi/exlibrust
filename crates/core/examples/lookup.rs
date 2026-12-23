//! Looks a book file up in the online databases suited to it (OpenLibrary,
//! Google Books, AniList, MangaDex…), prints the best candidates with their
//! score, and the metadata that would be applied without asking when the
//! match is certain. Needs network access.
//!
//! Run with: `cargo run -p exlibrust-core --example lookup -- "Berserk v01.cbz"`
//!
//! Optional keys: `GOOGLE_BOOKS_KEY`, `COMIC_VINE_KEY` (Comic Vine is skipped
//! without one). Answers are cached where the `exlibrust` binary caches them.

use std::{path::Path, process::ExitCode};

use exlibrust_core::{
    ApiKeys, BookMetadata, BookRecord, Config, HttpClient, HttpOptions, Provider, Result,
    SearchQuery,
    http::ResponseCache,
    matching::{MatchTarget, Scored, lookup},
    open,
};

/// Candidates printed at most.
const SHOWN: usize = 5;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: lookup <book>");
        return ExitCode::FAILURE;
    };
    match run(Path::new(&path)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(path: &Path) -> Result<()> {
    let book = open(path)?;
    let file_name = path.file_name().and_then(|name| name.to_str());
    let target = MatchTarget::new(book.metadata()?, book.media_kind(), file_name);
    let Some(query) = target.search_query() else {
        println!("nothing to search: the file has no title and no ISBN");
        return Ok(());
    };
    match &query {
        SearchQuery::Isbn(isbn) => println!("searching ISBN {isbn}"),
        SearchQuery::Text { title, author } => match author {
            Some(author) => println!("searching \"{title}\" by {author}"),
            None => println!("searching \"{title}\""),
        },
    }

    let cache = ResponseCache::new(Config::http_cache_path()?);
    let client = HttpClient::new(HttpOptions::default(), Some(cache))?;
    let keys = ApiKeys {
        google_books: std::env::var("GOOGLE_BOOKS_KEY").ok(),
        comic_vine: std::env::var("COMIC_VINE_KEY").ok(),
    };
    let providers = Provider::for_kind(target.kind, &client, &keys);
    let found = lookup(&target, &providers).await;

    for failure in &found.failures {
        println!("provider failed: {failure}");
    }
    println!("{} candidates", found.ranked.len());
    for scored in found.ranked.iter().take(SHOWN) {
        print_candidate(scored);
    }
    match found.certain(&target) {
        Some(certain) => {
            println!(
                "\ncertain match ({}), would apply:",
                certain.chosen.candidate.provider
            );
            print_metadata(&certain.metadata);
            if let Some(cover) = certain
                .cover
                .and_then(|candidate| candidate.cover_url.as_ref())
            {
                println!("  cover     {cover}");
            }
        }
        None => println!("\nno certain match: a person has to choose"),
    }
    Ok(())
}

fn print_candidate(scored: &Scored) {
    let metadata = &scored.candidate.metadata;
    println!(
        "  {:>3.0}%  {:<12} {} by {}{}",
        scored.score.total * 100.0,
        scored.candidate.provider,
        metadata.title.as_deref().unwrap_or("(untitled)"),
        if metadata.authors.is_empty() {
            "unknown".to_owned()
        } else {
            metadata.authors.join(", ")
        },
        metadata
            .year
            .map_or_else(String::new, |year| format!(" ({year})"))
    );
}

fn print_metadata(metadata: &BookMetadata) {
    if let Some(title) = &metadata.title {
        println!("  title     {title}");
    }
    if !metadata.authors.is_empty() {
        println!("  authors   {}", metadata.authors.join(", "));
    }
    if let Some(series) = &metadata.series {
        println!("  series    {series} {:?}", metadata.series_index);
    }
    if let Some(isbn) = &metadata.isbn {
        println!("  isbn      {isbn}");
    }
    if let Some(year) = metadata.year {
        println!("  year      {year}");
    }
    if let Some(synopsis) = &metadata.synopsis {
        let short: String = synopsis.chars().take(160).collect();
        println!("  synopsis  {short}…");
    }
}
