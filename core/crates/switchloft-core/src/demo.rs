//! Demo ticker for the Phase 0 bridge spike (spec P0-05).
//!
//! It proves the push path from the core to Flutter: the bridge forwards each
//! tick to Dart. Real `UiEvent`s replace it in M1-16. It has no Flutter or FRB
//! dependency: the bridge owns those (Plan §2, principle 8).

use std::time::Duration;

use tokio::sync::mpsc;

/// One batch every 16 ms while the window is visible (Plan §2, Threading).
pub const TICK_PERIOD: Duration = Duration::from_millis(16);

/// Sends an increasing tick count (1, 2, 3, ...) every `period` until the
/// receiver is dropped, and returns the number of ticks sent.
pub async fn run_ticker(tx: mpsc::Sender<i64>, period: Duration) -> i64 {
    let mut timer = tokio::time::interval(period);
    // After a stall (laptop sleep), skip missed ticks instead of bursting.
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut sent: i64 = 0;
    loop {
        tokio::select! {
            // Stop as soon as the receiver is gone, not at the next tick.
            () = tx.closed() => return sent,
            _ = timer.tick() => {
                if tx.send(sent + 1).await.is_err() {
                    return sent;
                }
                sent += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn sends_63_ticks_in_one_virtual_second() {
        // Ticks at 0, 16, ..., 992 ms: 63 of them by t = 1000 ms.
        let (tx, mut rx) = mpsc::channel(256);
        let ticker = tokio::spawn(run_ticker(tx, TICK_PERIOD));
        tokio::time::sleep(Duration::from_secs(1)).await;

        let mut ticks = Vec::new();
        while let Ok(tick) = rx.try_recv() {
            ticks.push(tick);
        }
        assert_eq!(ticks.len(), 63);
        assert_eq!(ticks.first(), Some(&1));
        assert!(
            ticks.windows(2).all(|w| w[1] == w[0] + 1),
            "ticks increase by one"
        );
        ticker.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn stops_within_one_tick_when_the_receiver_is_dropped() {
        let (tx, mut rx) = mpsc::channel(256);
        let ticker = tokio::spawn(run_ticker(tx, TICK_PERIOD));
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut received = 0;
        while rx.try_recv().is_ok() {
            received += 1;
        }
        assert!(
            received > 0,
            "the ticker was running before the receiver closed"
        );
        drop(rx);

        let sent = tokio::time::timeout(TICK_PERIOD, ticker)
            .await
            .expect("the ticker stops within one tick")
            .expect("the ticker task doesn't panic");
        assert_eq!(sent, received, "it returns how many ticks it sent");
    }
}
