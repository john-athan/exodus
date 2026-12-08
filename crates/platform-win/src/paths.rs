//! Paths and the recent documents list, the pure part.

use std::path::{Path, PathBuf};

/// The path as the person knows it: absolute where the file exists, without the `\\?\` prefix
/// `canonicalize` adds on Windows (so a window's file is compared and shown the usual way).
pub fn normalize(path: &Path) -> PathBuf {
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    strip_verbatim(&canon)
}

/// `\\?\C:\x` as `C:\x`, `\\?\UNC\server\share` as `\\server\share`; anything else as it is.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Puts `path` first in `list`, once, keeping at most `max`.
pub fn push_recent(list: &mut Vec<PathBuf>, path: PathBuf, max: usize) {
    list.retain(|p| *p != path);
    list.insert(0, path);
    list.truncate(max);
}

/// The recent list as a file holds it: one path a line.
pub fn format_recent(list: &[PathBuf]) -> String {
    list.iter().map(|p| format!("{}\n", p.display())).collect()
}

pub fn parse_recent(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verbatim_prefix_goes() {
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\C:\Users\a\b.opju")),
            PathBuf::from(r"C:\Users\a\b.opju")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\UNC\srv\share\b.opj")),
            PathBuf::from(r"\\srv\share\b.opj")
        );
        // A device path stays: it is not a drive path.
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\Volume{1}\x")),
            PathBuf::from(r"\\?\Volume{1}\x")
        );
        assert_eq!(strip_verbatim(Path::new("rel/x")), PathBuf::from("rel/x"));
    }

    #[test]
    fn recent_documents_keep_the_latest_first_once() {
        let mut l = vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
        push_recent(&mut l, PathBuf::from("c"), 3);
        assert_eq!(l, ["c", "a", "b"].map(PathBuf::from));
        push_recent(&mut l, PathBuf::from("d"), 3);
        assert_eq!(l, ["d", "c", "a"].map(PathBuf::from));
    }

    #[test]
    fn the_recent_file_round_trips() {
        let l = vec![PathBuf::from(r"C:\a b\x.opj"), PathBuf::from(r"D:\y.opju")];
        assert_eq!(parse_recent(&format_recent(&l)), l);
        assert_eq!(parse_recent("\n  \n"), Vec::<PathBuf>::new());
    }
}
