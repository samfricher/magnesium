use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub(crate) struct OperationCancellation {
    cancelled: Option<Arc<AtomicBool>>,
    deadline: Option<Instant>,
}

thread_local! {
    static REQUEST_CANCELLATION: RefCell<Option<OperationCancellation>> =
        const { RefCell::new(None) };
}

pub(crate) struct RequestCancellationScope;

impl Drop for RequestCancellationScope {
    fn drop(&mut self) {
        REQUEST_CANCELLATION.set(None);
    }
}

pub(crate) fn enter_request_cancellation(
    cancellation: &OperationCancellation,
) -> RequestCancellationScope {
    REQUEST_CANCELLATION.set(Some(cancellation.clone()));
    RequestCancellationScope
}

impl OperationCancellation {
    pub(crate) fn none() -> Self {
        Self::default()
    }

    pub(crate) fn with_flag(flag: Arc<AtomicBool>) -> Self {
        Self {
            cancelled: Some(flag),
            ..Self::default()
        }
    }

    pub(crate) fn until(deadline: Instant) -> Self {
        Self {
            deadline: Some(deadline),
            ..Self::default()
        }
    }

    fn directly_cancelled(&self) -> bool {
        let raised = |flag: &Arc<AtomicBool>| flag.load(Ordering::Relaxed);
        self.cancelled.as_ref().is_some_and(raised)
            || self.deadline.is_some_and(|at| Instant::now() >= at)
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.directly_cancelled()
            || REQUEST_CANCELLATION
                .with_borrow(|slot| slot.as_ref().is_some_and(Self::directly_cancelled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_that_has_ended_cancels_nothing_later_on_its_thread() {
        let flag = Arc::new(AtomicBool::new(false));
        drop(enter_request_cancellation(
            &OperationCancellation::with_flag(Arc::clone(&flag)),
        ));
        flag.store(true, Ordering::Relaxed);
        assert!(!OperationCancellation::none().is_cancelled());
    }
}
