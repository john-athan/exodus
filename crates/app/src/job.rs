//! A result computed off the thread that draws, for the statistics panel and the previews of
//! Process and Peaks. One result at a time: computed at once when small, on a thread when not.
//! While a thread runs, a newer request waits for it, so typing or a dragged selection does
//! not start one per step. Where there are no threads (the browser) the work runs in place.

use exodus_model::host::Instant;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

pub struct Job<K, T> {
    value: Option<(K, T)>,
    running: Option<(K, Instant, Receiver<T>)>,
    /// How long the last finished computation took, in milliseconds.
    pub took_ms: f64,
}

impl<K, T> Default for Job<K, T> {
    fn default() -> Self {
        Job {
            value: None,
            running: None,
            took_ms: 0.0,
        }
    }
}

impl<K: Clone + PartialEq, T: Send + 'static> Job<K, T> {
    /// The value for `key`, or `None` while it is computed. `make` copies what the work needs.
    pub fn get<F: FnOnce() -> T + Send + 'static>(
        &mut self,
        key: &K,
        large: bool,
        make: impl FnOnce() -> F,
    ) -> Option<&T> {
        self.poll();
        let have = self.value.as_ref().is_some_and(|v| v.0 == *key);
        if !have && self.running.is_none() {
            let work = make();
            let start = Instant::now();
            if large && exodus_model::host::threads() > 1 {
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    // The window may be gone by now; then nobody wants the result.
                    let _ = tx.send(work());
                });
                self.running = Some((key.clone(), start, rx));
            } else {
                self.value = Some((key.clone(), work()));
                self.took_ms = start.elapsed().as_secs_f64() * 1000.0;
            }
        }
        self.fresh(key)
    }

    /// The result of input `key`, if that is what has been computed.
    pub fn fresh(&self, key: &K) -> Option<&T> {
        self.value.as_ref().filter(|v| v.0 == *key).map(|v| &v.1)
    }

    /// The last value computed, for whatever key.
    pub fn last(&self) -> Option<&T> {
        self.value.as_ref().map(|v| &v.1)
    }

    pub fn pending(&self) -> bool {
        self.running.is_some()
    }

    /// Takes a finished thread's result. Returns whether the window has to redraw.
    pub fn poll(&mut self) -> bool {
        let Some((_, _, rx)) = &self.running else {
            return false;
        };
        match rx.try_recv() {
            Ok(v) => {
                self.finish(Some(v));
                true
            }
            Err(TryRecvError::Empty) => false,
            // The thread died: its panic is on stderr. Forget it, so the panel says so.
            Err(TryRecvError::Disconnected) => {
                self.finish(None);
                true
            }
        }
    }

    fn finish(&mut self, value: Option<T>) {
        if let (Some((key, start, _)), Some(v)) = (self.running.take(), value) {
            self.value = Some((key, v));
            self.took_ms = start.elapsed().as_secs_f64() * 1000.0;
        }
    }

    /// Drops what is held, so nothing keyed by a tree row outlives a renumbering.
    pub fn clear(&mut self) {
        *self = Job::default();
    }

    /// Waits for the thread (scripts and tests).
    pub fn wait(&mut self) {
        if let Some((_, _, rx)) = &self.running {
            let v = rx.recv().ok();
            self.finish(v);
        }
    }
}
