//! A result computed off the thread that draws, for previews. One computation runs at a
//! time and only the newest input is started next, so typing never waits and threads do not
//! pile up. In the browser there are no threads: the work runs in place.

use std::sync::mpsc::{Receiver, channel};

pub struct Job<T> {
    have: u64,
    value: Option<T>,
    running: Option<(u64, Receiver<T>)>,
    /// How long the last finished computation took, in milliseconds.
    pub took_ms: f64,
    started: Option<exodus_model::host::Instant>,
}

impl<T> Default for Job<T> {
    fn default() -> Self {
        Job {
            have: 0,
            value: None,
            running: None,
            took_ms: 0.0,
            started: None,
        }
    }
}

impl<T: Send + 'static> Job<T> {
    /// Asks for the result of input `key` (never 0). `heavy` work runs on its own thread.
    pub fn want<F: FnOnce() -> T + Send + 'static>(
        &mut self,
        key: u64,
        heavy: bool,
        make: impl FnOnce() -> F,
    ) {
        if self.have == key || self.running.is_some() {
            return;
        }
        let work = make();
        let t0 = exodus_model::host::Instant::now();
        if !heavy || cfg!(target_arch = "wasm32") {
            self.value = Some(work());
            self.have = key;
            self.took_ms = t0.elapsed().as_secs_f64() * 1000.0;
            return;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // Nobody is left to hear it when the panel was closed meanwhile.
            let _ = tx.send(work());
        });
        self.started = Some(t0);
        self.running = Some((key, rx));
    }

    fn finish(&mut self, key: u64, value: T) {
        self.value = Some(value);
        self.have = key;
        if let Some(t0) = self.started.take() {
            self.took_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        self.running = None;
    }

    /// Takes a finished result; true when there is a new one.
    pub fn poll(&mut self) -> bool {
        let Some((key, rx)) = &self.running else {
            return false;
        };
        let key = *key;
        match rx.try_recv() {
            Ok(v) => {
                self.finish(key, v);
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.running = None;
                false
            }
        }
    }

    /// Waits for what is running (scripts).
    pub fn wait(&mut self) {
        if let Some((key, rx)) = &self.running {
            let key = *key;
            match rx.recv() {
                Ok(v) => self.finish(key, v),
                Err(_) => self.running = None,
            }
        }
    }

    pub fn pending(&self) -> bool {
        self.running.is_some()
    }

    /// The newest result, whether or not it still fits the input.
    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    /// The result of input `key`, if that is what has been computed.
    pub fn fresh(&self, key: u64) -> Option<&T> {
        self.value.as_ref().filter(|_| self.have == key)
    }
}
