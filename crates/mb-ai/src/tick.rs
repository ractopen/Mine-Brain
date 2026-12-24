//! Interruptible tick-based waiting so the Layer-1 reflex arbiter can preempt long waits.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Polling granularity (one Minecraft tick).
pub const TICK: Duration = Duration::from_millis(50);

static PREEMPT: AtomicBool = AtomicBool::new(false);

/// Ask all waiters to return early (set by the reflex arbiter when a threat is detected).
pub fn request_preempt() {
    PREEMPT.store(true, Ordering::SeqCst);
}

/// Clear a pending preemption request.
pub fn clear_preempt() {
    PREEMPT.store(false, Ordering::SeqCst);
}

/// Whether a preemption request is pending.
pub fn preempt_pending() -> bool {
    PREEMPT.load(Ordering::SeqCst)
}

/// Wait up to `total`, polling once per tick. Returns `true` if the full time elapsed and
/// `false` if the wait was cut short by a preemption request.
pub fn wait(total: Duration) -> bool {
    wait_while(total, || !preempt_pending())
}

/// Wait up to `total` while `keep_waiting()` stays true. Returns `true` if not interrupted.
pub fn wait_while(total: Duration, keep_waiting: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if !keep_waiting() {
            return false;
        }
        let elapsed = start.elapsed();
        if elapsed >= total {
            return true;
        }
        std::thread::sleep(TICK.min(total - elapsed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn completes_full_wait() {
        let t = Instant::now();
        assert!(wait_while(Duration::from_millis(120), || true));
        assert!(t.elapsed() >= Duration::from_millis(120));
    }

    #[test]
    fn interrupts_promptly() {
        let polls = AtomicUsize::new(0);
        let t = Instant::now();
        let done = wait_while(Duration::from_secs(10), || {
            polls.fetch_add(1, Ordering::SeqCst) < 2
        });
        assert!(!done);
        assert!(t.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn preempt_flag_round_trip() {
        clear_preempt();
        assert!(!preempt_pending());
        request_preempt();
        assert!(preempt_pending());
        assert!(!wait(Duration::from_secs(5)));
        clear_preempt();
    }
}
