use spatie_crawler::{CrawlStore, CrawlUrl, MemoryStore, SqliteStore, store::Outcome, url_key};
use url::Url;

async fn contract(store: &dyn CrawlStore) {
    store.initialize("https://example.test/").await.unwrap();
    assert!(store.initialize("https://other.test/").await.is_err());
    let seed = CrawlUrl::seed(Url::parse("https://example.test/").unwrap());
    let child = CrawlUrl::seed(Url::parse("https://example.test/child?a=2&b=1").unwrap());
    store
        .enqueue(vec![seed.clone(), seed.clone()])
        .await
        .unwrap();
    assert_eq!(store.counts().await.unwrap().discovered, 1);
    let claimed = store.claim().await.unwrap().unwrap();
    assert_eq!(store.counts().await.unwrap().in_flight, 1);
    store.recover().await.unwrap();
    let recovered = store.claim().await.unwrap().unwrap();
    assert_eq!(recovered.url, claimed.url);
    store
        .complete(
            &recovered,
            Outcome::Succeeded,
            vec![child.clone(), child.clone()],
        )
        .await
        .unwrap();
    let counts = store.counts().await.unwrap();
    assert_eq!(
        (
            counts.discovered,
            counts.succeeded,
            counts.queued,
            counts.in_flight
        ),
        (2, 1, 1, 0)
    );
    let claimed = store.claim().await.unwrap().unwrap();
    assert_eq!(claimed.url, child.url);
    store
        .complete(&claimed, Outcome::Failed, vec![])
        .await
        .unwrap();
    assert!(store.claim().await.unwrap().is_none());
    assert_eq!(store.counts().await.unwrap().failed, 1);
}

#[tokio::test]
async fn memory_and_sqlite_share_queue_semantics() {
    contract(&MemoryStore::default()).await;
    let dir = tempfile::tempdir().unwrap();
    contract(&SqliteStore::open(dir.path().join("queue.sqlite")).unwrap()).await;
}

#[tokio::test]
async fn sqlite_recovers_in_flight_work_after_reopen_and_excludes_other_writers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.sqlite");
    {
        let store = SqliteStore::open(&path).unwrap();
        assert!(SqliteStore::open(&path).is_err());
        store.initialize("https://example.test/").await.unwrap();
        store
            .enqueue(vec![CrawlUrl::seed(
                Url::parse("https://example.test/a").unwrap(),
            )])
            .await
            .unwrap();
        store.claim().await.unwrap().unwrap();
    }
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.counts().await.unwrap().in_flight, 1);
    store.recover().await.unwrap();
    assert_eq!(store.claim().await.unwrap().unwrap().url.path(), "/a");
}

#[test]
fn normalization_preserves_server_meaning_but_removes_fragments_and_default_ports() {
    assert_eq!(
        url_key(&Url::parse("https://EXAMPLE.test:443/a#one").unwrap()),
        "https://example.test/a"
    );
    assert_ne!(
        url_key(&Url::parse("https://example.test/a").unwrap()),
        url_key(&Url::parse("https://example.test/a/").unwrap())
    );
    assert_ne!(
        url_key(&Url::parse("https://example.test/?a=1&b=2").unwrap()),
        url_key(&Url::parse("https://example.test/?b=2&a=1").unwrap())
    );
}
