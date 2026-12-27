//! Work split over the processor's cores, row by row.

/// Calls `f(row, out_row)` for every row of `out`, a row-major grid `width` wide, on as many
/// threads as there are cores. The web build has no threads and works through the rows in turn.
pub(crate) fn rows<T: Send>(out: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let width = width.max(1);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let height = out.len() / width;
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        if threads > 1 && out.len() > 40_000 {
            // More pieces than threads: a slow core does not hold up the rest.
            let chunk = height.div_ceil(threads * 4).max(1);
            let pieces = std::sync::Mutex::new(out.chunks_mut(chunk * width).enumerate());
            std::thread::scope(|s| {
                for _ in 0..threads {
                    s.spawn(|| {
                        loop {
                            let next = pieces.lock().ok().and_then(|mut p| p.next());
                            let Some((i, piece)) = next else { break };
                            for (j, row) in piece.chunks_mut(width).enumerate() {
                                f(i * chunk + j, row);
                            }
                        }
                    });
                }
            });
            return;
        }
    }
    for (r, row) in out.chunks_mut(width).enumerate() {
        f(r, row);
    }
}

/// The columns of a row-major grid as the rows of its transpose.
pub(crate) fn transpose<T: Copy + Send + Sync + Default>(
    data: &[T],
    width: usize,
    height: usize,
) -> Vec<T> {
    let mut out = vec![T::default(); data.len()];
    rows(&mut out, height, |column, row| {
        for (r, v) in row.iter_mut().enumerate().take(height) {
            *v = data[r * width + column];
        }
    });
    out
}
