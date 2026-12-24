//! Slow work says how far it is, so that nobody takes it for stuck.

use std::io::Write;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Work that ends sooner than this says nothing.
const QUIET: Duration = Duration::from_secs(2);
const PACE: Duration = Duration::from_secs(1);

/// Calls a function every second while it lives, from the third second on.
pub struct Watch {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn new(mut tell: impl FnMut(Duration) + Send + 'static) -> Self {
        let (stop, stopped) = channel::<()>();
        let start = Instant::now();
        let thread = std::thread::spawn(move || {
            let mut wait = QUIET;
            while stopped.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
                tell(start.elapsed());
                wait = PACE;
            }
        });
        Self { stop: Some(stop), thread: Some(thread) }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // Closing the channel wakes the thread at once, and nothing is said after this.
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A line on standard error. A closed one is no reason to stop the work.
pub fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// For work that cannot count its steps: says every five seconds that it goes on.
pub fn heartbeat(what: String) -> Watch {
    let mut next = Duration::from_secs(5);
    Watch::new(move |passed| {
        // The clock of the watch may run a little early.
        if passed + Duration::from_millis(200) >= next {
            say(&format!("{what}: still working, {} s", next.as_secs()));
            next += Duration::from_secs(5);
        }
    })
}
