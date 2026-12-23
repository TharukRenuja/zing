//! A shared queue limit whose updates do not replace or cancel running workers.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;

struct State {
    limit: usize,
    active: usize,
    next: u64,
    waiting: VecDeque<u64>,
}
pub struct Limit {
    state: Mutex<State>,
    changed: Notify,
}
pub struct Permit(Arc<Limit>);
struct Waiting {
    limit: Arc<Limit>,
    id: u64,
}

impl Limit {
    pub fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                limit,
                active: 0,
                next: 0,
                waiting: VecDeque::new(),
            }),
            changed: Notify::new(),
        })
    }
    pub fn current(&self) -> usize {
        self.state.lock().unwrap().limit
    }

    pub fn set(&self, limit: usize) {
        self.state.lock().unwrap().limit = limit;
        self.changed.notify_waiters();
    }
    pub async fn acquire(self: &Arc<Self>) -> Permit {
        let id = {
            let mut state = self.state.lock().unwrap();
            let id = state.next;
            state.next = state.next.wrapping_add(1);
            state.waiting.push_back(id);
            id
        };
        let waiting = Waiting {
            limit: self.clone(),
            id,
        };
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let acquired = {
                let mut state = self.state.lock().unwrap();
                if state.waiting.front() == Some(&id)
                    && (state.limit == 0 || state.active < state.limit)
                {
                    state.waiting.pop_front();
                    state.active += 1;
                    true
                } else {
                    false
                }
            };
            if acquired {
                drop(waiting);
                return Permit(self.clone());
            }
            notified.await;
        }
    }
}
impl Drop for Waiting {
    fn drop(&mut self) {
        self.limit
            .state
            .lock()
            .unwrap()
            .waiting
            .retain(|id| *id != self.id);
        self.limit.changed.notify_waiters();
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().active -= 1;
        self.0.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[tokio::test]
    async fn lowering_limit_waits_for_existing_work_to_finish() {
        let limit = Limit::new(2);
        let a = limit.acquire().await;
        let b = limit.acquire().await;
        limit.set(1);
        drop(a);
        assert!(
            tokio::time::timeout(Duration::from_millis(10), limit.acquire())
                .await
                .is_err()
        );
        drop(b);
        let _c = tokio::time::timeout(Duration::from_secs(1), limit.acquire())
            .await
            .unwrap();
    }
    #[tokio::test]
    async fn raising_limit_unblocks_an_existing_waiter() {
        let limit = Limit::new(1);
        let _a = limit.acquire().await;
        let worker = limit.clone();
        let waiting = tokio::spawn(async move { worker.acquire().await });
        tokio::task::yield_now().await;
        limit.set(2);
        let _b = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .unwrap()
            .unwrap();
    }
    #[tokio::test]
    async fn unlimited_can_be_enabled_and_disabled_without_cancelling_work() {
        let limit = Limit::new(1);
        let a = limit.acquire().await;
        limit.set(0);
        let b = limit.acquire().await;
        limit.set(1);
        assert!(
            tokio::time::timeout(Duration::from_millis(10), limit.acquire())
                .await
                .is_err()
        );
        drop(a);
        drop(b);
        let _c = limit.acquire().await;
    }
    #[tokio::test]
    async fn cancelled_waiters_do_not_block_the_queue() {
        let limit = Limit::new(1);
        let a = limit.acquire().await;
        assert!(
            tokio::time::timeout(Duration::from_millis(10), limit.acquire())
                .await
                .is_err()
        );
        drop(a);
        let _b = tokio::time::timeout(Duration::from_secs(1), limit.acquire())
            .await
            .unwrap();
    }
}
