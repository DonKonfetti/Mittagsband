//! Cooperative cancellation and a shared time budget, independent of any UI.

use std::fmt;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct Cancelled;
impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Vorgang abgebrochen")
    }
}
impl std::error::Error for Cancelled {}

#[derive(Debug)]
pub struct DeadlineExceeded;
impl fmt::Display for DeadlineExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Zeitbudget überschritten")
    }
}
impl std::error::Error for DeadlineExceeded {}

#[derive(Clone, Debug, Default)]
pub struct Context {
    cancelled: Arc<AtomicBool>,
    deadline: Option<Instant>,
}

impl Context {
    pub fn background() -> Self {
        Self::default()
    }

    /// Shares cancellation with the parent and never extends its deadline.
    pub fn with_timeout(&self, budget: Duration) -> Self {
        let deadline = Instant::now().checked_add(budget);
        Self {
            cancelled: self.cancelled.clone(),
            deadline: match (self.deadline, deadline) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
    pub fn is_expired(&self) -> bool {
        self.deadline.is_some_and(|d| Instant::now() >= d)
    }
    pub fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|d| d.saturating_duration_since(Instant::now()))
    }
    pub fn check(&self) -> anyhow::Result<()> {
        if self.is_cancelled() {
            return Err(Cancelled.into());
        }
        if self.is_expired() {
            return Err(DeadlineExceeded.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_propagates_and_precedes_deadline() {
        let parent = Context::background();
        let child = parent.with_timeout(Duration::ZERO);
        assert!(child.check().unwrap_err().is::<DeadlineExceeded>());
        parent.cancel();
        assert!(child.check().unwrap_err().is::<Cancelled>());
    }
    #[test]
    fn child_cannot_extend_parent_budget() {
        let parent = Context::background().with_timeout(Duration::ZERO);
        assert!(parent.with_timeout(Duration::from_secs(60)).is_expired());
        assert!(Context::background().remaining().is_none());
    }
}
