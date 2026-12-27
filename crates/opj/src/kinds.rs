//! The file name extensions Origin gives the files this crate reads: projects, and single
//! windows saved on their own. A window file is a project of one window (with the workbooks a
//! graph plots from), in the same container: `CPYA` or `CPYUA` on the first line
//! (`docs/format/window-files.md`).

/// Projects and single-window files. An extension ending in `u` is a `CPYUA` file.
pub const EXTENSIONS: [&str; 8] = ["opj", "opju", "ogg", "oggu", "ogw", "ogwu", "ogm", "ogmu"];

/// Extensions other formats use (Ogg audio and video), so no system should be told that
/// Exodus is their default program.
pub const SHARED_EXTENSIONS: [&str; 2] = ["ogg", "ogm"];

/// Whether `name` ends in an extension whose texts are UTF-8 (`.opju` and its window forms).
pub fn unicode_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower
        .rsplit_once('.')
        .is_some_and(|(_, e)| e.ends_with('u') && EXTENSIONS.contains(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_by_extension() {
        assert!(unicode_name("a.opju") && unicode_name("A.OGWU") && unicode_name("x.oggu"));
        assert!(!unicode_name("a.opj") && !unicode_name("a.ogg") && !unicode_name("menu"));
    }
}
