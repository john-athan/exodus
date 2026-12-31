//! Headless export: every graph of a project as SVG or PNG, with timings.

use crate::platform::{CoreTextMetrics, render_png};
use crate::rows;
use exodus_model::Severity;
use exodus_model::host::Instant;
use exodus_plot::{ProjectData, layout_with_warnings, to_svg};
use exodus_scene::Color;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Svg,
    Png,
}

fn file_stem(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// How a message is announced on the command line, which lists every one of them.
pub fn word(severity: Severity) -> &'static str {
    match severity {
        Severity::Gap => "warning",
        Severity::Note => "note",
        Severity::Trace => "trace",
    }
}

pub fn run(file: &str, dir: &str, format: Format) -> i32 {
    let t0 = Instant::now();
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("exodus: cannot read {file}: {e}");
            return 1;
        }
    };
    let t_read = t0.elapsed();
    let decoded = match exodus_opj::read_project(&bytes) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("exodus: cannot read {file}: {e}");
            return 1;
        }
    };
    let t_decode = t0.elapsed();
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("exodus: cannot create {dir}: {e}");
        return 1;
    }
    for w in &decoded.warnings {
        eprintln!(
            "{}: {}: {} (offset {})",
            word(w.severity),
            w.subject,
            w.message,
            w.offset
        );
    }
    let project = &decoded.project;
    let data = ProjectData::from_project(project);
    let metrics = CoreTextMetrics::new();
    let graphs = rows::graphs(project);
    let (mut ok, mut failed) = (0usize, 0usize);
    let mut layout_time = std::time::Duration::ZERO;
    let mut render_time = std::time::Duration::ZERO;
    for (n, g) in graphs.iter().enumerate() {
        let t = Instant::now();
        let laid = layout_with_warnings(g, &data, &metrics);
        layout_time += t.elapsed();
        let mut layout = match laid {
            Ok(l) => l,
            Err(e) => {
                eprintln!("FAILED {}: {e}", g.name);
                failed += 1;
                continue;
            }
        };
        for w in &layout.warnings {
            eprintln!(
                "{}: {}: {}: {}",
                word(w.severity),
                g.name,
                w.context,
                w.message
            );
        }
        let t = Instant::now();
        let base = format!("{:03}_{}", n + 1, file_stem(&g.name));
        let (path, out) = match format {
            Format::Svg => (
                format!("{base}.svg"),
                Ok(to_svg(&layout.scene).into_bytes()),
            ),
            Format::Png => {
                if layout.scene.background.is_none() {
                    layout.scene.background = Some(Color::WHITE);
                }
                (format!("{base}.png"), render_png(&layout.scene, 2.0))
            }
        };
        render_time += t.elapsed();
        match out {
            Ok(bytes) => match std::fs::write(Path::new(dir).join(&path), bytes) {
                Ok(()) => ok += 1,
                Err(e) => {
                    eprintln!("FAILED {path}: {e}");
                    failed += 1;
                }
            },
            Err(e) => {
                eprintln!("FAILED {}: {e}", g.name);
                failed += 1;
            }
        }
    }
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    eprintln!(
        "{ok} graphs written, {failed} failed, {} warnings from the reader; read {:.1} ms, decode {:.1} ms, layout {:.1} ms, {} {:.1} ms, total {:.1} ms",
        decoded
            .warnings
            .iter()
            .filter(|w| w.severity == Severity::Gap)
            .count(),
        ms(t_read),
        ms(t_decode - t_read),
        ms(layout_time),
        if format == Format::Svg {
            "svg"
        } else {
            "render+png"
        },
        ms(render_time),
        ms(t0.elapsed()),
    );
    i32::from(failed > 0)
}
