//! Writes the thumbnail Origin stored for each window of an `.opju` file as
//! `<outdir>/<NNN>_<window>.png` (NNN counts from 000 in file order) and prints one line per
//! image: index, size, window, file name. Usage: thumbs <file.opju> <outdir>
fn safe(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    let s = s.trim_matches('.');
    if s.is_empty() {
        "window".into()
    } else {
        s.into()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, out] = args.as_slice() else {
        eprintln!("usage: thumbs <file.opju> <outdir>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(file).expect("read the file");
    let thumbs = match ordinate_opj::read_thumbnails(&bytes) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("thumbs: {file}: {e}");
            std::process::exit(1);
        }
    };
    std::fs::create_dir_all(out).expect("create the output folder");
    for (k, (name, png)) in thumbs.iter().enumerate() {
        let f = format!("{k:03}_{}.png", safe(name));
        std::fs::write(std::path::Path::new(out).join(&f), png).expect("write a thumbnail");
        println!("{k:03}\t{}\t{name}\ttail record\t{f}", png.len());
    }
}
