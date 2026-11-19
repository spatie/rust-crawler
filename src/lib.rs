#![doc = include_str!("../README.md")]

mod crawler;
pub mod extract;
pub mod fetch;
pub mod store;
mod types;

pub use crawler::{Crawl, Crawler, CrawlerBuilder};
pub use extract::{Document, ExtractedLink, Extractor, HtmlExtractor, ResourceType};
pub use fetch::{FetchRequest, FetchResponse, Fetcher, HttpFetcher, Renderer};
pub use store::{CrawlStore, MemoryStore, SqliteStore};
pub use types::*;
