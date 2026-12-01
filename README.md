# Crawl the web using Rust

[![Latest version on crates.io](https://img.shields.io/crates/v/spatie-crawler.svg?style=flat-square)](https://crates.io/crates/spatie-crawler)
[![Tests](https://img.shields.io/github/actions/workflow/status/spatie/rust-crawler/ci.yml?branch=main&style=flat-square)](https://github.com/spatie/rust-crawler/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT-blue.svg?style=flat-square)](https://github.com/spatie/rust-crawler/blob/main/LICENSE.md)
[![Total downloads](https://img.shields.io/crates/d/spatie-crawler.svg?style=flat-square)](https://crates.io/crates/spatie-crawler)

Crawl websites with configurable concurrency, depth and page limits. Receive pages and failures through an async event stream.

```rust,no_run
use spatie_crawler::{CrawlEvent, Crawler};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut crawl = Crawler::builder("https://example.com")?
        .concurrency(4)
        .max_pages(100)
        .max_depth(3)
        .build()?
        .crawl();

    while let Some(event) = crawl.next().await {
        match event {
            CrawlEvent::Page { page, .. } => {
                println!("{} -> {} ({})", page.url, page.final_url, page.status);
            }
            CrawlEvent::Failed { url, error, .. } => {
                eprintln!("{}: {error}", url.url);
            }
            CrawlEvent::Finished { reason, error, .. } => {
                eprintln!("Finished: {reason:?}");
                if let Some(error) = error {
                    return Err(error.into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}
```

## Support us

[<img src="https://spatie.be/github-ad-image/rust-crawler.jpg" width="419px" />](https://spatie.be/github-ad-click/rust-crawler)

We invest a lot of resources into creating [best in class open source packages](https://spatie.be/open-source). You can support us by [buying one of our paid products](https://spatie.be/open-source/support-us).

We highly appreciate you sending us a postcard from your hometown, mentioning which of our package(s) you are using. You'll find our address on [our contact page](https://spatie.be/about-us). We publish all received postcards on [our virtual postcard wall](https://spatie.be/open-source/postcards).

## Documentation

All documentation is available [on our documentation site](https://spatie.be/docs/rust-crawler/v1/introduction).

You can install the package with Cargo:

```sh
cargo add spatie-crawler
```

## Testing

```sh
cargo test --locked --all-targets --all-features
cargo test --locked --doc --all-features
```

## Changelog

Please see [CHANGELOG](CHANGELOG.md) for more information on what has changed recently.

## Contributing

Please see [CONTRIBUTING](CONTRIBUTING.md) for details.

## Security vulnerabilities

Please review [our security policy](SECURITY.md) on how to report security vulnerabilities.

## Credits

- [Freek Van der Herten](https://github.com/freekmurze)
- [All contributors](https://github.com/spatie/rust-crawler/graphs/contributors)
- [PHP crawler contributors](https://github.com/spatie/crawler/graphs/contributors)

## License

MIT. See [LICENSE.md](LICENSE.md).
