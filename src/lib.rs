#![doc = include_str!("../README.md")]

mod crawler;
pub mod extract;
pub mod fetch;
pub mod render;
pub mod store;
pub mod testing;
pub mod throttle;
mod types;

pub use crawler::{Crawl, Crawler, CrawlerBuilder};
pub use extract::{
    Document, ExtractedLink, Extractor, HtmlExtractor, MalformedLink, PageMetadata, ResourceType,
};
pub use fetch::{
    FetchMiddleware, FetchRequest, FetchResponse, Fetcher, HttpFetcher, HttpFetcherBuilder,
    Renderer, ResponseBodyPolicy,
};
pub use render::{CloudflareRenderer, NativeBrowserRenderer, RenderMode, RenderOptions};
pub use store::{CrawlStore, MemoryStore, SqliteStore};
pub use testing::{FakeFetcher, FakeResponse, RecordedRequest};
pub use throttle::AdaptiveThrottle;
pub use types::*;

#[cfg(doctest)]
mod guide {
    #[doc = include_str!("../docs/introduction.md")]
    mod introduction {}
    #[doc = include_str!("../docs/basic-usage/starting-your-first-crawl.md")]
    mod first_crawl {}
    #[doc = include_str!("../docs/basic-usage/handling-crawl-responses.md")]
    mod responses {}
    #[doc = include_str!("../docs/basic-usage/using-observers.md")]
    mod observers {}
    #[doc = include_str!("../docs/basic-usage/collecting-urls.md")]
    mod collecting_urls {}
    #[doc = include_str!("../docs/basic-usage/filtering-urls.md")]
    mod filtering_urls {}
    #[doc = include_str!("../docs/basic-usage/tracking-progress.md")]
    mod progress {}
    #[doc = include_str!("../docs/basic-usage/testing.md")]
    mod testing {}
    #[doc = include_str!("../docs/configuring-the-crawler/crawl-behavior.md")]
    mod behavior {}
    #[doc = include_str!("../docs/configuring-the-crawler/setting-crawl-limits.md")]
    mod limits {}
    #[doc = include_str!("../docs/configuring-the-crawler/extracting-resources.md")]
    mod resources {}
    #[doc = include_str!("../docs/configuring-the-crawler/configuring-requests.md")]
    mod requests {}
    #[doc = include_str!("../docs/configuring-the-crawler/handling-responses.md")]
    mod response_filtering {}
    #[doc = include_str!("../docs/configuring-the-crawler/respecting-robots-txt.md")]
    mod robots {}
    #[doc = include_str!("../docs/advanced-usage/rendering-javascript.md")]
    mod rendering {}
    #[doc = include_str!("../docs/advanced-usage/extracting-custom-links.md")]
    mod extraction {}
    #[doc = include_str!("../docs/advanced-usage/custom-request-handlers.md")]
    mod handlers {}
    #[doc = include_str!("../docs/advanced-usage/crawling-across-requests.md")]
    mod checkpoints {}
    #[doc = include_str!("../docs/advanced-usage/using-a-custom-crawl-queue.md")]
    mod stores {}
    #[doc = include_str!("../docs/advanced-usage/graceful-shutdown.md")]
    mod shutdown {}
}
