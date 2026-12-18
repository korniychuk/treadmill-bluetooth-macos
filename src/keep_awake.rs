//! Bound idle-sleep prevention to a connected treadmill and recent step credit.

use std::time::{Duration, Instant};

use tracing::info;

use crate::power::SleepAssertion;

const KEEP_AWAKE_GRACE: Duration = Duration::from_secs(10 * 60);
pub(crate) const KEEP_AWAKE_TICK: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
enum KeepAwakeDecision {
    Hold,
    Release,
}

/// One initial grace for a newly connected console. Only credited steps
/// restore that allowance, even if the BLE link repeatedly drops.
struct KeepAwake {
    last_activity: Option<Instant>,
    connect_armed: bool,
}

impl KeepAwake {
    fn new() -> Self {
        Self {
            last_activity: None,
            connect_armed: true,
        }
    }

    fn on_connect(&mut self, now: Instant) {
        if self.connect_armed {
            self.last_activity = Some(now);
            self.connect_armed = false;
        }
    }

    fn on_steps(&mut self, now: Instant) {
        self.last_activity = Some(now);
        self.connect_armed = true;
    }

    fn activity_reason(&self) -> &'static str {
        if self.connect_armed {
            "steps"
        } else {
            "connect credit"
        }
    }

    fn decide(&self, now: Instant, connected: bool) -> KeepAwakeDecision {
        if connected
            && self
                .last_activity
                .is_some_and(|at| now.duration_since(at) < KEEP_AWAKE_GRACE)
        {
            return KeepAwakeDecision::Hold;
        }
        KeepAwakeDecision::Release
    }
}

/// Lives in the daemon loop so both the credit and the IOKit retry deadline
/// survive reconnects. Only the assertion itself is scoped to a session.
pub(crate) struct SleepPrevention<A: IdleSleepGuard = SleepAssertion> {
    policy: KeepAwake,
    assertion: Option<A>,
    retry_at: Option<Instant>,
}

/// Seam over the IOKit assertion so the retry/release rules are unit-tested.
pub(crate) trait IdleSleepGuard: Sized {
    fn acquire() -> Option<Self>;
}

impl IdleSleepGuard for SleepAssertion {
    fn acquire() -> Option<Self> {
        SleepAssertion::acquire()
    }
}

impl SleepPrevention {
    pub(crate) fn new() -> Self {
        Self::with_guard()
    }
}

impl<A: IdleSleepGuard> SleepPrevention<A> {
    fn with_guard() -> Self {
        Self {
            policy: KeepAwake::new(),
            assertion: None,
            retry_at: None,
        }
    }

    pub(crate) fn on_connect(&mut self, now: Instant) {
        self.policy.on_connect(now);
        self.evaluate(now, true);
    }

    pub(crate) fn on_steps(&mut self, now: Instant) {
        self.policy.on_steps(now);
        self.evaluate(now, true);
    }

    pub(crate) fn on_tick(&mut self, now: Instant) {
        self.evaluate(now, true);
    }

    pub(crate) fn on_session_end(&mut self, now: Instant) {
        self.evaluate(now, false);
    }

    fn evaluate(&mut self, now: Instant, connected: bool) {
        match self.policy.decide(now, connected) {
            KeepAwakeDecision::Hold => self.acquire_if_due(now),
            KeepAwakeDecision::Release => {
                if let Some(assertion) = self.assertion.take() {
                    let reason = if connected {
                        "grace expired"
                    } else {
                        "session ended"
                    };
                    info!(reason, "releasing idle sleep assertion");
                    drop(assertion);
                }
            }
        }
    }

    fn acquire_if_due(&mut self, now: Instant) {
        if self.assertion.is_some() || self.retry_at.is_some_and(|at| now < at) {
            return;
        }
        self.assertion = A::acquire();
        if self.assertion.is_none() {
            self.retry_at = Some(now + KEEP_AWAKE_TICK);
            return;
        }
        self.retry_at = None;
        info!(
            reason = self.policy.activity_reason(),
            "acquired idle sleep assertion"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::KeepAwakeDecision::{Hold, Release};
    use super::*;

    #[test]
    fn release_at_exact_grace_or_on_disconnect() {
        let now = Instant::now();
        let mut policy = KeepAwake::new();
        assert_eq!(policy.decide(now, true), Release);
        policy.on_connect(now);
        assert_eq!(policy.decide(now, true), Hold);
        assert_eq!(policy.decide(now, false), Release);
        let expiry = now + KEEP_AWAKE_GRACE;
        assert_eq!(policy.decide(expiry - Duration::from_nanos(1), true), Hold);
        assert_eq!(policy.decide(expiry, true), Release);
    }

    #[test]
    fn reconnect_churn_cannot_renew_connect_credit() {
        let now = Instant::now();
        let mut policy = KeepAwake::new();
        policy.on_connect(now);
        let reconnect = now + KEEP_AWAKE_GRACE / 2;
        assert_eq!(policy.decide(reconnect, false), Release);
        policy.on_connect(reconnect);
        assert_eq!(policy.decide(reconnect, true), Hold);
        let expiry = now + KEEP_AWAKE_GRACE;
        assert_eq!(policy.decide(expiry, true), Release);
        policy.on_connect(expiry);
        assert_eq!(policy.decide(expiry, true), Release);
    }

    #[test]
    fn steps_extend_grace_and_rearm_one_connect_credit() {
        let now = Instant::now();
        let mut policy = KeepAwake::new();
        policy.on_connect(now);
        let step = now + KEEP_AWAKE_GRACE / 2;
        policy.on_steps(step);
        assert_eq!(policy.decide(now + KEEP_AWAKE_GRACE, true), Hold);
        assert_eq!(policy.decide(now + KEEP_AWAKE_GRACE, false), Release);
        let reconnect = step + KEEP_AWAKE_GRACE;
        assert_eq!(policy.decide(reconnect, true), Release);
        policy.on_connect(reconnect);
        assert_eq!(policy.decide(reconnect, true), Hold);
        policy.on_connect(reconnect + KEEP_AWAKE_GRACE);
        assert_eq!(policy.decide(reconnect + KEEP_AWAKE_GRACE, true), Release);
    }

    thread_local! {
        static FAKE_OK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static FAKE_ACQUIRES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static FAKE_RELEASES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    struct FakeGuard;

    impl IdleSleepGuard for FakeGuard {
        fn acquire() -> Option<Self> {
            FAKE_ACQUIRES.with(|c| c.set(c.get() + 1));
            FAKE_OK.with(|c| c.get()).then(|| FakeGuard)
        }
    }

    impl Drop for FakeGuard {
        fn drop(&mut self) {
            FAKE_RELEASES.with(|c| c.set(c.get() + 1));
        }
    }

    #[test]
    fn failed_acquire_retries_once_per_tick_and_session_end_releases() {
        let now = Instant::now();
        let mut prevention = SleepPrevention::<FakeGuard>::with_guard();
        prevention.on_connect(now);
        prevention.on_steps(now + Duration::from_secs(1));
        prevention.on_tick(now + KEEP_AWAKE_TICK - Duration::from_nanos(1));
        assert_eq!(FAKE_ACQUIRES.with(|c| c.get()), 1, "retry before the tick");
        FAKE_OK.with(|c| c.set(true));
        prevention.on_tick(now + KEEP_AWAKE_TICK);
        prevention.on_steps(now + KEEP_AWAKE_TICK * 2);
        assert_eq!(
            FAKE_ACQUIRES.with(|c| c.get()),
            2,
            "held guard is not re-acquired"
        );
        prevention.on_session_end(now + KEEP_AWAKE_TICK * 2);
        assert_eq!(FAKE_RELEASES.with(|c| c.get()), 1);
    }
}
