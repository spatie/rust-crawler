use std::{sync::Arc, time::Duration};

use spatie_crawler::{AdaptiveThrottle, Throttle};
use tokio::time::Instant;
use url::Url;

fn url(host: &str) -> Url {
    Url::parse(&format!("https://{host}/page")).unwrap()
}

#[test]
fn validates_bounds_and_capacity() {
    assert!(AdaptiveThrottle::new(Duration::from_secs(2), Duration::from_secs(1)).is_err());
    assert!(AdaptiveThrottle::default().with_origin_capacity(0).is_err());
    assert!(AdaptiveThrottle::new(Duration::ZERO, Duration::MAX).is_err());
    assert_eq!(
        AdaptiveThrottle::default().current_delay(&url("a.test")),
        Duration::from_millis(50)
    );
}

#[test]
fn averages_latency_and_clamps_backoff_without_affecting_other_origins() {
    let throttle =
        AdaptiveThrottle::new(Duration::from_millis(10), Duration::from_millis(100)).unwrap();
    let first = url("first.test");
    let second = url("second.test");
    throttle.observe(&first, Some(200), Duration::from_millis(50));
    assert_eq!(throttle.current_delay(&first), Duration::from_millis(30));
    assert_eq!(throttle.current_delay(&second), Duration::from_millis(10));
    throttle.observe(&first, Some(429), Duration::ZERO);
    assert_eq!(throttle.current_delay(&first), Duration::from_millis(60));
    throttle.observe(&first, Some(503), Duration::ZERO);
    assert_eq!(throttle.current_delay(&first), Duration::from_millis(100));
    throttle.observe(&first, Some(200), Duration::MAX);
    assert_eq!(throttle.current_delay(&first), Duration::from_millis(100));
    for _ in 0..10 {
        throttle.observe(&first, Some(200), Duration::ZERO);
    }
    assert_eq!(throttle.current_delay(&first), Duration::from_millis(10));
    let same_origin = Url::parse("https://first.test:443/another").unwrap();
    throttle.observe(&same_origin, Some(500), Duration::ZERO);
    assert_eq!(throttle.current_delay(&first), Duration::from_millis(20));
    assert_eq!(
        throttle.current_delay(&Url::parse("http://first.test/").unwrap()),
        Duration::from_millis(10)
    );
}

#[test]
fn bounds_origin_state_and_conservatively_shares_overflow() {
    let throttle = AdaptiveThrottle::new(Duration::ZERO, Duration::from_millis(100))
        .unwrap()
        .with_origin_capacity(2)
        .unwrap();
    throttle.observe(&url("a.test"), Some(429), Duration::ZERO);
    throttle.observe(&url("b.test"), Some(503), Duration::ZERO);
    for index in 0..1000 {
        throttle.observe(
            &url(&format!("overflow-{index}.test")),
            Some(429),
            Duration::ZERO,
        );
    }
    assert_eq!(throttle.tracked_origin_count(), 2);
    assert_eq!(
        throttle.current_delay(&url("a.test")),
        Duration::from_millis(1)
    );
    assert_eq!(
        throttle.current_delay(&url("another.test")),
        Duration::from_millis(100)
    );
}

#[tokio::test]
async fn concurrent_waiters_reserve_separate_start_slots_without_blocking_other_origins() {
    let delay = Duration::from_millis(30);
    let throttle = Arc::new(AdaptiveThrottle::new(delay, delay).unwrap());
    let start = Instant::now();
    let mut waiters = Vec::new();
    for _ in 0..4 {
        let throttle = throttle.clone();
        waiters.push(tokio::spawn(async move {
            throttle.wait(&url("a.test")).await;
            Instant::now()
        }));
    }
    let isolated = {
        let throttle = throttle.clone();
        tokio::spawn(async move {
            throttle.wait(&url("b.test")).await;
            Instant::now()
        })
    };
    let mut completions = Vec::new();
    for waiter in waiters {
        completions.push(waiter.await.unwrap());
    }
    completions.sort();
    for (index, completion) in completions.iter().enumerate() {
        assert!(*completion - start >= delay * (index as u32 + 1));
    }
    for pair in completions.windows(2) {
        assert!(pair[1] - pair[0] >= delay);
    }
    assert!(isolated.await.unwrap() < completions[3]);
}

#[tokio::test]
async fn delayed_executor_does_not_release_all_waiters_in_a_burst() {
    let delay = Duration::from_millis(15);
    let throttle = Arc::new(AdaptiveThrottle::new(delay, delay).unwrap());
    let mut waiters = Vec::new();
    for _ in 0..3 {
        let throttle = throttle.clone();
        waiters.push(tokio::spawn(async move {
            throttle.wait(&url("a.test")).await;
            Instant::now()
        }));
    }
    tokio::task::yield_now().await;
    std::thread::sleep(delay * 4);
    let mut completions = Vec::new();
    for waiter in waiters {
        completions.push(waiter.await.unwrap());
    }
    completions.sort();
    for pair in completions.windows(2) {
        assert!(pair[1] - pair[0] >= delay);
    }
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_wait_releases_its_slot_without_resetting_origin_pacing() {
    let delay = Duration::from_secs(10);
    let throttle = Arc::new(AdaptiveThrottle::new(delay, delay).unwrap());
    let origin = url("a.test");
    throttle.wait(&origin).await;

    let waiting = {
        let throttle = throttle.clone();
        let origin = origin.clone();
        tokio::spawn(async move { throttle.wait(&origin).await })
    };
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(3)).await;
    waiting.abort();
    assert!(waiting.await.unwrap_err().is_cancelled());

    let start = Instant::now();
    tokio::time::timeout(delay * 2, throttle.wait(&origin))
        .await
        .unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(7));
}
