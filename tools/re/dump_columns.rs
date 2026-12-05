// Dump every column record of the public corpus, one line per column:
// file, name, rows, status (num, text, mixed or the skip reason), header hex, blob hex,
// record offset. The input of blobs.py, layout.py and truth.py.
// Build it outside the repo: a scratch cargo package whose dependencies are
// ordinate-opj and ordinate-model by path, this file as its src/main.rs. Run it under
// memcap.sh: dump <corpus dir> <out.tsv>. It reads only the corpus folder, never the
// private file.
use ordinate_opj::Opju;
use std::io::Write;
fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let out = std::env::args().nth(2).unwrap();
    let mut f = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
    let mut files = vec![];
    for d in [dir.clone(), format!("{dir}/reader-tests")] {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("opju")) { files.push(p); }
        }
    }
    files.sort();
    for p in files {
        let b = std::fs::read(&p).unwrap();
        let o = Opju::parse(&b).unwrap();
        let fname = p.file_name().unwrap().to_string_lossy().to_string();
        for c in o.columns() {
            let blob = &b[c.blob_offset..c.blob_offset + c.blob_len];
            let st = match &c.data { Ok(d) => match d { ordinate_model::ColumnData::Numeric(_) => "num".to_string(), ordinate_model::ColumnData::Text(_) => "text".to_string(), _ => "mixed".to_string() }, Err(s) => s.reason().to_string() };
            writeln!(f, "{}\t{}\t{}\t{}\t{}\t{}\t{}", fname, c.name, c.rows, st, hex(&c.header), hex(blob), c.offset).unwrap();
        }
    }
}
