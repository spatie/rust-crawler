use std::time::Duration;

use spatie_crawler::{CrawlEvent, Crawler, HtmlExtractor, SqliteStore, fetch::header_value};
use url::Url;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seed = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "https://example.com".to_owned());
    let extractor = HtmlExtractor::default()
        .markdown(true)
        .only_main_content(true)
        .exclude_selector(".cookie-banner")?;

    let mut crawl = Crawler::builder(seed)?
        .concurrency(4)
        .max_pages(100)
        .max_depth(3)
        .delay(Duration::from_millis(250))
        .user_agent("DocumentationCrawler/0.1")
        .should_crawl(|url: &Url| !url.path().starts_with("/admin"))
        .configure_request(|request| {
            request
                .headers
                .insert("accept-language", header_value("en")?);
            Ok(())
        })
        .on_event(|event| {
            if let CrawlEvent::Finished {
                reason, progress, ..
            } = event
            {
                eprintln!("{reason:?}: {} pages succeeded", progress.succeeded);
            }
        })
        .extractor(extractor)
        .store(SqliteStore::open("customized.sqlite")?)
        .build()?
        .crawl();

    let mut failed = false;
    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => {
                println!("{}", serde_json::to_string(&page)?);
            }
            CrawlEvent::Failed { url, error, .. } => {
                eprintln!("{}: {error}", url.url);
            }
            CrawlEvent::Finished {
                error: Some(error), ..
            } => {
                eprintln!("Crawl failed: {error}");
                failed = true;
            }
            _ => {}
        }
    }

    if failed {
        return Err(std::io::Error::other("crawl failed").into());
    }
    Ok(())
}
