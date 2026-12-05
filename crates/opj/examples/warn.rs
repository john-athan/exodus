//! Lists what the decoder left out of the model, per file. Usage: warn FILE...
fn main() {
    for p in std::env::args().skip(1) {
        let bytes = std::fs::read(&p).expect("read");
        match ordinate_opj::read_project(&bytes) {
            Ok(d) => {
                for w in &d.warnings {
                    println!("{p}: 0x{:x} [{}] {}", w.offset, w.subject, w.message);
                }
            }
            Err(e) => println!("{p}: ERROR {e}"),
        }
    }
}
