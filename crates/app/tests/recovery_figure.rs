//! Figure edits in the journal: a session that is killed after finishing a figure is restored,
//! and saves the bytes the uninterrupted session saves.

#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

fn run(dir: &Path, corpus: &Path, name: &str, script: &str) -> (ExitStatus, String) {
    let path = dir.join(format!("{name}.txt"));
    std::fs::write(&path, script).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_exodus"))
        .arg("--script")
        .arg(corpus)
        .arg(&path)
        .arg(dir)
        .env("EXODUS_CORPUS", corpus.parent().unwrap())
        .output()
        .unwrap();
    (
        out.status,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Box style, a drawn arrow, a text's colour, box and turn, the layer's width, a journal page
/// width and a tick label angle, with one step undone and redone.
const EDITS: &str = "click tree:merge_graph
click shape:0
click obj:color:1
click obj:width:+
click obj:fill:3
click obj:dash:1
key a
drag page:0.30,0.30 page:0.45,0.42
click obj:color:2
click page:0.375,0.36
drag page:0.375,0.36 page:0.45,0.40
key backspace
menu Undo
click axis:x
click axfmt:angle+
click text:0
click obj:color:1
click obj:outline
click obj:rotate
menu LayerAndPage
click obj:field:w
type 120
key return
click obj:page:174
menu Undo
menu Redo
click tree:Graph1
click axis:x
click axfmt:line:1
click axfmt:width+
click axfmt:numbers:3
click axfmt:titlecolor:2
";

/// Error bar colour, width and cap.
const MARKS: &str = "click tree:Graph1
click 1277 319
click style:tab
click style:colorof:errors
click style:swatch:2
click style:err+
click style:cap+
";

/// Another Y column and another place in the draw order.
const COLUMNS: &str = "click tree:Graph1
click 1277 319
click style:tab
click style:col+:1
click style:back
";

/// A plot on a second Y axis and an inset with one step undone and redone. (A new graph would
/// carry the time it was saved, so its bytes differ between two sessions.)
const LAYERS: &str = "click tree:Graph1
rclick pt:0.5
choose \"Plot on a Second Y Axis\"
click tree:Graph2
rclick page:0.45,0.45
choose \"Add Inset\"
menu Undo
menu Redo
";

#[test]
fn killed_layer_edits_are_restored_byte_for_byte() {
    restored("layers", "22871430__6.opju", LAYERS);
}

#[test]
fn killed_column_edits_are_restored_byte_for_byte() {
    restored("columns", "22871430__6.opju", COLUMNS);
}

#[test]
fn killed_figure_edits_are_restored_byte_for_byte() {
    restored("figure", "22871430__6.opju", EDITS);
}

#[test]
fn killed_mark_edits_are_restored_byte_for_byte() {
    restored("marks", "14707916__Figure_5b._Stability_data.opju", MARKS);
}

fn restored(tag: &str, file: &str, edits: &str) {
    let dir = std::env::var_os("EXODUS_CORPUS").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join("Downloads/opju-corpus")
        },
        PathBuf::from,
    );
    let corpus = dir.join(file);
    if !corpus.exists() {
        eprintln!("corpus absent: skipping");
        return;
    }
    let out = std::env::temp_dir().join(format!("exodus-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    let open = format!("view grid\nsize 1440 900\nopen corpus:{file}\n");
    let journal = "recovery $DIR/journals\n";
    // Taking back a saved step is an unsaved change until Redo.
    let save = |to: &str| {
        format!(
            "filesaveas\npanel $DIR/{to}\nexpect \"Saved\"\nmenu Undo\n\
             expect edited true asks true\nmenu Redo\nexpect edited false asks false\n"
        )
    };
    let (status, log) = run(
        &out,
        &corpus,
        "whole",
        &format!("{open}{edits}{}", save("a.opju")),
    );
    assert!(status.success(), "{log}");
    let (status, log) = run(
        &out,
        &corpus,
        "edit",
        &format!("{open}{journal}{edits}crash\n"),
    );
    assert_eq!(status.signal(), Some(9), "{log}");
    let (status, log) = run(
        &out,
        &corpus,
        "restore",
        &format!(
            "{open}{journal}expect \"Exodus closed before\"\nbutton Restore\n\
             expect \"Restored\"\n{}",
            save("b.opju")
        ),
    );
    assert!(status.success(), "{log}");
    assert!(!log.contains("could not"), "{log}");
    let (a, b) = (
        std::fs::read(out.join("a.opju")).unwrap(),
        std::fs::read(out.join("b.opju")).unwrap(),
    );
    assert!(a == b, "the restored session saves other bytes\n{log}");
    std::fs::remove_dir_all(&out).unwrap();
}
