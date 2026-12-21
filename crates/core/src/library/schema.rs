//! Database schema and migrations, versioned with `PRAGMA user_version`.
//!
//! Migrations are append-only: never edit a released one, add a new entry.
//! Tables for later phases (identifiers) arrive as new migrations with the
//! features that use them.

use rusqlite::{Connection, OptionalExtension};

use crate::{Error, Result, sort::natural_cmp};

/// Migration `n` (1-based) upgrades the schema from version `n - 1` to `n`.
const MIGRATIONS: &[&str] = &[
    // 1: catalogue, files, full-text search.
    r"
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT;

    CREATE TABLE books (
        id           INTEGER PRIMARY KEY,
        title        TEXT,
        synopsis     TEXT,
        isbn         TEXT,
        language     TEXT,
        publisher    TEXT,
        year         INTEGER,
        series       TEXT,
        series_index REAL,
        media_kind   TEXT NOT NULL CHECK (media_kind IN ('book', 'comic', 'manga')),
        match_key    TEXT,
        locked       INTEGER NOT NULL DEFAULT 0,
        has_cover    INTEGER NOT NULL DEFAULT 0,
        added_at     INTEGER NOT NULL,
        updated_at   INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX books_isbn ON books (isbn);
    CREATE INDEX books_match_key ON books (match_key);

    CREATE TABLE authors (
        id   INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE
    ) STRICT;
    CREATE TABLE book_authors (
        book_id   INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        author_id INTEGER NOT NULL REFERENCES authors (id),
        position  INTEGER NOT NULL,
        PRIMARY KEY (book_id, author_id)
    ) STRICT;
    CREATE INDEX book_authors_author ON book_authors (author_id);

    CREATE TABLE tags (
        id   INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE
    ) STRICT;
    CREATE TABLE book_tags (
        book_id INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        tag_id   INTEGER NOT NULL REFERENCES tags (id),
        position INTEGER NOT NULL,
        PRIMARY KEY (book_id, tag_id)
    ) STRICT;
    CREATE INDEX book_tags_tag ON book_tags (tag_id);

    -- `path` is relative to the library root (managed copies) or absolute.
    CREATE TABLE files (
        id      INTEGER PRIMARY KEY,
        book_id INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        path    TEXT NOT NULL UNIQUE,
        format  TEXT NOT NULL,
        size    INTEGER NOT NULL,
        hash    TEXT NOT NULL,
        missing INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE INDEX files_book ON files (book_id);
    CREATE INDEX files_hash ON files (hash);

    -- rowid = books.id; kept in sync by the library code.
    CREATE VIRTUAL TABLE books_fts USING fts5 (
        title, authors, series, tags, synopsis,
        tokenize = 'unicode61 remove_diacritics 2'
    );

    -- Pairs the user dismissed in the duplicate finder (book_a < book_b).
    CREATE TABLE not_duplicates (
        book_a INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        book_b INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        PRIMARY KEY (book_a, book_b),
        CHECK (book_a < book_b)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX not_duplicates_b ON not_duplicates (book_b);
    ",
    // 2: reading progress and bookmarks (phase 4).
    r"
    CREATE TABLE reading_progress (
        book_id    INTEGER PRIMARY KEY REFERENCES books (id) ON DELETE CASCADE,
        chapter    INTEGER NOT NULL,
        chapter_offset INTEGER NOT NULL,
        percent    REAL NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;

    CREATE TABLE bookmarks (
        id         INTEGER PRIMARY KEY,
        book_id    INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        chapter    INTEGER NOT NULL,
        chapter_offset INTEGER NOT NULL,
        label      TEXT NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX bookmarks_book ON bookmarks (book_id, chapter, chapter_offset);
    ",
    // 3: books copied to e-readers (phase 6). `path` is relative to the device root.
    r"
    CREATE TABLE IF NOT EXISTS device_copies (
        device      TEXT NOT NULL,
        book_id     INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        path        TEXT NOT NULL,
        source_hash TEXT NOT NULL,
        settings    TEXT NOT NULL,
        size        INTEGER NOT NULL,
        sent_at     INTEGER NOT NULL,
        PRIMARY KEY (device, book_id)
    ) STRICT;
    ",
    // 4: content signatures for the duplicate finder. `text`: MinHash
    // values (u32 LE); `images`: dHash of three pages (u64 LE).
    r"
    CREATE TABLE IF NOT EXISTS signatures (
        book_id INTEGER PRIMARY KEY REFERENCES books (id) ON DELETE CASCADE,
        version INTEGER NOT NULL,
        pages   INTEGER,
        text    BLOB,
        images  BLOB
    ) STRICT;
    ",
];

/// Schema version this build creates and understands.
pub(crate) const VERSION: i64 = MIGRATIONS.len() as i64;

/// Connection settings applied on every open.
pub(crate) fn configure(connection: &Connection) -> Result<()> {
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    // Safe with WAL (no corruption on power loss, at worst the last commit).
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.create_collation("NATSORT", natural_cmp)?;
    Ok(())
}

/// Brings the schema up to [`VERSION`].
pub(crate) fn migrate(connection: &mut Connection) -> Result<()> {
    let current: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current > VERSION {
        return Err(Error::UnsupportedSchema {
            found: current,
            supported: VERSION,
        });
    }
    for (index, sql) in MIGRATIONS
        .iter()
        .enumerate()
        .skip(usize::try_from(current).unwrap_or(0))
    {
        let transaction = connection.transaction()?;
        transaction.execute_batch(sql)?;
        transaction.pragma_update(
            None,
            "user_version",
            i64::try_from(index + 1).unwrap_or(i64::MAX),
        )?;
        transaction.commit()?;
        log::info!("library schema migrated to version {}", index + 1);
    }
    Ok(())
}

/// Reads a value from the `settings` table.
pub(crate) fn setting(connection: &Connection, key: &str) -> Result<Option<String>> {
    Ok(connection
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?)
}

/// Writes a value to the `settings` table.
pub(crate) fn set_setting(connection: &Connection, key: &str, value: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        configure(&connection).unwrap();
        connection
    }

    #[test]
    fn test_migrate_creates_schema_and_is_idempotent() {
        let mut connection = memory();
        migrate(&mut connection).unwrap();
        migrate(&mut connection).unwrap();
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, VERSION);
        let tables: i64 = connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'books_fts'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1, "FTS5 is available in the bundled SQLite");
    }

    #[test]
    fn test_migrate_refuses_newer_schema() {
        let mut connection = memory();
        connection
            .pragma_update(None, "user_version", VERSION + 1)
            .unwrap();
        assert!(matches!(
            migrate(&mut connection),
            Err(Error::UnsupportedSchema { found, supported }) if found == VERSION + 1 && supported == VERSION
        ));
    }

    #[test]
    fn test_settings_round_trip() {
        let mut connection = memory();
        migrate(&mut connection).unwrap();
        assert_eq!(setting(&connection, "mode").unwrap(), None);
        set_setting(&connection, "mode", "managed").unwrap();
        set_setting(&connection, "mode", "referenced").unwrap();
        assert_eq!(
            setting(&connection, "mode").unwrap().as_deref(),
            Some("referenced")
        );
    }

    #[test]
    fn test_natural_collation_is_registered() {
        let connection = memory();
        let ordered: Vec<String> = connection
            .prepare("SELECT value FROM (SELECT 'Vol 10' AS value UNION SELECT 'vol 2') ORDER BY value COLLATE NATSORT")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert_eq!(ordered, ["vol 2", "Vol 10"]);
    }
}
