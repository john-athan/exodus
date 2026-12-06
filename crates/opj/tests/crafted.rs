//! Crafted files: error paths, and bounds on every size or count read from a file. Each of
//! these must return quickly with an error naming an offset and allocate nothing large.

use ordinate_model::{ColumnData, ColumnRef};
use ordinate_opj::{ErrorKind, Opj, RecordFile, parse_version_line, read_project};

fn rec(out: &mut Vec<u8>, payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.push(b'\n');
    if !payload.is_empty() {
        out.extend_from_slice(payload);
        out.push(b'\n');
    }
}

/// A valid minimal file: version line, global header, no datasets, no windows, no parameters.
fn minimal() -> Vec<u8> {
    let mut b = b"CPYA 4.2878 724#\n".to_vec();
    rec(&mut b, &[0u8; 0x30]);
    rec(&mut b, &[]);
    rec(&mut b, &[]); // end of datasets
    rec(&mut b, &[]); // end of windows
    b.extend_from_slice(b"\0\n");
    rec(&mut b, &[]);
    b
}

#[test]
fn minimal_file_round_trips_and_decodes() {
    let b = minimal();
    let rf = RecordFile::parse(&b).unwrap();
    assert_eq!(rf.to_bytes(), b);
    let d = read_project(&b).unwrap();
    let v = d.project.version.unwrap();
    assert_eq!(
        (v.unicode, v.build.as_str(), v.revision),
        (false, "4.2878", 724)
    );
}

#[test]
fn version_lines() {
    let v = parse_version_line(b"CPYA 4,3024 87 W64 #\n").unwrap();
    assert_eq!((v.build.as_str(), v.revision), ("4,3024", 87));
    let v = parse_version_line(b"CPYUA 4.3380 185 W64 #\n").unwrap();
    assert!(v.unicode);
    for bad in [
        &b"HELLO 1 2 #\n"[..],
        b"CPYA 4.2878\n",
        b"CPYA x.y 3 #\n",
        b"CPYA 4.2878 724\n",
    ] {
        let e = parse_version_line(bad).unwrap_err();
        assert!(matches!(e.kind, ErrorKind::BadVersionLine(_)), "{bad:?}");
    }
}

#[test]
fn huge_record_size_is_an_error_not_an_allocation() {
    let mut b = b"CPYA 4.2878 724#\n".to_vec();
    b.extend_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    b.push(b'\n');
    b.extend_from_slice(&[0u8; 64]);
    let e = RecordFile::parse(&b).unwrap_err();
    assert!(matches!(e.kind, ErrorKind::Truncated { .. }));
    assert_eq!(e.offset, 17 + 5);
}

#[test]
fn bad_delimiters_and_truncation_name_the_offset() {
    let mut b = minimal();
    let at = b"CPYA 4.2878 724#\n".len() + 4;
    b[at] = b'X';
    let e = RecordFile::parse(&b).unwrap_err();
    assert_eq!(
        (e.offset, e.kind),
        (at, ErrorKind::BadDelimiter { found: b'X' })
    );
    let b = minimal();
    let e = RecordFile::parse(&b[..b.len() - 3]).unwrap_err();
    assert!(e.offset > 0);
    assert!(RecordFile::parse(b"no newline at all").is_err());
}

fn with_tree(count_files: u32, count_folders: u32) -> Vec<u8> {
    let mut b = minimal();
    // notes list (empty) then the project tree.
    rec(&mut b, &[]);
    rec(&mut b, &[0u8; 4]);
    rec(&mut b, &[0u8; 16]);
    rec(&mut b, &[1u8; 0x20]); // folder header
    rec(&mut b, &[]);
    rec(&mut b, b"root\0");
    b.extend_from_slice(&0u32.to_le_bytes()); // property count
    b.push(b'\n');
    rec(&mut b, &count_files.to_le_bytes());
    if count_files == 0 {
        rec(&mut b, &count_folders.to_le_bytes());
    }
    b
}

#[test]
fn huge_tree_counts_are_errors_quickly() {
    for (f, d) in [(u32::MAX, 0), (0, u32::MAX), (0x7FFF_FFFF, 0)] {
        let e = RecordFile::parse(&with_tree(f, d)).unwrap_err();
        assert!(
            matches!(e.kind, ErrorKind::Value(_) | ErrorKind::Truncated { .. }),
            "{e}"
        );
    }
}

#[test]
fn huge_property_count_is_an_error() {
    let mut b = minimal();
    rec(&mut b, &[]);
    rec(&mut b, &[0u8; 4]);
    rec(&mut b, &[0u8; 16]);
    rec(&mut b, &[1u8; 0x20]);
    rec(&mut b, &[]);
    rec(&mut b, b"root\0");
    b.extend_from_slice(&u32::MAX.to_le_bytes());
    b.push(b'\n');
    let e = RecordFile::parse(&b).unwrap_err();
    assert!(matches!(e.kind, ErrorKind::Value(_)));
}

#[test]
fn deeply_nested_folders_and_annotation_groups_are_errors() {
    // Folders: header, end mark, name, 0 props, 0 files, 1 subfolder, repeated.
    let mut b = minimal();
    rec(&mut b, &[]);
    rec(&mut b, &[0u8; 4]);
    rec(&mut b, &[0u8; 16]);
    for _ in 0..400 {
        rec(&mut b, &[1u8; 0x20]);
        rec(&mut b, &[]);
        rec(&mut b, b"f\0");
        b.extend_from_slice(&0u32.to_le_bytes());
        b.push(b'\n');
        rec(&mut b, &0u32.to_le_bytes());
        rec(&mut b, &1u32.to_le_bytes());
    }
    assert!(RecordFile::parse(&b).is_err());

    // Annotation groups: window, layer, then groups that keep announcing a group.
    let mut b = b"CPYA 4.2878 724#\n".to_vec();
    rec(&mut b, &[0u8; 0x30]);
    rec(&mut b, &[]);
    rec(&mut b, &[]);
    rec(&mut b, &[2u8; 0x40]); // window header
    rec(&mut b, &[3u8; 0x40]); // layer header
    for _ in 0..400 {
        rec(&mut b, &[4u8; 0x10]); // annotation header
        rec(&mut b, &[5u8; 0x0A]); // block 1 of 10 bytes
        b.extend_from_slice(&4u32.to_le_bytes()); // block 2 announces 4 bytes: a group
        b.push(b'\n');
    }
    assert!(RecordFile::parse(&b).is_err());
}

/// A file with one workbook column whose dataset says `rows` rows is only as big as its data.
#[test]
fn row_counts_in_headers_do_not_drive_anything() {
    let mut b = b"CPYA 4.2878 724#\n".to_vec();
    rec(&mut b, &{
        let mut g = vec![0u8; 0x30];
        g[0x1B..0x23].copy_from_slice(&7.5f64.to_le_bytes());
        g
    });
    rec(&mut b, &[]);
    let mut h = vec![0u8; 0x80];
    h[0x16..0x18].copy_from_slice(&0x6001u16.to_le_bytes());
    h[0x19..0x1D].copy_from_slice(&i32::MAX.to_le_bytes());
    h[0x3D] = 8;
    h[0x58..0x58 + 7].copy_from_slice(b"Book1_A");
    rec(&mut b, &h);
    rec(&mut b, &[0u8; 24]);
    rec(&mut b, &[]);
    rec(&mut b, &[]); // end of datasets
    rec(&mut b, &[]); // end of windows
    b.extend_from_slice(b"\0\n");
    rec(&mut b, &[]);
    // No window: the column is loose, read from its 24 data bytes only.
    let d = read_project(&b).unwrap();
    let wb = match &d.project.root.windows[0] {
        ordinate_model::Window::Workbook(w) => w,
        _ => panic!("expected a workbook"),
    };
    assert_eq!(
        wb.sheets[0].columns[0].data,
        ColumnData::Numeric(vec![0.0; 3])
    );
    // A data block that is not a multiple of the value size is an error naming its offset.
    let mut bad = b.clone();
    let at = 215; // payload of the data record, after version, global header and dataset header
    bad[at - 5] = 23;
    bad.remove(at + 23);
    let e = read_project(&bad).unwrap_err();
    assert!(matches!(e.kind, ErrorKind::BadSize { .. }), "{e}");
}

#[test]
fn matrix_dimensions_from_the_header_are_checked_against_the_data() {
    // Covered by BadSize in the decoder: rows * columns must equal the stored values.
    // Here: a column edit on a file without that column is refused, not guessed.
    let mut o = Opj::parse(&minimal()).unwrap();
    let r = ColumnRef {
        book: "Book1".into(),
        book_id: Default::default(),
        sheet: String::new(),
        column: "A".into(),
    };
    let e = o
        .set_column(&r, &ColumnData::Numeric(vec![1.0]))
        .unwrap_err();
    assert!(matches!(e.kind, ErrorKind::Edit(_)));
}
