//! The real thing: the process is killed (SIGKILL) in the middle of a session, and the next
//! one restores what was typed.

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

/// The log lines that show what the window holds.
fn cells(log: &str) -> Vec<&str> {
    log.lines().filter(|l| l.contains(" row ")).collect()
}

#[test]
fn a_killed_session_is_restored() {
    let dir = std::env::var_os("EXODUS_CORPUS").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join("Downloads/opju-corpus")
        },
        PathBuf::from,
    );
    let corpus = dir.join("10715905__Fig2b.opju");
    if !corpus.exists() {
        eprintln!("corpus absent: skipping");
        return;
    }
    let out = std::env::temp_dir().join(format!("exodus-kill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let head = "open corpus:10715905__Fig2b.opju\nrecovery $DIR/journals\n";
    let look = "click treerow:3\nclick cell:0,0\ncol 3 0 0 3\ncol 3 0 1 3\ntree\n";
    let (status, before) = run(
        &out,
        &corpus,
        "edit",
        &format!(
            "{head}click treerow:3\nclick cell:2,1\ntype 4242\\r17\\r\nrclick head:1\n\
             choose \"Plot As > Scatter\"\n{look}crash\n"
        ),
    );
    assert_eq!(status.signal(), Some(9), "{before}");
    let (status, after) = run(
        &out,
        &corpus,
        "restore",
        &format!("{head}expect \"Exodus closed before 3 changes\"\nbutton Restore\n{look}"),
    );
    assert!(status.success(), "{after}");
    assert!(!cells(&before).is_empty(), "{before}");
    assert_eq!(cells(&before), cells(&after), "{before}\n{after}");
    assert!(after.contains("Graph Graph2"), "{after}");
    std::fs::remove_dir_all(&out).unwrap();
}

/// Undone until nothing is unsaved, done again, killed: the step is still there.
#[test]
fn a_step_undone_and_done_again_survives_a_kill() {
    let dir = std::env::var_os("EXODUS_CORPUS").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join("Downloads/opju-corpus")
        },
        PathBuf::from,
    );
    let corpus = dir.join("14016517__rhodamine_diffusion1.opju");
    if !corpus.exists() {
        eprintln!("corpus absent: skipping");
        return;
    }
    let out = std::env::temp_dir().join(format!("exodus-kill-redo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let head = "open corpus:14016517__rhodamine_diffusion1.opju\nrecovery $DIR/journals\n";
    let (status, log) = run(
        &out,
        &corpus,
        "redo",
        &format!("{head}menu NewFolder\ntype Archive\nkey return\nmenu Undo\nmenu Redo\ncrash\n"),
    );
    assert_eq!(status.signal(), Some(9), "{log}");
    let (status, log) = run(
        &out,
        &corpus,
        "restore",
        &format!("{head}button Restore\ntree\nexpect \"Folder Archive\"\n"),
    );
    assert!(status.success(), "{log}");
    std::fs::remove_dir_all(&out).unwrap();
}
