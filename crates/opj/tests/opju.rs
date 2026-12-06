//! `.opju` reading: corpus measurement (read only, skipped when the corpus is absent) and
//! crafted files for every bound on a size, count or level read from a file.

use ordinate_model::ColumnData;
use ordinate_opj::{ErrorKind, Framing, Opj, Opju, OpjuFraming, Skip};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn corpus_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("ORDINATE_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    if dir.is_none() {
        if std::env::var("ORDINATE_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("ORDINATE_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        eprintln!("corpus absent: skipping (set ORDINATE_CORPUS)");
    }
    dir
}

fn opju_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for d in [dir.to_path_buf(), dir.join("reader-tests")] {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("opju"))
                {
                    v.push(p);
                }
            }
        }
    }
    v.sort();
    v
}

#[test]
fn corpus_measurement() {
    let Some(dir) = corpus_dir() else { return };
    let mut files = opju_files(&dir);
    // Private research data: named only by this variable, read in place, nothing printed from it.
    let private = std::env::var_os("ORDINATE_PRIVATE_OPJU").map(PathBuf::from);
    if let Some(p) = private.filter(|p| p.is_file()) {
        files.push(p);
    }
    let (mut opened, mut decoded, mut cells, mut records) = (0, 0usize, 0usize, 0usize);
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut kinds: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut no_marker = 0;
    for p in &files {
        let b = std::fs::read(p).unwrap();
        let o = Opju::parse(&b).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert!(o.to_bytes() == b, "{} does not round trip", p.display());
        opened += 1;
        for c in o.columns() {
            assert!(!c.name.is_empty());
            records += 1;
            match &c.data {
                Ok(d) => {
                    let (n, kind) = match d {
                        ColumnData::Numeric(v) => (v.len(), "numeric"),
                        ColumnData::Text(v) => (v.len(), "text"),
                        ColumnData::Mixed(v) => (v.len(), "mixed"),
                    };
                    assert_eq!(n, c.rows as usize);
                    decoded += 1;
                    cells += n;
                    *kinds.entry(kind).or_default() += 1;
                }
                Err(s) => {
                    if *s == Skip::NoEndMarker {
                        no_marker += 1;
                    }
                    *skipped.entry(s.reason()).or_default() += 1;
                }
            }
        }
    }
    eprintln!("opju corpus: {opened} files opened, {records} column records");
    eprintln!("  decoded {decoded} columns ({cells} cells): {kinds:?}");
    for (r, n) in &skipped {
        eprintln!("  skipped {n:5}  {r}");
    }
    assert!(opened > 0 && decoded > 0);
    // the self-check: a complete known layout always ends on `ce fa`
    assert_eq!(no_marker, 0, "a decoded layout did not end on ce fa");
}

#[test]
fn wavelength_column_is_190_to_1100() {
    let Some(dir) = corpus_dir() else { return };
    let f = opju_files(&dir)
        .into_iter()
        .find(|p| {
            p.file_name().is_some_and(|n| {
                n.to_string_lossy()
                    .starts_with("15485514__Abs_Spectrum_of_LAB_in_c-hex")
            })
        })
        .expect("the wavelength file is in the corpus");
    let o = Opju::parse(&std::fs::read(f).unwrap()).unwrap();
    let c = &o.columns()[0];
    assert_eq!(c.name, "Book1_A");
    let Ok(ColumnData::Numeric(v)) = &c.data else {
        panic!("not decoded: {:?}", c.data)
    };
    let want: Vec<f64> = (190..=1100).map(f64::from).collect();
    assert_eq!(v, &want);
    assert_eq!(v.len(), 911);
}

/// The corpus file whose name starts with `prefix`, parsed; `None` without a corpus.
fn corpus_file(prefix: &str) -> Option<Opju> {
    let dir = corpus_dir()?;
    let f = opju_files(&dir)
        .into_iter()
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(prefix))
        })
        .unwrap_or_else(|| panic!("{prefix} is in the corpus"));
    Some(Opju::parse(&std::fs::read(f).unwrap()).unwrap())
}

fn numeric<'a>(o: &'a Opju, name: &str) -> &'a [f64] {
    let c = o
        .columns()
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no column {name}"));
    match &c.data {
        Ok(ColumnData::Numeric(v)) => {
            assert_eq!(v.len(), c.rows as usize);
            v
        }
        other => panic!("{name} not numeric: {other:?}"),
    }
}

fn is_missing(v: f64) -> bool {
    v.to_bits() == ordinate_model::MISSING.to_bits()
}

/// Single cells (`00 00 <value code>`): the fitted Tm 70.0302925682178 stands in the
/// parameter column as an 8-byte value code, and the fit curve column, FPC coded, holds the
/// same 64 bits. The rows after the three values are empty texts, read as missing.
#[test]
fn single_cells_carry_the_same_bits_as_fpc() {
    let Some(o) = corpus_file("10056580__Gtf2b_Pdpr_Prpf19-2_Tm_data_truncated_and_fit") else {
        return;
    };
    let params = numeric(&o, "Book4A_F@4");
    let curve = numeric(&o, "Book4A_E@3");
    assert_eq!(params.len(), 17);
    assert_eq!(params[2].to_bits(), 0x4051_81F0_503D_73AB);
    assert_eq!(curve[52].to_bits(), params[2].to_bits());
    assert!(params[3..].iter().all(|&v| is_missing(v)));
}

/// Repeated cells: a 12-bit detector saturates at 4095, and the column stores those rows as
/// two repeat runs (6 and 4 cells) between FPC pieces of 79, 120 and 81 values.
#[test]
fn repeat_runs_hold_the_saturated_value() {
    let Some(o) = corpus_file("11043571__Figure_3.opju") else {
        return;
    };
    let v = numeric(&o, "Book1_C");
    assert_eq!(v.len(), 290);
    assert_eq!(v[79..85], [4095.0; 6]);
    assert_eq!(v[205..209], [4095.0; 4]);
    assert_ne!(v[78], 4095.0);
    assert_ne!(v[85], 4095.0);
    assert!(
        v.iter()
            .all(|&x| x.fract() == 0.0 && (0.0..=4095.0).contains(&x))
    );
}

/// `0x64` is +0.0 and `0x65` the missing value: each run follows an FPC cell that holds the
/// same value (the encoder does not pull the run's first equal cell into it).
#[test]
fn zero_and_missing_codes() {
    if let Some(o) = corpus_file("12706180__Data_Access_-_Stability_Paper") {
        let v = numeric(&o, "XPS24hours1_I");
        assert_eq!(v[63].to_bits(), 0, "FPC +0.0");
        assert!(v[64..70].iter().all(|x| x.to_bits() == 0), "0x64 run");
    }
    if let Some(o) = corpus_file("14780459__Transport_Data") {
        let v = numeric(&o, "A15kOe_L");
        assert!(is_missing(v[2]), "FPC missing value");
        assert!(is_missing(v[3]), "0x65 run");
    }
    // a column whose header says no row is used: every cell is 0x65
    if let Some(o) = corpus_file("13879849__UV-Vis") {
        let v = numeric(&o, "Book1_C");
        assert_eq!(v.len(), 30);
        assert!(v.iter().all(|&x| is_missing(x)));
    }
}

/// Text cells: a fit report's link column holds 11 `cell://` strings, then 14 empty cells.
#[test]
fn text_cells() {
    let Some(o) = corpus_file("10056580__Gtf2b_Pdpr_Prpf19-2_Tm_data_truncated_and_fit") else {
        return;
    };
    let c = o.columns().iter().find(|c| c.name == "Book1_C@2").unwrap();
    let Ok(ColumnData::Text(t)) = &c.data else {
        panic!("not text: {:?}", c.data)
    };
    assert_eq!(t.len(), 25);
    assert_eq!(t[0], "cell://Notes.Description");
    assert_eq!(t[1], "cell://Notes.UserName");
    assert_eq!(t[10], "cell://Notes.DataFilter");
    assert!(t[11..].iter().all(String::is_empty));
}

/// An empty single text cell (`01 00 00`) before an FPC segment: the column stays numeric with
/// a missing first row, 304 values, and 17 empty rows.
#[test]
fn empty_text_cell_in_a_numeric_column() {
    let Some(o) = corpus_file("11043571__Figure_2.opju") else {
        return;
    };
    let v = numeric(&o, "Book1_A");
    assert_eq!(v.len(), 322);
    assert!(is_missing(v[0]));
    assert!(v[1..305].iter().all(|&x| !is_missing(x)));
    assert!(v[305..].iter().all(|&x| is_missing(x)));
}

/// The global header of an `.opju` is the `.opj` global header: the version double sits at
/// the same offset.
#[test]
fn global_header_reads_like_opj() {
    let Some(dir) = corpus_dir() else { return };
    let mut checked = 0;
    for p in opju_files(&dir) {
        let o = Opju::parse(&std::fs::read(&p).unwrap()).unwrap();
        let g = o.global_header();
        assert!(g.len() >= 0x23, "{}", p.display());
        let d = f64::from_le_bytes(g[0x1B..0x23].try_into().unwrap());
        assert!(
            (8.0..20.0).contains(&d),
            "{}: version double {d}",
            p.display()
        );
        checked += 1;
    }
    assert!(checked > 0);
}

/// Canonical re-encoding of every record head decodes to the same bytes; how often it is also
/// identical to the stored bytes is measured.
#[test]
fn framing_round_trips_every_record() {
    let Some(dir) = corpus_dir() else { return };
    let f = OpjuFraming;
    let (mut n, mut same) = (0usize, 0usize);
    for p in opju_files(&dir) {
        let o = Opju::parse(&std::fs::read(&p).unwrap()).unwrap();
        let block = o.block();
        let base = o.block_offset();
        for c in o.columns() {
            let at = c.offset - base;
            let (size, p1) = f.read_size(block, at).unwrap();
            let (payload, next) = f.read_body(block, p1, size).unwrap();
            let mut out = Vec::new();
            f.write_size(size, &mut out);
            f.write_body(&payload, &mut out);
            let (size2, q1) = f.read_size(&out, 0).unwrap();
            let (payload2, _) = f.read_body(&out, q1, size2).unwrap();
            assert_eq!(payload, payload2, "{} {}", p.display(), c.name);
            n += 1;
            if out[..] == block[at..next] {
                same += 1;
            }
        }
    }
    eprintln!("canonical encoder equals the stored bytes for {same} of {n} record heads");
}

// ---- crafted files ----

fn file_with_block(block: &[u8]) -> Vec<u8> {
    let mut b = b"CPYUA 4.3551 171\n".to_vec();
    b.push(2);
    b.extend_from_slice(b"ab");
    b.push(b'\n');
    b.extend_from_slice(b"PrvwOPJU");
    b.extend_from_slice(&(block.len() as u64).to_le_bytes());
    b.extend_from_slice(block);
    b.extend_from_slice(b"rest");
    b
}

fn global_block() -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&0x30u32.to_le_bytes());
    v.push(b'\n');
    v.extend_from_slice(&[0u8; 0x30]);
    v.push(b'\n');
    v.extend_from_slice(&[0, 0, 0, 0, b'\n']);
    v
}

#[test]
fn block_size_beyond_the_file_is_an_error() {
    let mut b = file_with_block(&global_block());
    let at = b.windows(8).position(|w| w == b"PrvwOPJU").unwrap() + 8;
    b[at..at + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    let e = Opju::parse(&b).unwrap_err();
    assert!(matches!(e.kind, ErrorKind::Value(_)), "{e}");
}

#[test]
fn truncated_layouts_are_errors() {
    let b = file_with_block(&global_block());
    for cut in [0, 5, 17, 18, 20, 21, 25, 40] {
        assert!(Opju::parse(&b[..cut]).is_err(), "cut at {cut}");
    }
    assert!(Opju::parse(b"CPYA 4.2878 724#\n").is_err());
}

#[test]
fn minimal_file_round_trips_and_keeps_the_rest() {
    let b = file_with_block(&global_block());
    let o = Opju::parse(&b).unwrap();
    assert_eq!(o.to_bytes(), b);
    assert_eq!(o.rest(), b"rest");
    assert_eq!(o.preamble(), b"ab");
    assert!(o.columns().is_empty());
}

/// A column record: a 0x80 byte header named `Book1_A`, a final run of 32 zeros, a trailer
/// that announces `announced_len` bytes of blob, then the blob.
fn column_record(blob: &[u8], announced_len: u64, rows: u32) -> Vec<u8> {
    let mut header = vec![0u8; 0x7F];
    header[0x19..0x1D].copy_from_slice(&rows.to_le_bytes());
    header[0x58..0x5F].copy_from_slice(b"Book1_A");
    let mut tokens = vec![0x7F];
    tokens.extend_from_slice(&header);
    tokens.push(0x80 | 29);
    // `80 <varint LL>`: 129 tokens take two bytes.
    let ll = tokens.len();
    let mut v = vec![0x80, (ll as u8 & 0x7F) | 0x80, (ll >> 7) as u8];
    v.extend_from_slice(&tokens);
    v.push(24);
    v.extend_from_slice(&24u64.to_le_bytes());
    v.extend_from_slice(&announced_len.to_le_bytes());
    v.extend_from_slice(&[0; 8]);
    v.push(b'\n');
    v.extend_from_slice(blob);
    v
}

fn good_blob() -> Vec<u8> {
    // rows 2: one FPC segment of 2 values at level 12, both predicted exactly as 0.0
    vec![
        0x05, 0x02, 0xFF, 0xFF, 0x02, 0x00, 0x03, 12, 0x00, 0xCE, 0xFA,
    ]
}

#[test]
fn a_crafted_column_decodes() {
    let blob = good_blob();
    let mut block = global_block();
    block.extend(column_record(&blob, blob.len() as u64, 2));
    let o = Opju::parse(&file_with_block(&block)).unwrap();
    let c = &o.columns()[0];
    assert_eq!(c.name, "Book1_A");
    assert_eq!(c.data, Ok(ColumnData::Numeric(vec![0.0, 0.0])));
}

/// A `PrvwOPJU` field of 0 (build 195 files without a thumbnail table): the record stream runs
/// to the end of the file, and the bytes stay as they were.
#[test]
fn a_zero_preview_field_reads_the_stream_to_the_end() {
    let blob = good_blob();
    let mut block = global_block();
    block.extend(column_record(&blob, blob.len() as u64, 2));
    let mut b = file_with_block(&block);
    let at = b.windows(8).position(|w| w == b"PrvwOPJU").unwrap() + 8;
    b[at..at + 8].fill(0);
    let o = Opju::parse(&b).unwrap();
    assert_eq!(o.columns().len(), 1);
    assert_eq!(o.columns()[0].data, Ok(ColumnData::Numeric(vec![0.0, 0.0])));
    assert!(o.rest().is_empty(), "the stream takes the rest of the file");
    assert_eq!(o.to_bytes(), b);
}

#[test]
fn announced_blob_length_beyond_the_block_is_not_a_record() {
    let blob = good_blob();
    let mut block = global_block();
    block.extend(column_record(&blob, u64::MAX, 2));
    let o = Opju::parse(&file_with_block(&block)).unwrap();
    assert!(o.columns().is_empty());
    assert!(!o.warnings().is_empty(), "the bytes are reported");
}

#[test]
fn announced_blob_length_that_disagrees_is_a_skip() {
    let mut blob = good_blob();
    blob.extend([0, 0xCE, 0xFA]); // a second end marker inside the announced length
    let mut block = global_block();
    block.extend(column_record(&blob, blob.len() as u64, 2));
    let o = Opju::parse(&file_with_block(&block)).unwrap();
    assert!(matches!(
        o.columns()[0].data,
        Err(Skip::LengthMismatch { .. })
    ));
}

#[test]
fn fpc_level_and_row_bounds_hold_inside_a_file() {
    for (blob, rows, want) in [
        (
            vec![0x05, 2, 0xFF, 0xFF, 2, 0, 3, 0, 0, 0xCE, 0xFA],
            2,
            "FPC",
        ),
        (
            vec![0x05, 2, 0xFF, 0xFF, 2, 0, 3, 25, 0, 0xCE, 0xFA],
            2,
            "FPC",
        ),
        (good_blob(), 3, "row count"),
        (
            vec![0x05, 0x80, 0x80, 0x80, 0x80, 0x80, 0x20, 0xCE, 0xFA],
            2,
            "decoder limit",
        ),
    ] {
        let mut block = global_block();
        block.extend(column_record(&blob, blob.len() as u64, rows));
        let o = Opju::parse(&file_with_block(&block)).unwrap();
        let s = o.columns()[0].data.clone().unwrap_err();
        assert!(s.reason().contains(want), "{s}");
    }
}

#[test]
fn token_span_bounds() {
    let f = OpjuFraming;
    // a literal run that crosses the end of the span
    assert!(f.read_size(&[0x80, 0x03, 0x7F, 1, 2, 0x80, 0], 0).is_err());
    // a span that does not end in a zero-run token
    assert!(f.read_size(&[0x80, 0x02, 0x01, 0x07, 0x00], 0).is_err());
    // a tail other than 0 or 24 literals
    assert!(
        f.read_size(&[0x80, 0x01, 0x80, 0x05, 1, 2, 3, 4, 5], 0)
            .is_err()
    );
    // a span longer than the input
    assert!(f.read_size(&[0x80, 0xFF, 0x00], 0).is_err());
    // a header that is nothing but zeros round trips
    let mut out = Vec::new();
    f.write_body(&[0u8; 130], &mut out);
    let (n, p) = f.read_size(&out, 0).unwrap();
    assert_eq!(f.read_body(&out, p, n).unwrap().0, vec![0u8; 130]);
}

#[test]
fn an_opju_is_not_an_opj() {
    assert!(Opj::parse(&file_with_block(&global_block())).is_err());
}

/// One parse gives what `read_project` and `read_placements` give, for `.opj` and `.opju`.
#[test]
fn read_project_file_is_both_reads_in_one() {
    let Some(dir) = corpus_dir() else { return };
    let mut files = opju_files(&dir).into_iter().step_by(10).collect::<Vec<_>>();
    files.push(dir.join("reader-tests/labplot__origin8_test_workbook.opj"));
    for p in files.iter().filter(|p| p.is_file()) {
        let b = std::fs::read(p).unwrap();
        let (Ok(d), Ok(pl)) = (
            ordinate_opj::read_project(&b),
            ordinate_opj::read_placements(&b),
        ) else {
            assert!(ordinate_opj::read_project_file(&b).is_err());
            continue;
        };
        let f = ordinate_opj::read_project_file(&b).unwrap();
        assert_eq!(
            format!("{:?}", f.decoded),
            format!("{d:?}"),
            "{}",
            p.display()
        );
        assert_eq!(f.placements, pl, "{}", p.display());
    }
}
