//! Headless filesystem browsing for the import picker (plan 6.5, decision 4):
//! the directory listing the `browse` popup draws, kept OUT of [`crate::model`]
//! (the hygiene gate of `tests/model_headless.rs` pins its source against any
//! I/O) and out of the immediate-mode draw of [`crate::view`] (a listing runs
//! on a state transition — a click or a navigation — never per frame).
//!
//! The three facts this module owns: what a directory holds ([`list_dir`],
//! sorted directories-first then files, each group ascending by `name`, hidden
//! files included, entries whose name or full path is not valid UTF-8 skipped,
//! any `read_dir` error collapsed to the unit error the view shows as an error
//! row), the parent of a path ([`parent_of`]), and where the popup starts
//! ([`start_dir`]). A symlinked directory entry is listed as a FILE (no
//! symlink is followed, so no traversal escapes via a link); unreadable
//! subdirectories are just entries — their listing is attempted only when the
//! popup navigates into one.

use std::path::Path;

use crate::model::BrowseEntry;

/// The entries of `dir`, in the pinned listing order: directories first, then
/// files, each group ascending by `name` byte order. Any failure to read `dir`
/// at all (missing, not a directory, permission denied) is the unit error —
/// the view draws it as the error row. An empty string argument fails the
/// same way (`read_dir` fails).
pub fn list_dir(dir: &str) -> Result<Vec<BrowseEntry>, ()> {
    let held = match std::fs::read_dir(dir) {
        Ok(held) => held,
        Err(_reason) => {
            return Err(());
        }
    };
    // The full path of an entry is `dir` without its trailing separators,
    // a "/", then the name — the EXACTLY-root case "/" keeps one slash, so a
    // child of "/" reads "/root/x", never "//root/x".
    let base = dir.trim_end_matches('/');
    let mut entries: Vec<BrowseEntry> = Vec::new();
    for entry in held {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_reason) => {
                continue;
            }
        };
        // A name that is not valid UTF-8 cannot travel the wire, and neither
        // can a full path that is: the entry is skipped, never panicked on.
        let name = match entry.file_name().to_str() {
            Some(name) => name.to_string(),
            None => {
                continue;
            }
        };
        let path = if base.is_empty() {
            "/".to_string() + &name
        } else {
            format!("{base}/{name}")
        };
        if Path::new(&path).to_str().is_none() {
            continue;
        }
        // `file_type` here does NOT follow symlinks: a symlink is listed as a
        // file, and an error counting it as one leaves navigation to try.
        let is_dir = match entry.file_type() {
            Ok(kind) => kind.is_dir(),
            Err(_reason) => false,
        };
        entries.push(BrowseEntry { name, path, is_dir });
    }
    // The whole list sorted on one tuple key — the `is_dir` flag first (dirs
    // first: `false` < `true`, hence `u8::from(!is_dir)`), then `name` in
    // `str` byte order — so the order is deterministic across runs.
    entries.sort_by(|a, b| (u8::from(!a.is_dir), &a.name).cmp(&(u8::from(!b.is_dir), &b.name)));
    return Ok(entries);
}

/// The parent directory of `path` in Linux path semantics ONLY: the trailing
/// separators are stripped (the root keeps its one separator), a remainder
/// with no separator has its parent "." — a bare relative name — and the cut
/// prefix of "/x" is the root "/". The pinned table lives in the tests.
pub fn parent_of(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        // The path was separators only: the root (or the root written twice).
        return "/".to_string();
    }
    match trimmed.rfind('/') {
        None => ".".to_string(),
        Some(at) => {
            let prefix = &trimmed[..at];
            if prefix.is_empty() {
                return "/".to_string();
            }
            return prefix.to_string();
        }
    }
}

/// Where the `browse` popup starts for the current `inputs.import_path`: the
/// empty field starts at `data_dir` (the D2 value of the window), a value that
/// IS an existing directory starts there, any other value (a file path, a
/// half-typed one) starts at its parent.
pub fn start_dir(import_value: &str, data_dir: &str) -> String {
    if import_value.is_empty() {
        return data_dir.to_string();
    }
    if Path::new(import_value).is_dir() {
        return import_value.to_string();
    }
    return parent_of(import_value);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A private temp directory under [`std::env::temp_dir`], named with the
    /// process id and a nanosecond stamp so a crashed earlier run's leftover
    /// is never mixed in (the start-of-test `remove_dir_all` drops it). The
    /// `tag` keeps the tests of one nanosecond apart from colliding.
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let ns = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(held) => held.as_nanos(),
            Err(_reason) => 0,
        };
        let held = std::env::temp_dir().join(format!(
            "phin-browser-{}-{}-{}",
            std::process::id(),
            ns,
            tag
        ));
        let _ = std::fs::remove_dir_all(&held);
        std::fs::create_dir_all(&held).expect("the temp dir must build");
        return held;
    }

    #[test]
    fn lists_directories_first_then_files_sorted_by_name() {
        let dir = temp_dir("sorted");
        let dir_text = dir.to_str().expect("temp dir path is UTF-8");
        std::fs::write(dir.join("b.txt"), "b").expect("b.txt");
        std::fs::write(dir.join("a.txt"), "a").expect("a.txt");
        std::fs::create_dir(dir.join("z_dir")).expect("z_dir");
        std::fs::create_dir(dir.join("a_dir")).expect("a_dir");
        let entries = list_dir(dir_text).expect("the temp dir lists");
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["a_dir", "z_dir", "a.txt", "b.txt"]);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.is_dir)
                .collect::<Vec<bool>>(),
            [true, true, false, false]
        );
        for entry in &entries {
            assert_eq!(entry.path, format!("{dir_text}/{}", entry.name));
        }
        std::fs::remove_dir_all(&dir).expect("temp dir removed");
    }

    #[test]
    fn hidden_files_are_listed() {
        let dir = temp_dir("hidden");
        let dir_text = dir.to_str().expect("temp dir path is UTF-8");
        std::fs::write(dir.join(".hidden"), "h").expect(".hidden");
        let entries = list_dir(dir_text).expect("the temp dir lists");
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, [".hidden"]);
        std::fs::remove_dir_all(&dir).expect("temp dir removed");
    }

    #[test]
    fn missing_dir_yields_unit_error() {
        assert_eq!(list_dir("/no/such/phin-dir-does-not-exist"), Err(()));
    }

    #[test]
    fn parent_of_matches_pinned_table() {
        assert_eq!(parent_of("/x/y/z.pdf"), "/x/y");
        assert_eq!(parent_of("/a"), "/");
        assert_eq!(parent_of("rel"), ".");
        assert_eq!(parent_of("/"), "/");
        assert_eq!(parent_of("a/"), ".");
    }

    #[test]
    fn start_dir_pinned_cases() {
        let dir = temp_dir("start");
        let dir_text = dir.to_str().expect("temp dir path is UTF-8");
        // The empty field starts at the data dir of the window.
        assert_eq!(start_dir("", dir_text), dir_text.to_string());
        // A value that is an existing directory starts right there.
        assert_eq!(start_dir(dir_text, "/unused"), dir_text.to_string());
        // Any other value starts at its parent.
        assert_eq!(start_dir("/some/where/file.pdf", "/unused"), "/some/where");
        std::fs::remove_dir_all(&dir).expect("temp dir removed");
    }

    #[test]
    fn root_dir_listing_paths_have_no_double_slash() {
        // A child of "/" must read "/root/x", never "//root/x". A root no
        // process may read is simply skipped (the permission is tolerated).
        match list_dir("/") {
            Ok(entries) => {
                for entry in &entries {
                    assert!(!entry.path.starts_with("//"), "{}", entry.path);
                }
            }
            Err(_) => {}
        }
    }
}
