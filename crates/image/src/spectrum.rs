//! The two-dimensional Fourier power spectrum.

use exodus_signal::fft::{Complex, fft};

use crate::par;
use crate::{Error, Image, present};

/// `|F(u, v)|^2 / N^2` with `N` the number of pixels, so that the value at zero frequency is the
/// square of the mean and the whole spectrum sums to the mean square. Zero frequency stands at
/// column `width / 2`, row `height / 2`; the positions are frequencies in cycles per axis unit.
/// Every pixel needs a value. No window is applied.
pub fn power_spectrum(img: &Image) -> Result<Image, Error> {
    let missing = img.data.iter().filter(|&&v| !present(v)).count();
    if missing > 0 {
        return Err(Error::Missing(missing));
    }
    let (w, h) = (img.width, img.height);
    let mut rows: Vec<Complex> = img.data.iter().map(|&v| Complex::new(v, 0.0)).collect();
    let lines = |data: &mut Vec<Complex>, width: usize| {
        par::rows(data, width, |_, row| {
            let mut line = row.to_vec();
            fft(&mut line);
            row.copy_from_slice(&line);
        });
    };
    lines(&mut rows, w);
    let mut columns = par::transpose(&rows, w, h);
    drop(rows);
    lines(&mut columns, h);
    let n = (w * h) as f64;
    let mut data = vec![0.0; w * h];
    par::rows(&mut data, w, |r, row| {
        let v = (r + h - h / 2) % h;
        for (c, out) in row.iter_mut().enumerate() {
            let u = (c + w - w / 2) % w;
            *out = columns[u * h + v].norm_sqr() / (n * n);
        }
    });
    let span = |len: usize, step: f64| {
        let df = 1.0 / (len as f64 * step.abs());
        let first = -((len / 2) as f64) * df;
        (first, first + (len.max(2) - 1) as f64 * df)
    };
    Ok(Image {
        width: w,
        height: h,
        data,
        x: span(w, img.step_x()),
        y: span(h, img.step_y()),
    })
}
