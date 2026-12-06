//! Prints our decoding in the canonical line format of tools/oracle_dump.cpp, so the two can
//! be diffed. Test tool: see tools/oracle.sh.

use ordinate_model::{Cell, ColumnData, Folder, Window};
use ordinate_opj::records::{AnnotationRec, Block2};
use ordinate_opj::{CodePage, RecordFile, read_project};
use std::collections::HashMap;

/// Shown titles of the near sides (`XB`, `YL`) by graph name and layer. Liborigin prints these
/// (`formatAxis[0].label`); the model keeps the title of the side the axis is drawn on, which
/// is the far side for the second layer of a double-Y graph.
type NearTitles = HashMap<(String, usize), (String, String)>;

fn near_titles(bytes: &[u8]) -> NearTitles {
    fn walk(list: &[AnnotationRec], out: &mut (String, String)) {
        for a in list {
            if let Block2::Group { members, .. } = &a.block2 {
                walk(members, out);
                continue;
            }
            let h = &a.header.payload;
            if h.len() <= 0x46 {
                continue;
            }
            let name = CodePage::Windows1252.decode_cstr(&h[0x46..h.len().min(0x46 + 41)]);
            // 0x32 at 0x28 marks a title that is not shown (as the decoder reads it).
            if h.get(0x28) == Some(&0x32) {
                continue;
            }
            let Block2::Data(r) = &a.block2 else { continue };
            let text = CodePage::Windows1252.decode_cstr(&r.payload);
            match name.as_str() {
                "XB" => out.0 = text,
                "YL" => out.1 = text,
                _ => {}
            }
        }
    }
    let mut map = NearTitles::new();
    let Ok(rf) = RecordFile::parse(bytes) else {
        return map;
    };
    for w in &rf.windows {
        let h = &w.header.payload;
        if h.len() < 3 {
            continue;
        }
        let name = CodePage::Windows1252.decode_cstr(&h[2..h.len().min(27)]);
        for (li, l) in w.layers.iter().enumerate() {
            let mut t = (String::new(), String::new());
            walk(&l.annotations, &mut t);
            map.insert((name.clone(), li), t);
        }
    }
    map
}

struct Hash(u64);
impl Hash {
    fn byte(&mut self, b: u8) {
        self.0 ^= u64::from(b);
        self.0 = self.0.wrapping_mul(1_099_511_628_211);
    }
    fn num(&mut self, d: f64) {
        self.byte(b'N');
        for b in d.to_bits().to_le_bytes() {
            self.byte(b);
        }
    }
    fn text(&mut self, s: &str) {
        self.byte(b'S');
        for b in enc(s) {
            self.byte(b);
        }
        self.byte(0);
    }
}

fn enc(s: &str) -> Vec<u8> {
    CodePage::Windows1252
        .encode(s)
        .expect("decoded from cp1252, encodes back")
}

fn esc(s: &str) -> String {
    let mut o = String::new();
    for b in enc(s) {
        match b {
            b'\\' => o.push_str("\\\\"),
            0x20..=0x7e => o.push(b as char),
            _ => o.push_str(&format!("\\x{b:02x}")),
        }
    }
    o
}

fn desig(d: ordinate_model::Designation) -> &'static str {
    use ordinate_model::Designation::*;
    match d {
        X => "X",
        Y => "Y",
        Z => "Z",
        XError => "XE",
        YError => "YE",
        Label => "L",
        Disregard => "N",
    }
}

fn walk(f: &Folder, path: &str, full: bool, titles: &NearTitles) {
    let here = format!("{path}/{}", f.name);
    println!("TREE\t{}\tfolder", esc(&here));
    for w in &f.windows {
        match w {
            Window::Workbook(b) => {
                println!("TREE\t{}/{}\tbook", esc(&here), esc(&b.name));
                let used: Vec<_> = b.sheets.iter().filter(|s| !s.columns.is_empty()).collect();
                println!("BOOK\t{}\t{}\t{}", esc(&b.name), esc(&b.label), used.len());
                for (i, s) in used.into_iter().enumerate() {
                    let sn = if b.sheets.iter().filter(|s| !s.columns.is_empty()).count() > 1 {
                        esc(&s.name)
                    } else {
                        String::new()
                    };
                    println!("SHEET\t{}\t{}\t{}", esc(&b.name), i, sn);
                    let mut order = String::new();
                    for c in &s.columns {
                        let mut h = Hash(1_469_598_103_934_665_603);
                        let mut cells: Vec<String> = Vec::new();
                        let count;
                        let add_n = |h: &mut Hash, d: f64, cells: &mut Vec<String>| {
                            h.num(d);
                            cells.push(format!("N{:016x}", d.to_bits()));
                        };
                        match &c.data {
                            ColumnData::Numeric(v) => {
                                count = v.len();
                                for &d in v {
                                    add_n(&mut h, d, &mut cells);
                                }
                            }
                            ColumnData::Text(v) => {
                                count = v.len();
                                for t in v {
                                    h.text(t);
                                    cells.push(format!("S{}", esc(t)));
                                }
                            }
                            ColumnData::Mixed(v) => {
                                count = v.len();
                                for cell in v {
                                    match cell {
                                        Cell::Number(d) => add_n(&mut h, *d, &mut cells),
                                        Cell::Text(t) => {
                                            h.text(t);
                                            cells.push(format!("S{}", esc(t)));
                                        }
                                        Cell::Empty => {
                                            h.text("");
                                            cells.push("S".into());
                                        }
                                    }
                                }
                            }
                        }
                        println!(
                            "COL\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:016x}",
                            esc(&b.name),
                            i,
                            esc(&c.name),
                            desig(c.designation),
                            esc(&c.long_name),
                            esc(&c.units),
                            esc(&c.comments),
                            count,
                            h.0
                        );
                        if full {
                            for (r, cell) in cells.iter().enumerate() {
                                println!(
                                    "CELL\t{}\t{}\t{}\t{}\t{}",
                                    esc(&b.name),
                                    i,
                                    esc(&c.name),
                                    r,
                                    cell
                                );
                            }
                        }
                        order.push_str(&c.name);
                        order.push(',');
                    }
                    println!("ORDER\t{}\t{}\t{}", esc(&b.name), i, esc(&order));
                }
            }
            Window::Matrix(m) => {
                println!("TREE\t{}/{}\tmatrix", esc(&here), esc(&m.name));
                println!(
                    "MATRIX\t{}\t{}\t{}",
                    esc(&m.name),
                    esc(&m.label),
                    m.sheets.len()
                );
                for (i, s) in m.sheets.iter().enumerate() {
                    let mut h = Hash(1_469_598_103_934_665_603);
                    for &d in &s.values {
                        h.num(d);
                    }
                    let sn = if m.sheets.len() > 1 {
                        esc(&s.name)
                    } else {
                        String::new()
                    };
                    println!(
                        "MSHEET\t{}\t{}\t{}\t{}\t{}\t{}\t{:016x}\t{:016x}\t{:016x}\t{:016x}\t{:016x}",
                        esc(&m.name),
                        i,
                        sn,
                        s.rows,
                        s.columns,
                        s.values.len(),
                        h.0,
                        s.x.0.to_bits(),
                        s.x.1.to_bits(),
                        s.y.0.to_bits(),
                        s.y.1.to_bits()
                    );
                }
            }
            Window::Note(n) => {
                println!("TREE\t{}/{}\tnote", esc(&here), esc(&n.name));
                println!("NOTE\t{}\t{}", esc(&n.name), esc(&n.text));
            }
            Window::Graph(g) => {
                println!("TREE\t{}/{}\tgraph", esc(&here), esc(&g.name));
                println!(
                    "GRAPH\t{}\t{}\t{}\t{:016x}\t{:016x}",
                    esc(&g.name),
                    esc(&g.label),
                    g.layers.len(),
                    g.width.to_bits(),
                    g.height.to_bits()
                );
                for (l, ly) in g.layers.iter().enumerate() {
                    let (xt, yt) = titles
                        .get(&(g.name.clone(), l))
                        .cloned()
                        .unwrap_or_default();
                    let code = |s: ordinate_model::Scale| {
                        use ordinate_model::Scale::*;
                        match s {
                            Linear => 0,
                            Log10 => 1,
                            Probability => 2,
                            Reciprocal => 4,
                            Ln => 7,
                            Log2 => 8,
                        }
                    };
                    println!(
                        "LAYER\t{}\t{}\t{:016x}\t{:016x}\t{}\t{:016x}\t{:016x}\t{}\t{}\t{:016x}\t{:016x}\t{:016x}\t{:016x}\t{}\t{}",
                        esc(&g.name),
                        l,
                        ly.x.from.to_bits(),
                        ly.x.to.to_bits(),
                        code(ly.x.scale),
                        ly.y.from.to_bits(),
                        ly.y.to.to_bits(),
                        code(ly.y.scale),
                        ly.plots.len(),
                        ly.frame.x.to_bits(),
                        ly.frame.y.to_bits(),
                        ly.frame.width.to_bits(),
                        ly.frame.height.to_bits(),
                        esc(&xt),
                        esc(&yt)
                    );
                    for (c, p) in ly.plots.iter().enumerate() {
                        use ordinate_model::PlotKind::*;
                        let ty = match p.kind {
                            Line => 200,
                            Scatter => 201,
                            LineSymbol => 202,
                            Column => 203,
                            Area => 204,
                            Box => 206,
                            StackedColumn => 213,
                            StackedArea => 214,
                            Bar => 215,
                            ColorMap => 226,
                        };
                        let xb = p.x.as_ref().map_or(String::new(), |x| x.book.clone());
                        let xc = p.x.as_ref().map_or(String::new(), |x| x.column.clone());
                        println!(
                            "CURVE\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                            esc(&g.name),
                            l,
                            c,
                            ty,
                            esc(&p.y.book),
                            esc(&p.y.column),
                            esc(&xb),
                            esc(&xc)
                        );
                    }
                }
            }
        }
    }
    for s in &f.folders {
        walk(s, &here, full, titles);
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let full = args.first().is_some_and(|a| a == "--full");
    if full {
        args.remove(0);
    }
    for p in args {
        let bytes = std::fs::read(&p).expect("read");
        match read_project(&bytes) {
            Ok(d) => {
                // The folder tree is printed with a leading "/" so the root has the path "/Name".
                walk(&d.project.root, "", full, &near_titles(&bytes));
            }
            Err(e) => {
                println!("ERROR\t{e}");
                std::process::exit(1);
            }
        }
    }
}
