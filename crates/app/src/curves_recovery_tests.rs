//! The analysis steps (Process, a spectrum with its graph, Peaks) across a crash and a save.

use std::path::Path;

/// The steps of a session on one corpus file.
struct Session {
    file: &'static str,
    steps: &'static str,
}

const OPJ: Session = Session {
    file: "5004700__3._Figure_4BC.opj",
    steps: "\
click tree:grownoSDS
click trace:0,0
click panel:process
click cu:op:0
settle
click cu:apply
settle
click tree:GROWMG1655noS
click head:1
click cu:process
click cu:op:7
click cu:onto:1
settle
click cu:apply
settle
click tree:grownoSDS
click trace:0,0
click panel:peaks
settle
click 774 286
settle
click cu:apply
settle
click tree:GROWMG1655noS
selsheet 3 0
click cell:1,1
key right cmd
key left
key left
key left
click head:33
click cu:process
click cu:op:12
settle
click cu:apply
settle
",
};

const OPJU: Session = Session {
    file: "17948755__Material_characterization.opju",
    steps: "\
click tree:Figure3d
click trace:0,0
click panel:process
click cu:op:0
settle
click cu:apply
settle
click tree:RamanSpectros
click head:1
click cu:process
click cu:op:7
click cu:onto:1
settle
click cu:apply
settle
click tree:Figure3d
click trace:0,0
click panel:peaks
settle
click cu:apply
settle
click tree:RamanSpectros
selsheet 3 0
size 1440 900
click cell:1,1
key right
key right
key right
key right
key right
key right
key right
click head:8
click cu:process
click cu:op:12
settle
click cu:apply
settle
",
};

/// Runs `script` on a fresh copy of the session's file in `dir`; every line must succeed.
fn run(dir: &Path, source: &Path, ext: &str, script: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let file = dir.join(format!("in.{ext}"));
    std::fs::copy(source, &file).unwrap();
    let text = format!("motion off\nview grid\nsize 1440 900\nopen $DIR/in.{ext}\n{script}");
    let lines = dir.join("script.txt");
    std::fs::write(&lines, text).unwrap();
    let code = crate::script::run(
        &file.to_string_lossy(),
        &lines.to_string_lossy(),
        &dir.to_string_lossy(),
    );
    assert_eq!(code, 0, "see {}", dir.join("log.txt").display());
}

/// A creation or change time of a window: a Julian day as a double.
fn is_time(bytes: &[u8], at: usize) -> bool {
    (at.saturating_sub(7)..=at).any(|start| {
        bytes
            .get(start..start + 8)
            .and_then(|b| b.try_into().ok())
            .map(f64::from_le_bytes)
            .is_some_and(|v| (2_400_000.0..2_500_000.0).contains(&v))
    })
}

#[test]
fn a_restored_session_saves_the_bytes_of_the_uninterrupted_one() {
    let Some(corpus) = std::env::var_os("EXODUS_CORPUS") else {
        return;
    };
    for (s, ext) in [(&OPJ, "opj"), (&OPJU, "opju")] {
        let source = Path::new(&corpus).join(s.file);
        if !source.exists() {
            continue;
        }
        let root = std::env::temp_dir().join(format!(
            "exodus-curves-recovery-{ext}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let save =
            format!("filesaveas\npanel $DIR/out.{ext}\nexpect out.{ext} edited false\nstate\n");
        let whole = root.join("whole");
        run(&whole, &source, ext, &format!("{}{save}", s.steps));
        let crashed = root.join("crashed");
        let script = format!(
            "recovery $DIR/journals\n{}reopen\nrecovery $DIR/journals\nbutton Restore\n\
             expect Restored 4 changes\n{save}",
            s.steps
        );
        run(&crashed, &source, ext, &script);
        let a = std::fs::read(whole.join(format!("out.{ext}"))).unwrap();
        let b = std::fs::read(crashed.join(format!("out.{ext}"))).unwrap();
        assert_eq!(a.len(), b.len(), "{ext}");
        let other: Vec<usize> = (0..a.len())
            .filter(|&i| a[i] != b[i] && !(is_time(&a, i) && is_time(&b, i)))
            .collect();
        assert!(other.is_empty(), "{ext}: {other:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
