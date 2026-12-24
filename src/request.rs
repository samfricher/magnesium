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

pub(crate) struct RequestCancellationScope {
    previous: Option<OperationCancellation>,
}

impl Drop for RequestCancellationScope {
    fn drop(&mut self) {
        REQUEST_CANCELLATION.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

pub(crate) fn enter_request_cancellation(
    cancellation: &OperationCancellation,
) -> RequestCancellationScope {
    let previous = REQUEST_CANCELLATION.with(|slot| slot.replace(Some(cancellation.clone())));
    RequestCancellationScope { previous }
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

    pub(crate) fn with_earlier_deadline(&self, deadline: Instant) -> Self {
        let deadline = self.deadline.map_or(deadline, |set| set.min(deadline));
        Self {
            deadline: Some(deadline),
            ..self.clone()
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
