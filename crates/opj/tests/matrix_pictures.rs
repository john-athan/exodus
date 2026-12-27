//! The pictures of image matrices in real files. Skips without the corpus.

use std::path::PathBuf;

fn corpus(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join("Downloads/opju-corpus")))?;
    let read = std::fs::read(dir.join(name)).ok();
    if read.is_none() {
        assert!(
            std::env::var_os("EXODUS_REQUIRE_CORPUS").is_none(),
            "{name} is not in the corpus"
        );
        eprintln!("corpus file {name} not found: skipped");
    }
    read
}

// Three matrices of one `.opj` hold one zero as their values and the picture `TiO2.jpg`,
// escaped, with the layer's 642 columns; one `.opju` matrix holds `S3-3.png` as it is.
#[test]
fn image_matrices_give_their_pictures() {
    for (file, names, size) in [
        (
            "17879999__TiO2 DHQ 457nm_final.opj",
            &["MBook1", "MBook2", "MBook3"][..],
            (642, 643),
        ),
        ("20995634__Fig2.opju", &["MBook1"][..], (12864, 9846)),
    ] {
        let Some(bytes) = corpus(file) else { continue };
        let names: Vec<String> = names.iter().map(ToString::to_string).collect();
        let found = exodus_opj::read_matrix_pictures(&bytes, &names).unwrap();
        assert_eq!(found.len(), names.len(), "{file}");
        for (p, name) in found.iter().zip(&names) {
            assert_eq!(
                (&p.window, p.sheet, p.width, p.height),
                (name, 0, size.0, size.1)
            );
        }
    }
}
