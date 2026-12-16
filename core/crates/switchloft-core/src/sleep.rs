//! Noticing that the computer was asleep (spec M1-15, R8; Plan §6.7).
//!
//! After a sleep a socket can look open for a while although the other end
//! gave it up long ago. A timer stands still while the computer sleeps and
//! the wall clock doesn't, so a timer that ticks too late by the wall clock
//! says that it slept. [`Servers`](crate::servers::Servers) then opens every
//! socket again.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// How often the wall clock is looked at.
const TICK: Duration = Duration::from_secs(5);

/// The longest time between two ticks that isn't a sleep: a busy computer
/// can run a timer late.
const MAX_GAP: Duration = Duration::from_secs(15);

/// The time, so that tests can make a computer sleep.
pub trait Clock: Send + Sync {
    /// The wall-clock time now.
    fn now(&self) -> SystemTime;

    /// Waits for `duration` while the computer is awake.
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// The computer's own clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(duration))
    }
}

/// Calls `woke` after each sleep, forever. The time it takes counts towards
/// the next gap, so a sleep while it runs is noticed too.
pub(crate) async fn watch<W, F>(clock: Arc<dyn Clock>, mut woke: W)
where
    W: FnMut() -> F,
    F: Future<Output = ()>,
{
    let mut last = clock.now();
    loop {
        clock.sleep(TICK).await;
        let now = clock.now();
        // An error means that the clock was set back.
        let is_sleep = now.duration_since(last).is_ok_and(|gap| gap > MAX_GAP);
        last = now;
        if is_sleep {
            woke().await;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, PoisonError};

    use tokio::sync::mpsc;

    use super::*;

    /// A clock that ticks when the test says so.
    pub(crate) struct FakeClock {
        now: Mutex<SystemTime>,
        /// Hears the duration of each sleep that starts.
        asleep: mpsc::UnboundedSender<Duration>,
        /// Ends a sleep, and says how much later it is by then.
        gaps: tokio::sync::Mutex<mpsc::UnboundedReceiver<Duration>>,
    }

    /// What a test moves a [`FakeClock`] with.
    pub(crate) struct Hands {
        asleep: mpsc::UnboundedReceiver<Duration>,
        gaps: mpsc::UnboundedSender<Duration>,
    }

    impl FakeClock {
        pub(crate) fn new() -> (Arc<Self>, Hands) {
            let (asleep, heard) = mpsc::unbounded_channel();
            let (gaps, received) = mpsc::unbounded_channel();
            let clock = Self {
                now: Mutex::new(SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_600)),
                asleep,
                gaps: tokio::sync::Mutex::new(received),
            };
            let hands = Hands {
                asleep: heard,
                gaps,
            };
            (Arc::new(clock), hands)
        }

        fn move_by(&self, gap: Duration) {
            *self.now.lock().unwrap_or_else(PoisonError::into_inner) += gap;
        }
    }

    impl Hands {
        /// Lets the timer end with the wall clock `gap` later, and returns
        /// once whoever waited for it waits again.
        pub(crate) async fn tick(&mut self, gap: Duration) {
            self.gaps.send(gap).expect("the clock is in use");
            self.waiting().await;
        }

        /// Returns once somebody waits for the timer, and for how long.
        pub(crate) async fn waiting(&mut self) -> Duration {
            tokio::time::timeout(Duration::from_secs(10), self.asleep.recv())
                .await
                .expect("somebody waits for the timer")
                .expect("the clock is in use")
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> SystemTime {
            *self.now.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let _ = self.asleep.send(duration);
            Box::pin(async move {
                match self.gaps.lock().await.recv().await {
                    Some(gap) => self.move_by(gap),
                    // The test is over.
                    None => std::future::pending().await,
                }
            })
        }
    }

    /// Runs `test` next to a watch on a fake clock, and gives it the hands
    /// and the number of times the watch said "awake again".
    async fn watched(test: impl AsyncFnOnce(Hands, &AtomicUsize)) {
        let (clock, mut hands) = FakeClock::new();
        let woken = AtomicUsize::new(0);
        let watching = watch(clock, || async {
            woken.fetch_add(1, Ordering::SeqCst);
        });
        let testing = async {
            let wait = hands.waiting().await;
            assert_eq!(wait, Duration::from_secs(5), "it looks every 5 s");
            test(hands, &woken).await;
        };
        let both = async {
            tokio::select! {
                () = watching => unreachable!("never ends"),
                () = testing => {}
            }
        };
        tokio::time::timeout(Duration::from_secs(10), both)
            .await
            .expect("the watch ticks");
    }

    /// AC5 (R8): more than 15 s between two ticks is a sleep. A late tick, as
    /// on a busy computer, isn't.
    #[tokio::test]
    async fn only_a_gap_over_15_seconds_is_a_sleep() {
        watched(async |mut hands, woken| {
            let mut expected = 0;
            for (gap, is_sleep) in [
                (Duration::from_secs(5), false),
                (Duration::from_secs(6), false),
                (Duration::from_secs(600), true),
                (Duration::from_secs(5), false),
                (Duration::from_secs(15), false),
                (Duration::from_millis(15_001), true),
                (Duration::from_secs(8 * 3600), true),
            ] {
                hands.tick(gap).await;
                expected += usize::from(is_sleep);
                assert_eq!(woken.load(Ordering::SeqCst), expected, "after {gap:?}");
            }
        })
        .await;
    }

    /// A clock that is set back, by the user or by NTP, is no sleep, and the
    /// next one is still noticed.
    #[tokio::test]
    async fn a_clock_that_is_set_back_is_not_a_sleep() {
        let (clock, mut hands) = FakeClock::new();
        let woken = AtomicUsize::new(0);
        let watching = watch(Arc::clone(&clock) as Arc<dyn Clock>, || async {
            woken.fetch_add(1, Ordering::SeqCst);
        });
        let testing = async {
            hands.waiting().await;
            *clock.now.lock().unwrap_or_else(PoisonError::into_inner) -= Duration::from_secs(3600);
            hands.tick(Duration::from_secs(5)).await;
            assert_eq!(woken.load(Ordering::SeqCst), 0);
            hands.tick(Duration::from_secs(60)).await;
            assert_eq!(woken.load(Ordering::SeqCst), 1);
        };
        let both = async {
            tokio::select! {
                () = watching => unreachable!("never ends"),
                () = testing => {}
            }
        };
        tokio::time::timeout(Duration::from_secs(10), both)
            .await
            .expect("the watch ticks");
    }

    /// The real timer runs on Tokio's clock, which a sleeping computer stops.
    #[tokio::test(start_paused = true)]
    async fn the_system_clock_waits_and_tells_the_time() {
        let before = tokio::time::Instant::now();
        SystemClock.sleep(Duration::from_secs(5)).await;
        assert_eq!(before.elapsed(), Duration::from_secs(5));
        assert!(SystemClock.now() > SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_600));
    }
}
