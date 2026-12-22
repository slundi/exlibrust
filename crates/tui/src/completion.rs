//! Tab completion of filesystem paths (import dialog).

use std::{fs, path::PathBuf};

use exlibrust_core::{config::expand_home, natural_cmp};

/// Result of completing a path.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Completion {
    /// New input text: the unique match (folders end with `/`), or the
    /// longest prefix shared by every match.
    pub value: String,
    /// Matching entry names when there are several (folders end with `/`).
    pub candidates: Vec<String>,
}

/// Completes the last component of `input` against the filesystem. Hidden
/// entries are only offered when the typed prefix starts with a dot; `~` is
/// the home folder.
pub fn complete(input: &str) -> Completion {
    let unchanged = || Completion {
        value: input.to_owned(),
        candidates: Vec::new(),
    };
    if input == "~" {
        return Completion {
            value: "~/".to_owned(),
            candidates: Vec::new(),
        };
    }
    let split = component_start(input);
    let (folder_text, prefix) = input.split_at(split);
    let folder = if folder_text.is_empty() {
        PathBuf::from(".")
    } else {
        expand_home(folder_text)
    };
    let Ok(entries) = fs::read_dir(&folder) else {
        return unchanged();
    };
    let mut matches: Vec<String> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let hidden = name.starts_with('.') && !prefix.starts_with('.');
            if hidden || !name.starts_with(prefix) {
                return None;
            }
            // `Path::is_dir` follows symlinks, so linked folders complete too.
            Some(if entry.path().is_dir() {
                format!("{name}/")
            } else {
                name
            })
        })
        .collect();
    matches.sort_by(|left, right| natural_cmp(left, right));
    match matches.as_slice() {
        [] => unchanged(),
        [single] => Completion {
            value: format!("{folder_text}{single}"),
            candidates: Vec::new(),
        },
        several => Completion {
            value: format!("{folder_text}{}", common_prefix(several)),
            candidates: matches,
        },
    }
}

/// `input` with its last component replaced by `name`, one of the
/// [`Completion::candidates`] (a click on it).
pub fn choose(input: &str, name: &str) -> String {
    format!("{}{name}", &input[..component_start(input)])
}

/// Byte offset where the last component of `input` starts.
fn component_start(input: &str) -> usize {
    input
        .rfind(['/', std::path::MAIN_SEPARATOR])
        .map_or(0, |index| index + 1)
}

/// Longest prefix (in characters) shared by every name.
fn common_prefix(names: &[String]) -> &str {
    let Some((first, rest)) = names.split_first() else {
        return "";
    };
    let mut end = first.len();
    for name in rest {
        end = first
            .char_indices()
            .zip(name.chars())
            .find(|((_, left), right)| left != right)
            .map_or(end.min(name.len()), |((offset, _), _)| offset.min(end));
    }
    &first[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "exlibrust-tui-completion-{name}-{}",
                std::process::id()
            ));
            if path.exists() {
                fs::remove_dir_all(&path).unwrap();
            }
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn text(&self) -> String {
            format!("{}/", self.0.display())
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn test_unique_folder_gets_trailing_slash() {
        let dir = TempDir::new("unique");
        fs::create_dir(dir.0.join("Mangas")).unwrap();
        fs::write(dir.0.join("notes.txt"), "").unwrap();
        let completion = complete(&format!("{}Ma", dir.text()));
        assert_eq!(completion.value, format!("{}Mangas/", dir.text()));
        assert!(completion.candidates.is_empty());
        let file = complete(&format!("{}no", dir.text()));
        assert_eq!(file.value, format!("{}notes.txt", dir.text()));
    }

    #[test]
    fn test_several_matches_complete_common_prefix() {
        let dir = TempDir::new("several");
        for name in ["vol10.cbz", "vol2.cbz", "volume.epub", ".volhidden"] {
            fs::write(dir.0.join(name), "").unwrap();
        }
        let completion = complete(&format!("{}v", dir.text()));
        assert_eq!(completion.value, format!("{}vol", dir.text()));
        assert_eq!(
            completion.candidates,
            ["vol2.cbz", "vol10.cbz", "volume.epub"]
        );
        let hidden = complete(&format!("{}.v", dir.text()));
        assert_eq!(hidden.value, format!("{}.volhidden", dir.text()));
        let listing = complete(&dir.text());
        assert_eq!(
            listing.value,
            format!("{}vol", dir.text()),
            "shared prefix filled in"
        );
        assert_eq!(listing.candidates.len(), 3, "hidden files are not listed");
    }

    #[test]
    fn test_no_match_or_missing_folder_leaves_input() {
        let dir = TempDir::new("none");
        let input = format!("{}zzz", dir.text());
        assert_eq!(complete(&input).value, input);
        let missing = format!("{}missing/x", dir.text());
        assert_eq!(
            complete(&missing),
            Completion {
                value: missing.clone(),
                candidates: Vec::new()
            }
        );
    }

    #[test]
    fn test_home_and_relative_paths() {
        assert_eq!(complete("~").value, "~/");
        // Relative input is resolved against the working directory (the crate).
        assert_eq!(complete("Cargo.to").value, "Cargo.toml");
    }

    #[test]
    fn test_common_prefix_is_char_safe() {
        let names = ["été".to_owned(), "étude".to_owned()];
        assert_eq!(common_prefix(&names), "ét");
        assert_eq!(common_prefix(&["abc".to_owned(), "ab".to_owned()]), "ab");
        assert_eq!(common_prefix(&[]), "");
    }

    #[test]
    fn test_choose_replaces_the_last_component() {
        assert_eq!(choose("~/Books/du", "dune.epub"), "~/Books/dune.epub");
        assert_eq!(choose("~/Books/", "Comics/"), "~/Books/Comics/");
        assert_eq!(choose("du", "dune/"), "dune/");
        assert_eq!(choose("", "a.cbz"), "a.cbz");
    }
}
