//! Analysis report trees: what a cell link such as `cell://[Book14]FitLinear1!Parameters.Intercept.Value+Error`
//! points at.
//!
//! Origin keeps the result of an analysis (a fit's notes, parameters and statistics) as an XML
//! tree, `<OriginStorage ...><Calculation AnalysisName=".." Label="Linear Fit (16/02/2023 15:55:10)">`.
//! The report sheet shows it as cells that link into the tree; the file stores the link text
//! only (`docs/worksheet.md`, "Report links"). The tree is in the file as raw text in two
//! framings:
//!
//! * `.opj`: `u32 n`, then the XML as plain text.
//! * `.opju`: `u32 n` and the XML as a stream of runs: a control byte below `0x80` takes that
//!   many literal bytes (in practice 127 and then the rest), `0xC0 | (k - 2)` and one byte
//!   repeat that byte `k` times (`"2100"` is `"21"`, `C0 30`). Another control byte (a back
//!   reference, not read) ends what can be read.
//!
//! The report sheet is found by its label: the label (with Origin's time stamp, one second
//! resolution) is also written inside the sheet's own records, so the tree belongs to the sheet
//! whose byte range holds the label. A label found in no sheet, or in two, resolves nothing.

use crate::records::RecordFile;
use std::collections::HashMap;

/// Longest XML read from one report, a bound against a crafted length.
const MAX_XML: usize = 8 << 20;
/// Where a layer header holds its sheet name, and how long it is (`opju_project.rs`).
const SHEET_NAME_OFF: usize = 0xD2;
const SHEET_NAME_LEN: usize = 32;

/// One element of the tree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }

    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    /// The node's row label: its label, else the sub header Origin writes for a column, else
    /// its element name. A label that is a script (`?$OP:...`) keeps its result in
    /// `EscTransl`: `20425941__MDC_fits_set2` heads its columns `Peak1(0.09)` so.
    fn row_label(&self) -> String {
        if self.attr("Label").is_some_and(|l| l.starts_with('?'))
            && let Some(shown) = self.attr("EscTransl").filter(|l| !l.is_empty())
        {
            return shown.to_string();
        }
        let label = self
            .attr("Label")
            .filter(|l| !l.is_empty() && !l.starts_with('?'));
        let sub = self.attr("SubHeader0").filter(|l| !l.is_empty());
        label.or(sub).unwrap_or(&self.name).to_string()
    }
}

/// What a link resolves to.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    Text(String),
    Number(f64),
    /// A value and its standard error (`.Value+Error`).
    Pair(f64, f64),
}

/// A link into a report tree, by lower-case book and sheet name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRef {
    pub book: String,
    pub sheet: String,
    pub path: Vec<String>,
}

/// Parses `cell://[Book]Sheet!A.B.C`, `cell://Sheet!A.B` or `cell://A.B` (the sheet the link
/// sits in) when it names a node of a report tree: dot-separated names, no cell address.
/// Anything else (`cell://[Book]Sheet1!Y[4]`) is `None`.
pub fn parse_link(link: &str, own_book: &str, own_sheet: &str) -> Option<LinkRef> {
    let mut rest = link.strip_prefix("cell://")?;
    let mut book = own_book;
    if let Some(r) = rest.strip_prefix('[') {
        let (b, r) = r.split_once(']')?;
        book = b;
        rest = r;
    }
    let mut sheet = own_sheet;
    if let Some((s, r)) = rest.split_once('!') {
        sheet = s;
        rest = r;
    }
    let ident = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '+' | '-'))
    };
    let path: Vec<&str> = rest.split('.').collect();
    if path.len() < 2 || !path.iter().all(|s| ident(s)) || sheet.is_empty() || sheet.contains('"') {
        return None;
    }
    Some(LinkRef {
        book: book.to_lowercase(),
        sheet: sheet.to_lowercase(),
        path: path.iter().map(|s| s.to_string()).collect(),
    })
}

/// A short name for a report link that cannot be resolved: the sheet and the node, such as
/// `FitLinear1 \u{b7} Intercept` for `cell://[Book14]FitLinear1!Parameters.Intercept.Value+Error`.
pub fn short_form(link: &str, own_sheet: &str) -> Option<String> {
    let rest = link.strip_prefix("cell://")?;
    let rest = rest
        .strip_prefix('[')
        .map_or(rest, |r| r.split_once(']').map_or(r, |x| x.1));
    let (sheet, path) = rest.split_once('!').unwrap_or((own_sheet, rest));
    let mut segs: Vec<&str> = path.split('.').collect();
    if segs.len() < 2 {
        return None;
    }
    if matches!(
        segs.last().copied(),
        Some("row_label" | "Value+Error" | "Value" | "Error")
    ) {
        segs.pop();
    }
    let name = match segs.as_slice() {
        ["RegStats", _, stat] => *stat,
        [.., last] => *last,
        [] => return None,
    };
    Some(format!("{sheet} \u{b7} {name}"))
}

/// The report trees of a file, found by book and sheet.
#[derive(Clone, Debug, Default)]
pub struct Reports {
    sheets: HashMap<(String, String), Node>,
}

impl Reports {
    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty()
    }

    /// The tree of a sheet. Origin adds a letter to a book's name when its project is appended
    /// to one that has the name, and leaves the links as they were: `[Book6]FitPeaks12` is
    /// sheet FitPeaks12 of `Book6A` in `19114867__PL`. Taken only when no report is in a book
    /// of the written name and one such book has the sheet.
    fn sheet(&self, book: &str, sheet: &str) -> Option<&Node> {
        if let Some(t) = self.sheets.get(&(book.to_string(), sheet.to_string())) {
            return Some(t);
        }
        if self.sheets.keys().any(|k| k.0 == book) {
            return None;
        }
        let mut found = self.sheets.iter().filter(|((b, s), _)| {
            s == sheet
                && b.strip_prefix(book)
                    .is_some_and(|x| x.len() == 1 && x.as_bytes()[0].is_ascii_lowercase())
        });
        let one = found.next()?.1;
        found.next().is_none().then_some(one)
    }

    /// The value a link shows, or `None` when the file has no tree for its sheet or the tree
    /// has no such node.
    pub fn resolve(&self, link: &LinkRef) -> Option<Resolved> {
        let tree = self.sheet(&link.book, &link.sheet)?;
        let mut path = link.path.as_slice();
        let last = path.last()?.as_str();
        let special = matches!(
            last,
            "row_label" | "row_label2" | "col_label" | "Value+Error"
        );
        if special {
            path = &path[..path.len() - 1];
        }
        let mut n = tree;
        // `Parameters.Value.col_label` heads the column of every parameter's `Value`.
        let column = if last == "col_label" {
            let (name, parents) = path.split_last()?;
            path = parents;
            Some(name.as_str())
        } else {
            None
        };
        for seg in path {
            n = match n.child(seg) {
                Some(c) => c,
                // A row label names a statistic without its input column: `RegStats.SSR` is
                // the label of `RegStats.C1.SSR`.
                None if last == "row_label" => n.children.iter().find_map(|c| c.child(seg))?,
                None => return None,
            };
        }
        match last {
            "row_label" => Some(Resolved::Text(n.row_label())),
            // The second name of a row: the parameter, where the first names the data.
            "row_label2" => Some(Resolved::Text(
                n.attr("SubHeader0").unwrap_or(&n.name).to_string(),
            )),
            "col_label" => {
                let c = n.children.iter().find_map(|c| c.child(column?))?;
                Some(Resolved::Text(c.attr("Label")?.to_string()))
            }
            "Value+Error" => {
                let v = n.child("Value")?.text.trim().parse().ok()?;
                let e = n.child("Error")?.text.trim().parse().ok()?;
                Some(Resolved::Pair(v, e))
            }
            _ => {
                let t = if n.text.trim().is_empty() {
                    n.child("Value")?.text.trim()
                } else {
                    n.text.trim()
                };
                if t.is_empty() {
                    return None;
                }
                Some(match t.parse::<f64>() {
                    Ok(v) if v.is_finite() => Resolved::Number(v),
                    _ => Resolved::Text(t.to_string()),
                })
            }
        }
    }
}

/// The report trees of `.opj` or `.opju` bytes. A file that cannot be read has none.
pub fn read_reports(bytes: &[u8]) -> Reports {
    if find(bytes, b"<Calculation ", 0).is_none() {
        return Reports::default();
    }
    let Ok(rf) = crate::read_records(bytes) else {
        return Reports::default();
    };
    let calcs = calculations(bytes);
    if calcs.is_empty() {
        return Reports::default();
    }
    let layers = sheet_ranges(&rf, rf.tail_offset.min(bytes.len()));
    let keys: Vec<&[u8]> = calcs.iter().map(|c| c.0.as_bytes()).collect();
    // A sheet's byte range holds the label in its own records.
    let mut owners: Vec<Vec<&(String, String)>> = vec![Vec::new(); calcs.len()];
    each_occurrence(bytes, &keys, |k, p| {
        let i = layers.partition_point(|l| l.0 <= p);
        if let Some(l) = i.checked_sub(1).map(|i| &layers[i])
            && p < l.1
            && !owners[k].contains(&&l.2)
        {
            owners[k].push(&l.2);
        }
    });
    packed_labels(bytes, &keys, &layers, &mut owners);
    let mut out = Reports::default();
    for ((_, tree), owners) in calcs.into_iter().zip(owners) {
        if let [owner] = owners.as_slice() {
            out.sheets.entry((*owner).clone()).or_insert(tree);
        }
    }
    out
}

/// Labels of an `.opju` sheet stand in LZ4 blocks (`81`, expanded size, stored size, block),
/// where a repeated run of a label is stored as a copy: the FitPeaks12 sheet of `Book6A` in
/// `19114867__PL` holds "13:13:10" as "13:" and a copy. A label found nowhere as written is
/// searched in the blocks that hold its first bytes.
fn packed_labels<'a>(
    bytes: &[u8],
    keys: &[&[u8]],
    layers: &'a [(usize, usize, (String, String))],
    owners: &mut [Vec<&'a (String, String)>],
) {
    /// Bytes of a label that must stand as written, and how far before them a block starts.
    const HEAD: usize = 16;
    const BACK: usize = 16 << 10;
    let lost: Vec<usize> = (0..keys.len())
        .filter(|&k| owners[k].is_empty() && keys[k].len() > HEAD)
        .collect();
    if lost.is_empty() {
        return;
    }
    let heads: Vec<&[u8]> = lost.iter().map(|&k| &keys[k][..HEAD]).collect();
    let mut places = Vec::new();
    each_occurrence(bytes, &heads, |h, p| places.push((lost[h], p)));
    // Reports share their first bytes: a block is expanded once for all of them.
    let mut blocks = std::collections::HashMap::new();
    for (k, p) in places {
        let i = layers.partition_point(|l| l.0 <= p);
        let Some(l) = i.checked_sub(1).map(|i| &layers[i]) else {
            continue;
        };
        if p >= l.1 || owners[k].contains(&&l.2) {
            continue;
        }
        let block = blocks
            .entry(p)
            .or_insert_with(|| block_around(bytes, l.0.max(p.saturating_sub(BACK)), p));
        if block
            .as_ref()
            .is_some_and(|b| find(b, keys[k], 0).is_some())
        {
            owners[k].push(&l.2);
        }
    }
}

/// The nearest LZ4 block that starts at or after `from` and holds the byte at `p`, expanded.
fn block_around(bytes: &[u8], from: usize, p: usize) -> Option<Vec<u8>> {
    let varint = |at: &mut usize| -> Option<usize> {
        let mut v = 0usize;
        for shift in (0..28).step_by(7) {
            let b = *bytes.get(*at)?;
            *at += 1;
            v |= usize::from(b & 0x7F) << shift;
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    };
    (from..p)
        .rev()
        .filter(|&at| bytes[at] == 0x81)
        .find_map(|at| {
            let mut q = at + 1;
            let (want, stored) = (varint(&mut q)?, varint(&mut q)?);
            let end = q.checked_add(stored)?;
            if q > p || end <= p || stored >= want {
                return None;
            }
            crate::opju_tree::lz4(bytes.get(q..end)?, want, q).ok()
        })
}

/// Calls `found` with each key and place where it stands in `bytes`, in one pass: a file
/// holds hundreds of reports, too many to search for one after the other.
fn each_occurrence(bytes: &[u8], keys: &[&[u8]], mut found: impl FnMut(usize, usize)) {
    let pair = |a: u8, b: u8| usize::from(a) << 8 | usize::from(b);
    // The keys by their first two bytes; a key of one byte goes under every second byte.
    let mut first = vec![false; 1 << 16];
    let mut by: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for (k, key) in keys.iter().enumerate() {
        let Some(&a) = key.first() else { continue };
        let seconds = key.get(1).map_or(0..=255, |&b| b..=b);
        for b in seconds {
            first[pair(a, b)] = true;
            by.entry(pair(a, b)).or_default().push(k);
        }
    }
    for p in 0..bytes.len() {
        let at = pair(bytes[p], bytes.get(p + 1).copied().unwrap_or(0));
        if first[at] {
            for &k in &by[&at] {
                if bytes[p..].starts_with(keys[k]) {
                    found(k, p);
                }
            }
        }
    }
}

/// `(from, to, (book, sheet))` for every sheet layer of every window, by file offset, names in
/// lower case.
fn sheet_ranges(rf: &RecordFile, end: usize) -> Vec<(usize, usize, (String, String))> {
    let mut all: Vec<(usize, Option<(String, String)>)> = Vec::new();
    for w in &rf.windows {
        let book = cstr(w.header.payload.get(2..27).unwrap_or_default());
        all.push((w.header.offset, None));
        for l in &w.layers {
            let name = cstr(
                l.header
                    .payload
                    .get(SHEET_NAME_OFF..SHEET_NAME_OFF + SHEET_NAME_LEN)
                    .unwrap_or_default(),
            );
            let owner = (!name.is_empty() && !book.is_empty())
                .then(|| (book.to_lowercase(), name.to_lowercase()));
            all.push((l.header.offset, owner));
        }
    }
    all.sort_by_key(|a| a.0);
    let mut out = Vec::new();
    for (i, (from, owner)) in all.iter().enumerate() {
        let to = all.get(i + 1).map_or(end, |n| n.0);
        if let Some(o) = owner {
            out.push((*from, to, o.clone()));
        }
    }
    out
}

fn cstr(b: &[u8]) -> String {
    let b = b.split(|&c| c == 0).next().unwrap_or_default();
    String::from_utf8_lossy(b).into_owned()
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= hay.len() {
        return None;
    }
    let mut at = from;
    while let Some(p) = hay.get(at..)?.iter().position(|&b| b == needle[0]) {
        if hay[at + p..].starts_with(needle) {
            return Some(at + p);
        }
        at += p + 1;
    }
    None
}

pub(crate) fn calculations(bytes: &[u8]) -> Vec<(String, Node)> {
    const OPEN: &[u8] = b"<OriginStorage";
    let mut found: Vec<(String, Node)> = Vec::new();
    let mut clash: Vec<String> = Vec::new();
    let mut from = 0;
    while let Some(p) = find(bytes, OPEN, from) {
        from = p + 1;
        if p < 5 {
            continue;
        }
        let Some(xml) = xml_at(bytes, p) else {
            continue;
        };
        let Some(root) = parse(&xml) else { continue };
        let Some(calc) = find_calc(&root) else {
            continue;
        };
        let label = calc.attr("Label").unwrap_or_default().to_string();
        if label.is_empty() {
            continue;
        }
        match found.iter().find(|(l, _)| *l == label) {
            Some((_, t)) if !agree(t, calc) => clash.push(label),
            Some(_) => {}
            None => found.push((label, calc.clone())),
        }
    }
    found.retain(|(l, _)| !clash.contains(l));
    found
}

/// What a tree says, apart from the attributes that tell its copies apart (`UID`): the text of
/// every element with its path.
fn values(n: &Node) -> Vec<(String, String)> {
    fn go(n: &Node, path: &str, out: &mut Vec<(String, String)>) {
        let here = format!("{path}/{}", n.name);
        if !n.text.trim().is_empty() {
            out.push((here.clone(), n.text.trim().to_string()));
        }
        for c in &n.children {
            go(c, &here, out);
        }
    }
    let mut out = Vec::new();
    go(n, "", &mut out);
    out
}

/// Whether two copies of one tree give the same text wherever both have an element (one copy
/// may hold more, such as the plotted curves).
fn agree(a: &Node, b: &Node) -> bool {
    let (va, vb) = (values(a), values(b));
    va.iter().all(|(p, t)| {
        vb.iter().filter(|(q, _)| q == p).all(|(_, u)| u == t) || !vb.iter().any(|(q, _)| q == p)
    })
}

/// The XML text of the record whose `<OriginStorage` is at `p`: plain, else as runs.
fn xml_at(bytes: &[u8], p: usize) -> Option<String> {
    let n = u32::from_le_bytes(bytes.get(p - 4..p)?.try_into().ok()?) as usize;
    if n == 0 || n > MAX_XML {
        return None;
    }
    // Plain: the XML ends in the closing tag within the record, and holds no control byte.
    let room = bytes.get(p..p.saturating_add(n + 16).min(bytes.len()))?;
    if let Some(end) = find_last(room, b"</OriginStorage>") {
        let chunk = &room[..end + 16];
        if chunk
            .iter()
            .all(|&c| (c >= 0x20 && c != 0x7f) || matches!(c, b'\t' | b'\n' | b'\r'))
        {
            return Some(String::from_utf8_lossy(chunk).into_owned());
        }
    }
    let out = runs(bytes, p - 5, n)?;
    // The decoded record starts with its own length and the XML.
    let xml = out.get(4..)?;
    let end = find_last(xml, b"</OriginStorage>")?;
    Some(String::from_utf8_lossy(&xml[..end + 16]).into_owned())
}

fn find_last(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

/// Reads runs from `at` until `want` bytes are out or a control byte this reader does not
/// know comes.
fn runs(bytes: &[u8], at: usize, want: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(want.min(MAX_XML));
    let mut i = at;
    while out.len() < want {
        let c = *bytes.get(i)?;
        if c < 0x80 {
            let lit = bytes.get(i + 1..i + 1 + usize::from(c))?;
            out.extend_from_slice(lit);
            i += 1 + usize::from(c);
        } else if c >= 0xC0 {
            let b = *bytes.get(i + 1)?;
            out.extend(std::iter::repeat_n(b, usize::from(c & 0x3F) + 2));
            i += 2;
        } else {
            break;
        }
        if out.len() > MAX_XML {
            return None;
        }
    }
    (out.len() >= want.min(8)).then_some(out)
}

fn find_calc(n: &Node) -> Option<&Node> {
    if n.name == "Calculation" {
        return Some(n);
    }
    n.children.iter().find_map(find_calc)
}

/// A small XML reader: elements, attributes, text and the five entities. A tag it cannot
/// read ends the parse with what was read; `None` if no element was.
fn parse(xml: &str) -> Option<Node> {
    let b = xml.as_bytes();
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            let j = b[i..]
                .iter()
                .position(|&c| c == b'<')
                .map_or(b.len(), |p| p + i);
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&unescape(&xml[i..j]));
            }
            i = j;
            continue;
        }
        if xml[i..].starts_with("<![CDATA[") {
            let j = xml[i..].find("]]>").map_or(b.len(), |p| p + i);
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&xml[i + 9..j]);
            }
            i = (j + 3).min(b.len());
            continue;
        }
        if xml[i..].starts_with("<?") || xml[i..].starts_with("<!") {
            i = xml[i..].find('>').map_or(b.len(), |p| p + i + 1);
            continue;
        }
        if b.get(i + 1) == Some(&b'/') {
            let j = xml[i..].find('>').map_or(b.len(), |p| p + i + 1);
            if stack.len() > 1 {
                let done = stack.pop()?;
                stack.last_mut()?.children.push(done);
            }
            i = j;
            continue;
        }
        let (node, self_closing, next) = open_tag(xml, i)?;
        i = next;
        if self_closing {
            stack.last_mut()?.children.push(node);
        } else {
            stack.push(node);
        }
        if stack.len() > 256 {
            return None;
        }
    }
    while stack.len() > 1 {
        let done = stack.pop()?;
        stack.last_mut()?.children.push(done);
    }
    let root = stack.pop()?;
    root.children.into_iter().next()
}

/// The tag starting at `i` (`<name a="v" b='w'>` or `.../>`): the node, whether it is
/// self-closing, and the position after it.
fn open_tag(xml: &str, i: usize) -> Option<(Node, bool, usize)> {
    let b = xml.as_bytes();
    let mut j = i + 1;
    let start = j;
    while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' && b[j] != b'/' {
        j += 1;
    }
    let mut node = Node {
        name: xml[start..j].to_string(),
        ..Node::default()
    };
    if node.name.is_empty() {
        return None;
    }
    loop {
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        match *b.get(j)? {
            b'>' => return Some((node, false, j + 1)),
            b'/' => {
                let k = xml[j..].find('>')? + j;
                return Some((node, true, k + 1));
            }
            _ => {}
        }
        let s = j;
        while j < b.len() && b[j] != b'=' && !b[j].is_ascii_whitespace() && b[j] != b'>' {
            j += 1;
        }
        let key = xml[s..j].to_string();
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if b.get(j) != Some(&b'=') {
            return None;
        }
        j += 1;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let q = *b.get(j)?;
        if q != b'"' && q != b'\'' {
            return None;
        }
        let e = xml[j + 1..].find(q as char)? + j + 1;
        node.attrs.push((key, unescape(&xml[j + 1..e])));
        j = e + 1;
    }
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renamed_book_is_found_only_when_one_fits() {
        let node = |name: &str| Node {
            name: name.into(),
            ..Node::default()
        };
        let mut r = Reports::default();
        let key = |b: &str, s: &str| (b.to_string(), s.to_string());
        r.sheets.insert(key("book6a", "fit1"), node("a"));
        assert_eq!(r.sheet("book6", "fit1").map(|n| n.name.as_str()), Some("a"));
        assert!(r.sheet("book6", "fit2").is_none());
        r.sheets.insert(key("book6b", "fit1"), node("b"));
        assert!(r.sheet("book6", "fit1").is_none());
        r.sheets.insert(key("book6", "other"), node("c"));
        assert!(r.sheet("book6", "fit1").is_none());
    }

    const XML: &str = r#"<OriginStorage><Calculation AnalysisName="FitLinear" Label="Linear Fit (1)"><Notes Label="Notes"><Equation Label="Equation">y = Intercept + Slope*x</Equation></Notes><Parameters><Intercept Label="?$OP:A=1" SubHeader0="Intercept"><Value Label="Value">8.5</Value><Error>0.25</Error></Intercept></Parameters><RegStats><C1><RSqCOD Label="R-Square (COD)">0.9</RSqCOD></C1></RegStats></Calculation></OriginStorage>"#;

    fn reports() -> Reports {
        let root = parse(XML).unwrap();
        let calc = find_calc(&root).unwrap().clone();
        let mut r = Reports::default();
        r.sheets
            .insert(("book14".into(), "fitlinear1".into()), calc);
        r
    }

    fn get(link: &str) -> Option<Resolved> {
        let l = parse_link(link, "Book14", "Sheet1")?;
        reports().resolve(&l)
    }

    #[test]
    fn the_three_link_forms_resolve() {
        assert_eq!(
            get("cell://[Book14]FitLinear1!Notes.Equation"),
            Some(Resolved::Text("y = Intercept + Slope*x".into()))
        );
        assert_eq!(
            get("cell://[Book14]FitLinear1!Notes.Equation.row_label"),
            Some(Resolved::Text("Equation".into()))
        );
        assert_eq!(
            get("cell://[Book14]FitLinear1!Parameters.Intercept.row_label"),
            Some(Resolved::Text("Intercept".into()))
        );
        assert_eq!(
            get("cell://[Book14]FitLinear1!Parameters.Intercept.Value+Error"),
            Some(Resolved::Pair(8.5, 0.25))
        );
        assert_eq!(
            get("cell://[Book14]FitLinear1!RegStats.C1.RSqCOD"),
            Some(Resolved::Number(0.9))
        );
        assert_eq!(
            get("cell://[Book14]FitLinear1!RegStats.RSqCOD.row_label"),
            Some(Resolved::Text("R-Square (COD)".into()))
        );
        assert_eq!(get("cell://[Book14]FitLinear1!RegStats.RSqCOD"), None);
        assert_eq!(
            get("cell://[Book14]FitLinear1!Parameters.Value.col_label"),
            Some(Resolved::Text("Value".into()))
        );
        assert_eq!(get("cell://[Book14]FitLinear1!RegStats.C1.Nope"), None);
        assert_eq!(get("cell://[Other]FitLinear1!RegStats.C1.RSqCOD"), None);
    }

    #[test]
    fn an_unresolved_link_gets_a_short_form() {
        let f = |l: &str| short_form(l, "Own").unwrap();
        assert_eq!(
            f("cell://[Book14]FitLinear1!Parameters.Intercept.Value+Error"),
            "FitLinear1 \u{b7} Intercept"
        );
        assert_eq!(
            f("cell://[Book14]FitLinear1!RegStats.C1.RSqCOD"),
            "FitLinear1 \u{b7} RSqCOD"
        );
        assert_eq!(
            f("cell://[Book14]FitLinear1!Notes.Equation.row_label"),
            "FitLinear1 \u{b7} Equation"
        );
        assert_eq!(f("cell://Notes.Description"), "Own \u{b7} Description");
        assert_eq!(short_form("cell://[B]S!Y[4]", "Own"), None);
    }

    #[test]
    fn address_links_are_not_report_links() {
        assert!(parse_link("cell://[Book1]Sheet1!Y[4]", "B", "S").is_none());
        assert!(parse_link("cell://\"A, 1.0 V\"!H[7]", "B", "S").is_none());
        let own = parse_link("cell://Notes.Description", "Book1", "FitLinear1").unwrap();
        assert_eq!(
            (own.book.as_str(), own.sheet.as_str()),
            ("book1", "fitlinear1")
        );
    }

    #[test]
    fn runs_expand_literals_and_repeats() {
        // 4 bytes of length, `<a>21` then C0 '0' (two zeros), then `</a>`.
        let mut b = vec![0u8];
        b.extend_from_slice(&[0, 0, 0, 0]);
        b.extend_from_slice(b"<a>21");
        b.extend_from_slice(&[0xC0, b'0']);
        b.push(4);
        b.extend_from_slice(b"</a>");
        b[0] = 9;
        let out = runs(&b, 0, 15).unwrap();
        assert_eq!(&out[4..], b"<a>2100</a>");
    }

    #[test]
    fn a_crafted_length_is_refused() {
        let mut b = vec![0u8; 8];
        b.extend_from_slice(b"<OriginStorage>");
        b[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(xml_at(&b, 8).is_none());
    }
}
