//! `[online]`: network settings of the metadata providers.

use std::time::Duration;

use toml_span::value::Table;

use super::fields::Reader;
use crate::{HttpOptions, Result};

/// Seconds in a day (`cache_days`).
const DAY: u64 = 86_400;

/// Parses the `[online]` table over the defaults.
pub(super) fn parse_online(reader: &Reader<'_>, table: &Table<'_>) -> Result<HttpOptions> {
    reader.only_keys(
        table,
        "online.",
        &["timeout", "retries", "cache_days", "offline"],
    )?;
    let mut options = HttpOptions::default();
    if let Some(seconds) = reader.integer::<u64>(table, "timeout", 1)? {
        options.timeout = Duration::from_secs(seconds);
    }
    if let Some(retries) = reader.integer::<u32>(table, "retries", 0)? {
        options.retries = retries;
    }
    if let Some(days) = reader.integer::<u64>(table, "cache_days", 0)? {
        options.cache_ttl = Duration::from_secs(days.saturating_mul(DAY));
    }
    if let Some(offline) = reader.boolean(table, "offline")? {
        options.offline = offline;
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use crate::{Config, Error, HttpOptions};

    #[test]
    fn test_online_keys_are_applied() {
        let config =
            Config::parse("[online]\ntimeout = 5\nretries = 0\ncache_days = 2\noffline = true\n")
                .unwrap();
        assert_eq!(
            config.online,
            HttpOptions {
                timeout: std::time::Duration::from_secs(5),
                retries: 0,
                cache_ttl: std::time::Duration::from_secs(2 * 86_400),
                offline: true,
                ..HttpOptions::default()
            }
        );
        assert_eq!(Config::parse("").unwrap().online, HttpOptions::default());
    }

    #[test]
    fn test_online_rejects_unknown_keys_and_bad_values() {
        for (content, expected) in [
            ("[online]\nproxy = \"x\"", "2:1: unknown key `online.proxy`"),
            (
                "[online]\ntimeout = 0",
                "2:11: `timeout` must be at least 1",
            ),
            (
                "[online]\nretries = -1",
                "2:11: `retries` must be at least 0",
            ),
            (
                "[online]\noffline = 1",
                "2:11: `offline` must be true or false",
            ),
        ] {
            match Config::parse(content) {
                Err(Error::Config(message)) => {
                    assert!(message.starts_with(expected), "{content}: {message}");
                }
                other => panic!("{content}: {other:?}"),
            }
        }
    }

    #[test]
    fn test_http_cache_lives_in_the_cache_folder() {
        let path = Config::http_cache_path().unwrap();
        assert!(path.ends_with("http"), "{}", path.display());
    }
}
