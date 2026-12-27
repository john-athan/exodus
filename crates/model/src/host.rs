//! What the platform decides and the code below it must not assume: a clock, and how many
//! threads there are.
//!
//! On every target but the web this is `std`: the real `Instant`, the machine's threads. A
//! WebAssembly page (`wasm32-unknown-unknown`) has no threads, and `Instant::now()` panics
//! there, so the code asks here instead, and the web layer hands over the browser's clock
//! once at start ([`set_clock`]). Nothing else in the workspace forks by target for these.

use std::sync::OnceLock;

/// The clock the web layer registers: seconds on a monotonic clock.
static CLOCK: OnceLock<fn() -> f64> = OnceLock::new();

/// Registers the clock [`Instant`] reads on a target without `std::time::Instant`.
pub fn set_clock(clock: fn() -> f64) {
    let _ = CLOCK.set(clock);
}

/// A registered wall clock, in seconds since 1970.
static WALL: OnceLock<fn() -> f64> = OnceLock::new();

/// Registers the clock [`unix_secs`] reads: the web layer's, as that target has no
/// `std::time::SystemTime`, or a fixed one in a test that compares written files byte for byte.
pub fn set_wall_clock(clock: fn() -> f64) {
    let _ = WALL.set(clock);
}

/// Seconds since 1970-01-01 UTC by the registered clock, else the system's (zero if that is
/// before 1970, or on the web with none registered).
pub fn unix_secs() -> f64 {
    if let Some(clock) = WALL.get() {
        return clock();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64())
    }
    #[cfg(target_arch = "wasm32")]
    {
        0.0
    }
}

/// `std::time::Instant` where it works.
#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;

/// A point on the registered clock (zero before one is registered).
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Instant(f64);

#[cfg(target_arch = "wasm32")]
impl Instant {
    pub fn now() -> Instant {
        Instant(CLOCK.get().map_or(0.0, |c| c()))
    }

    pub fn elapsed(&self) -> std::time::Duration {
        Instant::now().duration_since(*self)
    }

    pub fn duration_since(&self, earlier: Instant) -> std::time::Duration {
        std::time::Duration::from_secs_f64((self.0 - earlier.0).max(0.0))
    }
}

/// How many threads work may be spread over: the machine's, and one on the web.
pub fn threads() -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    }
    #[cfg(target_arch = "wasm32")]
    {
        1
    }
}

/// Runs `a` and `b`, side by side where there are threads, one after the other where not. A
/// side that panics on a thread gives its default, as the reads of a project always did: what
/// it was to compute is then missing, and the project still opens.
pub fn join<A: Send + Default, B: Send + Default>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::scope(|s| {
            let ha = s.spawn(a);
            let hb = s.spawn(b);
            (ha.join().unwrap_or_default(), hb.join().unwrap_or_default())
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let ra = a();
        (ra, b())
    }
}

/// Runs `a` on a thread of its own beside `b` on this one, where there are threads; a panic of
/// either reaches the caller. For work whose result has no harmless default, or (`b`) cannot
/// move between threads.
pub fn beside<A: Send, B>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B) -> (A, B) {
    if threads() < 2 {
        let ra = a();
        return (ra, b());
    }
    std::thread::scope(|s| {
        let ha = s.spawn(a);
        let rb = b();
        match ha.join() {
            Ok(ra) => (ra, rb),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

/// Runs `work` on `n` threads (`n` calls, each looping on shared state until none is left),
/// or once on the calling thread where there are none.
pub fn workers(n: usize, work: impl Fn() + Sync) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::scope(|sc| {
            for _ in 0..n.max(1) {
                sc.spawn(&work);
            }
        });
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = n;
        work();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_returns_both_results_and_workers_run_the_work() {
        assert_eq!(join(|| 1, || String::from("b")), (1, "b".to_string()));
        let hits = std::sync::atomic::AtomicUsize::new(0);
        workers(3, || {
            hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        assert!(hits.into_inner() >= 1);
        assert!(threads() >= 1);
        let t = Instant::now();
        assert!(t.elapsed() < std::time::Duration::from_secs(60));
    }
}
