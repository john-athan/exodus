//! Damaged `.xls` files: truncated and corrupted at many offsets must be refused or read, never
//! panic, and never ask for much memory. One test only, because it counts the heap of the
//! whole process.

use exodus_import::xls;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

/// The resident size of this process in KiB, from `ps` (no unsafe code, no dependency).
fn rss_kib() -> Option<usize> {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// A small deterministic generator, so a failure repeats.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn truncated_and_corrupted_files_never_panic_or_balloon() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let names = [
        "mixed.xls",
        "epoch1904.xls",
        "DateFormats.xls",
        "StringFormulas.xls",
        "TwoSheetsOneHidden.xls",
        "testEXCEL_95.xls",
        "password.xls",
        "xor-encryption-abc.xls",
    ];
    // The long one is cut and flipped less often: each read of it takes longer.
    let long = std::fs::read(dir.join("longsst.xls")).unwrap();
    let mut files: Vec<(Vec<u8>, usize)> = names
        .iter()
        .map(|n| (std::fs::read(dir.join(n)).unwrap(), 600))
        .collect();
    files.push((long, 150));
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut ok, mut refused) = (0usize, 0usize);
    // A thread samples the resident size while the files are read.
    let base = rss_kib().unwrap_or(0);
    let peak = Arc::new(AtomicUsize::new(base));
    let stop = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (peak, stop) = (peak.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Relaxed) {
                if let Some(k) = rss_kib() {
                    peak.fetch_max(k, Relaxed);
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        })
    };
    for (bytes, rounds) in &files {
        let mut count = |r: Result<exodus_import::xlsx::XBook, String>| match r {
            Ok(_) => ok += 1,
            Err(e) => {
                assert!(!e.is_empty());
                refused += 1;
            }
        };
        // Cut at many lengths.
        for i in 0..*rounds {
            let n = (rng.next() as usize) % (bytes.len() + 1);
            count(xls::read(&bytes[..n], 100_000));
            let _ = i;
        }
        // One to eight bytes changed, from the header (where the sizes are) to the end; half
        // of the rounds put the damage into the first 1.5 KB.
        for i in 0..*rounds {
            let mut b = bytes.clone();
            for _ in 0..=(rng.next() % 8) {
                let span = if i % 2 == 0 {
                    b.len().min(1536)
                } else {
                    b.len()
                };
                let at = (rng.next() as usize) % span;
                b[at] = match rng.next() % 3 {
                    0 => 0xFF,
                    1 => 0,
                    _ => rng.next() as u8,
                };
            }
            count(xls::read(&b, 100_000));
        }
    }
    stop.store(true, Relaxed);
    let _ = watcher.join();
    let used = peak.load(Relaxed).saturating_sub(base) >> 10;
    println!("ok {ok}, refused {refused}, peak growth {used} MiB");
    assert!(refused > 100 && ok > 100, "{ok} {refused}");
    // Fixtures are under 150 KB, so a read that owes the file's own size a few times over is
    // fine, hundreds of megabytes is a missing bound.
    assert!(used < 100, "resident size grew by {used} MiB");
}
