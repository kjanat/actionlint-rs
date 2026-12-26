use std::convert::Infallible;
use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisCancelled;

impl fmt::Display for AnalysisCancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the analysis stopped on a cancellation request")
    }
}

impl Error for AnalysisCancelled {}

#[derive(Debug, Clone)]
enum CancellationState {
    NeverCancelled,
    CancelledOnRequest(Arc<AtomicBool>),
}

#[derive(Debug, Clone)]
pub struct AnalysisCancellation {
    state: CancellationState,
}

impl AnalysisCancellation {
    pub fn never_cancelled() -> Self {
        Self {
            state: CancellationState::NeverCancelled,
        }
    }

    pub fn is_requested(&self) -> bool {
        match &self.state {
            CancellationState::NeverCancelled => false,
            CancellationState::CancelledOnRequest(requested) => requested.load(Ordering::Acquire),
        }
    }
}

#[derive(Debug)]
pub struct AnalysisCancellationRequester {
    requested: Arc<AtomicBool>,
}

impl AnalysisCancellationRequester {
    pub fn new() -> Self {
        Self {
            requested: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancellation(&self) -> AnalysisCancellation {
        AnalysisCancellation {
            state: CancellationState::CancelledOnRequest(Arc::clone(&self.requested)),
        }
    }

    pub fn request_cancellation(&self) {
        self.requested.store(true, Ordering::Release);
    }
}

impl Default for AnalysisCancellationRequester {
    fn default() -> Self {
        Self::new()
    }
}

pub trait CancellationCheckpoint {
    type Cancelled;

    fn stop_when_requested(&self) -> Result<(), Self::Cancelled>;
}

impl CancellationCheckpoint for AnalysisCancellation {
    type Cancelled = AnalysisCancelled;

    fn stop_when_requested(&self) -> Result<(), AnalysisCancelled> {
        if self.is_requested() {
            Err(AnalysisCancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UncancellableAnalysis;

impl CancellationCheckpoint for UncancellableAnalysis {
    type Cancelled = Infallible;

    fn stop_when_requested(&self) -> Result<(), Infallible> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_reaches_every_clone_of_its_cancellation() {
        let requester = AnalysisCancellationRequester::default();
        let cancellation = requester.cancellation();
        let clone = cancellation.clone();
        similar_asserts::assert_eq!(actual: cancellation.stop_when_requested(), expected: Ok(()));
        requester.request_cancellation();
        similar_asserts::assert_eq!(actual: cancellation.stop_when_requested(), expected: Err(AnalysisCancelled));
        assert!(clone.is_requested());
        similar_asserts::assert_eq!(
            actual: AnalysisCancelled.to_string(),
            expected: "the analysis stopped on a cancellation request"
        );
    }

    #[test]
    fn the_never_cancelled_value_and_the_uncancellable_analysis_always_continue() {
        assert!(!AnalysisCancellation::never_cancelled().is_requested());
        similar_asserts::assert_eq!(
            actual: AnalysisCancellation::never_cancelled().stop_when_requested(),
            expected: Ok(())
        );
        similar_asserts::assert_eq!(actual: UncancellableAnalysis.stop_when_requested(), expected: Ok(()));
    }
}
