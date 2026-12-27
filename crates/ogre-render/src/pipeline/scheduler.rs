//! Android display scheduling. A decision changes only where this callback
//! acquires its image and submits work. It never queues a future frame.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

const WINDOW: usize = 20;
const HOLD: usize = 120;
const IDLE_US: u64 = 500_000;
const WAIT_US: u64 = 2_500;
const SAMPLE_PERIOD: u32 = 4;

#[derive(Default, PartialEq, Eq, Copy, Clone)]
enum Policy {
    #[default]
    Auto,
    Single,
    Split,
}

#[derive(Default)]
pub(super) struct Scheduler {
    policy: Policy,
    last: Option<Instant>,
    presented: bool,
    split: bool,
    dwell: usize,
    used: usize,
    intervals: [u32; WINDOW],
    incumbent: Option<u32>,
    waits: usize,
    backlog: usize,
    completion: Option<Arc<AtomicBool>>,
    age: u32,
    /// Successful combined and split display frames, then automatic switches.
    pub counts: [u32; 3],
    /// Exposed acquisition waits, delayed completion observations and trials.
    pub pressure: [u64; 3],
    pub driver_us: u64,
}

impl Scheduler {
    pub fn select(&mut self, name: &str) -> bool {
        let policy = match name {
            "auto" => Policy::Auto,
            "single" => Policy::Single,
            "split" => Policy::Split,
            _ => return false,
        };
        if self.policy != policy {
            self.policy = policy;
            self.reset();
        }
        true
    }

    pub fn reset(&mut self) {
        // A late completion from a lost surface cannot satisfy the next sample.
        *self = Self {
            policy: self.policy,
            split: self.policy == Policy::Split,
            counts: self.counts,
            pressure: self.pressure,
            dwell: 8, // ignore pipeline startup and surface reconfiguration
            ..Self::default()
        };
    }

    pub fn begin(&mut self, now: Instant) -> bool {
        let dt = self
            .last
            .map(|t| now.saturating_duration_since(t).as_micros() as u64);
        if !self.presented || dt.is_some_and(|us| us >= IDLE_US) {
            self.reset();
        } else if self.policy == Policy::Auto {
            if let Some(us) = dt {
                self.sample(us as u32);
            }
        }
        self.last = Some(now);
        self.presented = false;
        !self.split
    }

    pub fn complete(&mut self, driver_us: u64, exposed_us: u64) {
        self.presented = true;
        let n = &mut self.counts[usize::from(self.split)];
        *n = n.saturating_add(1);
        self.driver_us = driver_us;
        // The portion hidden under CPU encoding is free from the caller's
        // perspective. Count only the synchronous wait (including a late worker).
        if exposed_us >= WAIT_US {
            self.pressure[0] = self.pressure[0].saturating_add(1);
            if self.policy == Policy::Auto && self.dwell == 0 {
                self.waits += 1;
            }
        }
    }

    /// Called once after the last submit of a successful display frame.
    /// Reuse one flag. Do not poll or block: wgpu delivers callbacks during
    /// later submissions/polls. Allow one extra submit for callback delivery.
    pub fn submitted(&mut self, register: impl FnOnce(Arc<AtomicBool>)) {
        if self.policy != Policy::Auto {
            return;
        }
        if let Some(done) = &self.completion {
            self.age = self.age.saturating_add(1);
            if !done.load(Ordering::Relaxed) {
                if self.age >= 2 {
                    self.pressure[1] = self.pressure[1].saturating_add(1);
                    if self.dwell == 0 {
                        self.backlog += 1;
                    }
                }
                return;
            }
            if self.age < SAMPLE_PERIOD {
                return;
            }
        }
        let done = self.completion.get_or_insert_with(Default::default);
        done.store(false, Ordering::Relaxed);
        self.age = 0;
        register(Arc::clone(done));
    }

    fn switch(&mut self) {
        self.split = !self.split;
        self.counts[2] = self.counts[2].saturating_add(1);
    }

    fn sample(&mut self, micros: u32) {
        if self.dwell > 0 {
            self.dwell -= 1;
            return;
        }
        self.intervals[self.used] = micros;
        self.used += 1;
        if self.used != WINDOW {
            return;
        }
        self.used = 0;
        let blocked = std::mem::take(&mut self.waits) >= WINDOW / 2;
        let queued = std::mem::take(&mut self.backlog) >= WINDOW / 4;
        // Stay on one submit unless acquisition regularly blocks the caller
        // and the GPU has room to start the scene earlier. Recheck a winning
        // split policy against the lower-overhead single path after its hold.
        if self.incumbent.is_none() && !self.split && (!blocked || queued) {
            return;
        }
        self.intervals.sort_unstable();
        // Two parts median, one part p90. A single OS stall cannot choose
        // the winner. All intervals remain in the application's benchmark.
        let score = self.intervals[WINDOW / 2 - 1]
            + self.intervals[WINDOW / 2]
            + self.intervals[WINDOW * 9 / 10 - 1];
        if let Some(old) = self.incumbent.take() {
            if score * 100 >= old * 92 || (self.split && queued) {
                self.switch();
            }
            self.dwell = HOLD;
        } else {
            self.incumbent = Some(score);
            self.pressure[2] = self.pressure[2].saturating_add(1);
            self.switch();
            self.dwell = 2; // drain the preceding policy's work
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn frame(s: &mut Scheduler, now: &mut Instant, dt: u64, wait: u64) -> bool {
        let single = s.begin(*now);
        s.complete(12_000, wait);
        s.submitted(|done| done.store(true, Ordering::Relaxed));
        *now += Duration::from_micros(dt);
        single
    }

    #[test]
    fn fully_hidden_driver_wait_never_triggers_a_probe() {
        let mut s = Scheduler::default();
        let mut now = Instant::now();
        for _ in 0..600 {
            assert!(frame(&mut s, &mut now, 16_000, WAIT_US - 1));
        }
        assert_eq!(s.counts, [600, 0, 0]);
        assert_eq!(s.pressure, [0; 3]);
        assert_eq!(s.driver_us, 12_000);
    }

    #[test]
    fn fixed_modes_survive_pause_loss_and_reconfiguration() {
        let mut s = Scheduler::default();
        let mut now = Instant::now();
        for (name, single) in [("split", false), ("single", true)] {
            assert!(s.select(name));
            assert!(!s.select("unknown"));
            for _ in 0..100 {
                assert_eq!(s.begin(now), single);
                s.complete(10_000, 10_000);
                s.submitted(|_| panic!("fixed policies must not register callbacks"));
                now += Duration::from_millis(18);
            }
            s.reset();
            assert_eq!(s.begin(now), single);
            now += Duration::from_secs(1);
            assert_eq!(frame(&mut s, &mut now, 15_000, 5_000), single);
        }
        assert_eq!(s.counts, [101, 101, 0]);
        assert_eq!(s.pressure, [202, 0, 0]);
        assert!(s.select("auto"));
    }

    #[test]
    fn trials_reward_cadence_and_penalize_tail_latency() {
        for (normal, tail, single) in [
            (12_000, 12_000, false), // clear win
            (12_000, 25_000, true),  // occasional severe stalls
            (15_000, 15_000, true),  // marginal improvements do not switch
            (19_000, 19_000, true),
        ] {
            let mut s = Scheduler::default();
            let mut now = Instant::now();
            for i in 0..8 + WINDOW {
                assert!(frame(
                    &mut s,
                    &mut now,
                    if i == 11 { 200_000 } else { 16_000 },
                    WAIT_US
                ));
            }
            for i in 0..2 + WINDOW {
                assert!(!frame(
                    &mut s,
                    &mut now,
                    if i % 5 == 0 { tail } else { normal },
                    0
                ));
            }
            for _ in 0..HOLD + WINDOW {
                assert_eq!(frame(&mut s, &mut now, 16_000, 0), single);
            }
            assert_eq!(s.pressure[2], 1);
            assert!(frame(&mut s, &mut now, 12_000, 0));
            assert_eq!(s.pressure[2], if single { 1 } else { 2 });
        }
    }

    #[test]
    fn pending_completion_suppresses_trials_and_is_never_polled_or_duplicated() {
        let mut s = Scheduler::default();
        let mut now = Instant::now();
        let mut pending = None;
        for _ in 0..8 + WINDOW {
            assert!(s.begin(now));
            s.complete(WAIT_US, WAIT_US);
            s.submitted(|done| assert!(pending.replace(done).is_none()));
            now += Duration::from_millis(16);
        }
        assert_eq!(s.pressure, [28, 26, 0]);
        pending.unwrap().store(true, Ordering::Relaxed);
        for _ in 0..WINDOW {
            assert!(frame(&mut s, &mut now, 16_000, WAIT_US));
        }
        assert!(!frame(&mut s, &mut now, 16_000, 0));
    }

    #[test]
    fn a_faster_split_trial_with_delayed_completions_is_rejected() {
        let mut s = Scheduler::default();
        let mut now = Instant::now();
        for _ in 0..8 + WINDOW {
            assert!(frame(&mut s, &mut now, 20_000, WAIT_US));
        }
        for _ in 0..2 + WINDOW {
            assert!(!s.begin(now));
            s.complete(0, 0);
            s.submitted(|_| {}); // no completion delivered during the trial
            now += Duration::from_millis(10);
        }
        assert!(frame(&mut s, &mut now, 20_000, 0));
        assert_eq!(s.counts[2], 2);
        assert!(s.pressure[1] >= 5);
    }

    #[test]
    fn callbacks_are_sampled_and_reuse_one_flag() {
        let mut s = Scheduler::default();
        let mut now = Instant::now();
        let mut calls = Vec::new();
        for i in 0..20 {
            assert!(s.begin(now));
            s.complete(50, 0);
            s.submitted(|flag| {
                flag.store(true, Ordering::Relaxed);
                calls.push((i, flag));
            });
            now += Duration::from_millis(16);
        }
        assert_eq!(
            calls.iter().map(|c| c.0).collect::<Vec<_>>(),
            [0, 4, 8, 12, 16]
        );
        assert!(calls.iter().all(|c| Arc::ptr_eq(&calls[0].1, &c.1)));
    }

    #[test]
    fn missing_image_and_long_gap_drop_trials_and_retire_old_callbacks() {
        for pause in [false, true] {
            let mut now = Instant::now();
            let mut s = Scheduler::default();
            for _ in 0..8 + WINDOW {
                frame(&mut s, &mut now, 16_000, WAIT_US);
            }
            assert!(!s.begin(now));
            let stale = s.completion.clone().unwrap();
            if pause {
                s.complete(20, 20);
                now += Duration::from_micros(IDLE_US);
            }
            assert!(s.begin(now));
            s.complete(10, 10);
            s.submitted(|_| {});
            stale.store(true, Ordering::Relaxed);
            assert!(!s.completion.as_ref().unwrap().load(Ordering::Relaxed));
            assert!(s.incumbent.is_none());
            assert_eq!(s.pressure[2], 1);
            assert_eq!(s.counts, [29, u32::from(pause), 1]);
        }
    }
}
