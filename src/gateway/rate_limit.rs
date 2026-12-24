use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::{sleep_until, Instant};

#[derive(Clone, Copy, Debug)]
pub struct RateLimitPolicy {
    pub capacity: usize,
    pub window: Duration,
    pub cooldown: Duration,
    pub max_wait: Duration,
    pub max_queued: usize,
}

impl Default for RateLimitPolicy {
    fn default() -> Self {
        Self {
            capacity: 5,
            window: Duration::from_secs(60),
            cooldown: Duration::from_secs(6),
            max_wait: Duration::from_secs(60),
            max_queued: 4,
        }
    }
}

impl RateLimitPolicy {
    fn normalized(mut self) -> Self {
        self.capacity = self.capacity.max(1);
        self
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct BucketKey {
    account: String,
    model: String,
}

pub(super) struct Admission {
    pub guard: AdmissionGuard,
    pub waited: Duration,
}

#[derive(Debug)]
pub(super) enum AdmissionError {
    QueueFull {
        retry_after: Duration,
        waited: Duration,
    },
    TimedOut {
        retry_after: Duration,
        waited: Duration,
    },
}

impl AdmissionError {
    pub(super) fn retry_after(&self) -> Duration {
        match self {
            Self::QueueFull { retry_after, .. } | Self::TimedOut { retry_after, .. } => {
                *retry_after
            }
        }
    }

    pub(super) fn waited(&self) -> Duration {
        match self {
            Self::QueueFull { waited, .. } | Self::TimedOut { waited, .. } => *waited,
        }
    }

    pub(super) fn message(&self) -> &'static str {
        match self {
            Self::QueueFull { .. } => "上游请求排队已满，请稍后重试",
            Self::TimedOut { .. } => "等待上游请求额度超时，请稍后重试",
        }
    }
}

enum GuardState {
    Reserved,
    Dispatched,
    Finished,
}

pub(super) struct AdmissionGuard {
    bucket: Option<Arc<Bucket>>,
    id: u64,
    state: GuardState,
}

impl AdmissionGuard {
    fn new(bucket: Arc<Bucket>, id: u64) -> Self {
        Self {
            bucket: Some(bucket),
            id,
            state: GuardState::Reserved,
        }
    }

    pub(super) fn mark_dispatched(&mut self) {
        if !matches!(self.state, GuardState::Reserved) {
            return;
        }
        let Some(bucket) = self.bucket.as_ref() else {
            return;
        };
        bucket.mark_dispatched(self.id, Instant::now());
        self.state = GuardState::Dispatched;
    }

    pub(super) fn mark_rate_limited(mut self, retry_after: Option<Duration>) {
        if matches!(self.state, GuardState::Finished) {
            return;
        }
        if let Some(bucket) = self.bucket.take() {
            bucket.mark_rate_limited(self.id, retry_after, Instant::now());
        }
        self.state = GuardState::Finished;
    }
}

impl Drop for AdmissionGuard {
    fn drop(&mut self) {
        let Some(bucket) = self.bucket.take() else {
            return;
        };
        match self.state {
            GuardState::Reserved => bucket.release_reservation(self.id, Instant::now()),
            GuardState::Dispatched => bucket.complete_attempt(self.id, Instant::now()),
            GuardState::Finished => {}
        }
    }
}

struct WaiterGuard {
    bucket: Option<Arc<Bucket>>,
    id: u64,
}

impl WaiterGuard {
    fn new(bucket: Arc<Bucket>, id: u64) -> Self {
        Self {
            bucket: Some(bucket),
            id,
        }
    }

    fn disarm(&mut self) {
        self.bucket = None;
    }

    fn cancel(&mut self) {
        if let Some(bucket) = self.bucket.take() {
            bucket.cancel_waiter(self.id);
        }
    }
}

impl Drop for WaiterGuard {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Reservation {
    id: u64,
    dispatched_at: Option<Instant>,
}

struct Waiter {
    id: u64,
}

struct BucketState {
    active: usize,
    reservations: VecDeque<Reservation>,
    waiters: VecDeque<Waiter>,
    cooldown_until: Option<Instant>,
}

impl BucketState {
    fn new() -> Self {
        Self {
            active: 0,
            reservations: VecDeque::new(),
            waiters: VecDeque::new(),
            cooldown_until: None,
        }
    }

    fn prune(&mut self, now: Instant, window: Duration) {
        self.reservations.retain(|reservation| {
            reservation
                .dispatched_at
                .is_none_or(|dispatched| now.saturating_duration_since(dispatched) < window)
        });
        if self.cooldown_until.is_some_and(|until| until <= now) {
            self.cooldown_until = None;
        }
    }

    fn can_reserve(&self, now: Instant, capacity: usize) -> bool {
        self.cooldown_until.is_none_or(|until| until <= now) && self.reservations.len() < capacity
    }

    fn next_wakeup(&self, now: Instant, policy: RateLimitPolicy) -> Option<Instant> {
        let mut next = self.cooldown_until.filter(|until| *until > now);
        if self.reservations.len() >= policy.capacity {
            if let Some(earliest) = self
                .reservations
                .iter()
                .filter_map(|reservation| reservation.dispatched_at)
                .min()
            {
                let available = earliest + policy.window;
                if available > now {
                    next = Some(next.map_or(available, |current| current.min(available)));
                }
            }
        }
        next
    }

    fn retry_after(&self, now: Instant, policy: RateLimitPolicy) -> Duration {
        self.next_wakeup(now, policy)
            .map(|wakeup| wakeup.saturating_duration_since(now))
            .unwrap_or_else(|| {
                if self.can_reserve(now, policy.capacity) {
                    Duration::from_millis(1)
                } else {
                    policy.max_wait
                }
            })
            .max(Duration::from_millis(1))
    }

    fn is_idle(&mut self, now: Instant, window: Duration) -> bool {
        self.prune(now, window);
        self.active == 0
            && self.reservations.is_empty()
            && self.waiters.is_empty()
            && self.cooldown_until.is_none()
    }
}

struct Bucket {
    policy: RateLimitPolicy,
    state: Mutex<BucketState>,
    notify: Notify,
    next_id: AtomicU64,
}

impl Bucket {
    fn new(policy: RateLimitPolicy) -> Self {
        Self {
            policy,
            state: Mutex::new(BucketState::new()),
            notify: Notify::new(),
            next_id: AtomicU64::new(1),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, BucketState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn reserve_locked(self: &Arc<Self>, state: &mut BucketState) -> AdmissionGuard {
        let id = self.next_id();
        state.reservations.push_back(Reservation {
            id,
            dispatched_at: None,
        });
        state.active += 1;
        AdmissionGuard::new(Arc::clone(self), id)
    }

    fn mark_dispatched(&self, id: u64, now: Instant) {
        {
            let mut state = self.lock_state();
            if let Some(reservation) = state
                .reservations
                .iter_mut()
                .find(|reservation| reservation.id == id)
            {
                reservation.dispatched_at = Some(now);
            }
        }
        self.notify.notify_waiters();
    }

    fn release_reservation(&self, id: u64, now: Instant) {
        {
            let mut state = self.lock_state();
            state
                .reservations
                .retain(|reservation| reservation.id != id);
            state.active = state.active.saturating_sub(1);
            state.prune(now, self.policy.window);
        }
        self.notify.notify_waiters();
    }

    fn complete_attempt(&self, id: u64, now: Instant) {
        let _ = id;
        {
            let mut state = self.lock_state();
            state.active = state.active.saturating_sub(1);
            state.prune(now, self.policy.window);
        }
        self.notify.notify_waiters();
    }

    fn mark_rate_limited(&self, id: u64, retry_after: Option<Duration>, now: Instant) {
        {
            let mut state = self.lock_state();
            state
                .reservations
                .retain(|reservation| reservation.id != id);
            state.active = state.active.saturating_sub(1);
            let cooldown = retry_after.unwrap_or_default().max(self.policy.cooldown);
            let until = now + cooldown;
            state.cooldown_until = Some(
                state
                    .cooldown_until
                    .map_or(until, |current| current.max(until)),
            );
            state.prune(now, self.policy.window);
        }
        self.notify.notify_waiters();
    }

    fn cancel_waiter(&self, id: u64) {
        {
            let mut state = self.lock_state();
            state.waiters.retain(|waiter| waiter.id != id);
        }
        self.notify.notify_waiters();
    }

    fn is_idle(&self, now: Instant) -> bool {
        self.lock_state().is_idle(now, self.policy.window)
    }
}

pub(super) struct RateLimitQueue {
    policy: RateLimitPolicy,
    buckets: Mutex<HashMap<BucketKey, Arc<Bucket>>>,
}

impl RateLimitQueue {
    pub(super) fn new(policy: RateLimitPolicy) -> Self {
        Self {
            policy: policy.normalized(),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub(super) async fn acquire(
        &self,
        account: &str,
        model: &str,
    ) -> Result<Admission, AdmissionError> {
        let started = Instant::now();
        let key = BucketKey {
            account: account.to_ascii_lowercase(),
            model: model.to_string(),
        };
        let bucket = self.bucket(key);
        let deadline = started + self.policy.max_wait;

        let immediate = {
            let mut state = bucket.lock_state();
            state.prune(started, self.policy.window);
            if state.waiters.is_empty() && state.can_reserve(started, self.policy.capacity) {
                Some(bucket.reserve_locked(&mut state))
            } else {
                None
            }
        };
        if let Some(guard) = immediate {
            return Ok(Admission {
                guard,
                waited: started.elapsed(),
            });
        }

        let id = bucket.next_id();
        {
            let mut state = bucket.lock_state();
            if state.waiters.len() >= self.policy.max_queued {
                return Err(AdmissionError::QueueFull {
                    retry_after: state.retry_after(started, self.policy),
                    waited: started.elapsed(),
                });
            }
            state.waiters.push_back(Waiter { id });
        }
        bucket.notify.notify_waiters();
        let mut waiter_guard = WaiterGuard::new(Arc::clone(&bucket), id);

        loop {
            let notified = bucket.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            let now = Instant::now();
            let decision = {
                let mut state = bucket.lock_state();
                state.prune(now, self.policy.window);
                let is_front = state.waiters.front().is_some_and(|waiter| waiter.id == id);

                if is_front && state.can_reserve(now, self.policy.capacity) {
                    state.waiters.pop_front();
                    waiter_guard.disarm();
                    let guard = bucket.reserve_locked(&mut state);
                    WaitDecision::Granted(guard)
                } else if now >= deadline {
                    state.waiters.retain(|waiter| waiter.id != id);
                    waiter_guard.disarm();
                    let retry_after = state.retry_after(now, self.policy);
                    drop(state);
                    bucket.notify.notify_waiters();
                    return Err(AdmissionError::TimedOut {
                        retry_after,
                        waited: started.elapsed(),
                    });
                } else {
                    let wakeup = state
                        .next_wakeup(now, self.policy)
                        .map_or(deadline, |next| next.min(deadline));
                    WaitDecision::Wait(wakeup)
                }
            };

            match decision {
                WaitDecision::Granted(guard) => {
                    bucket.notify.notify_waiters();
                    return Ok(Admission {
                        guard,
                        waited: started.elapsed(),
                    });
                }
                WaitDecision::Wait(wakeup) => {
                    tokio::select! {
                        _ = &mut notified => {}
                        _ = sleep_until(wakeup) => {}
                    }
                }
            }
        }
    }

    fn bucket(&self, key: BucketKey) -> Arc<Bucket> {
        let now = Instant::now();
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        buckets.retain(|_, bucket| Arc::strong_count(bucket) > 1 || !bucket.is_idle(now));
        Arc::clone(
            buckets
                .entry(key)
                .or_insert_with(|| Arc::new(Bucket::new(self.policy))),
        )
    }

    #[cfg(test)]
    fn bucket_count(&self) -> usize {
        self.buckets.lock().unwrap().len()
    }
}

enum WaitDecision {
    Granted(AdmissionGuard),
    Wait(Instant),
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;

    fn policy(
        capacity: usize,
        window: Duration,
        cooldown: Duration,
        max_wait: Duration,
        max_queued: usize,
    ) -> RateLimitPolicy {
        RateLimitPolicy {
            capacity,
            window,
            cooldown,
            max_wait,
            max_queued,
        }
    }

    fn dispatch(queue: &RateLimitQueue, account: &str, model: &str) -> AdmissionGuard {
        let mut admission = queue
            .acquire(account, model)
            .now_or_never()
            .expect("expected immediate admission")
            .expect("expected admission to succeed");
        admission.guard.mark_dispatched();
        admission.guard
    }

    #[tokio::test(start_paused = true)]
    async fn window_releases_capacity_in_fifo_order() {
        let queue = Arc::new(RateLimitQueue::new(policy(
            1,
            Duration::from_secs(10),
            Duration::from_secs(1),
            Duration::from_secs(30),
            2,
        )));
        let first = dispatch(&queue, "alice", "model");

        let first_queue = Arc::clone(&queue);
        let waiter_one = tokio::spawn(async move {
            first_queue
                .acquire("alice", "model")
                .await
                .expect("first waiter should be granted")
        });
        tokio::task::yield_now().await;

        let second_queue = Arc::clone(&queue);
        let waiter_two = tokio::spawn(async move {
            second_queue
                .acquire("alice", "model")
                .await
                .expect("second waiter should be granted")
        });
        tokio::task::yield_now().await;

        assert!(!waiter_one.is_finished());
        assert!(!waiter_two.is_finished());

        drop(first);
        tokio::time::advance(Duration::from_secs(10)).await;
        tokio::task::yield_now().await;
        let one = waiter_one.await.unwrap();
        assert!(one.waited >= Duration::from_secs(10));
        assert!(!waiter_two.is_finished());

        drop(one.guard);
        tokio::task::yield_now().await;
        let two = waiter_two.await.unwrap();
        assert!(two.waited >= Duration::from_secs(10));
    }

    #[tokio::test(start_paused = true)]
    async fn accounts_and_models_have_independent_buckets() {
        let queue = RateLimitQueue::new(policy(
            1,
            Duration::from_secs(10),
            Duration::from_secs(1),
            Duration::from_secs(30),
            1,
        ));
        let _alice_a = dispatch(&queue, "Alice", "a");
        let _bob_a = dispatch(&queue, "bob", "a");
        let _alice_b = dispatch(&queue, "alice", "b");
        assert_eq!(queue.bucket_count(), 3);

        assert!(queue.acquire("ALICE", "a").now_or_never().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn default_policy_allows_five_dispatches_per_sixty_seconds() {
        let queue = Arc::new(RateLimitQueue::new(RateLimitPolicy::default()));
        let first_guard = dispatch(&queue, "alice", "model");
        let _remaining = (0..4)
            .map(|_| dispatch(&queue, "alice", "model"))
            .collect::<Vec<_>>();

        let waiter_queue = Arc::clone(&queue);
        let waiter = tokio::spawn(async move { waiter_queue.acquire("alice", "model").await });
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis(59999)).await;
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());

        tokio::time::advance(Duration::from_millis(2)).await;
        let admission = waiter.await.unwrap().unwrap();
        assert!(admission.waited >= Duration::from_secs(60));
        drop(first_guard);
    }

    #[tokio::test(start_paused = true)]
    async fn upstream_rate_limit_releases_slot_and_applies_cooldown() {
        let queue = Arc::new(RateLimitQueue::new(policy(
            1,
            Duration::from_secs(60),
            Duration::from_secs(6),
            Duration::from_secs(10),
            1,
        )));
        let mut first = queue.acquire("alice", "model").await.unwrap().guard;
        first.mark_dispatched();
        first.mark_rate_limited(None);

        let waiter_queue = Arc::clone(&queue);
        let waiter = tokio::spawn(async move { waiter_queue.acquire("alice", "model").await });
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis(5999)).await;
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());

        tokio::time::advance(Duration::from_millis(2)).await;
        let admission = waiter.await.unwrap().unwrap();
        assert!(admission.waited >= Duration::from_secs(6));
    }

    #[tokio::test(start_paused = true)]
    async fn upstream_retry_after_extends_the_default_cooldown() {
        let queue = Arc::new(RateLimitQueue::new(RateLimitPolicy::default()));
        let mut first = queue.acquire("alice", "model").await.unwrap().guard;
        first.mark_dispatched();
        first.mark_rate_limited(Some(Duration::from_secs(8)));

        let waiter_queue = Arc::clone(&queue);
        let waiter = tokio::spawn(async move { waiter_queue.acquire("alice", "model").await });
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis(7999)).await;
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());

        tokio::time::advance(Duration::from_millis(2)).await;
        let admission = waiter.await.unwrap().unwrap();
        assert!(admission.waited >= Duration::from_secs(8));
    }

    #[tokio::test(start_paused = true)]
    async fn queue_full_times_out_and_cancellation_frees_queue_slot() {
        let queue = Arc::new(RateLimitQueue::new(policy(
            1,
            Duration::from_secs(30),
            Duration::from_secs(1),
            Duration::from_secs(10),
            1,
        )));
        let first = dispatch(&queue, "alice", "model");

        let waiter_queue = Arc::clone(&queue);
        let waiter = tokio::spawn(async move { waiter_queue.acquire("alice", "model").await });
        tokio::task::yield_now().await;

        let full = queue.acquire("alice", "model").await;
        assert!(matches!(full, Err(AdmissionError::QueueFull { .. })));

        tokio::time::advance(Duration::from_secs(10)).await;
        let timed_out = waiter.await.unwrap();
        assert!(matches!(timed_out, Err(AdmissionError::TimedOut { .. })));

        assert!(queue.acquire("alice", "model").now_or_never().is_none());
        assert!(queue.acquire("alice", "model").now_or_never().is_none());
        drop(first);
    }

    #[tokio::test(start_paused = true)]
    async fn idle_buckets_are_removed_on_subsequent_access() {
        let queue = RateLimitQueue::new(policy(
            1,
            Duration::from_secs(10),
            Duration::from_secs(1),
            Duration::from_secs(30),
            1,
        ));
        let first = dispatch(&queue, "alice", "model");
        drop(first);
        tokio::time::advance(Duration::from_secs(11)).await;

        let _second = dispatch(&queue, "bob", "other");
        assert_eq!(queue.bucket_count(), 1);
    }
}
