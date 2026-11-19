use std::{path::PathBuf, process::ExitCode, time::Duration};

use clap::{Args, Parser, Subcommand};
use spatie_crawler::{CrawlEvent, Crawler, FinishReason, HtmlExtractor, HttpFetcher, SqliteStore};
use tokio::io::{AsyncWrite, AsyncWriteExt, BufWriter};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    version,
    about = "Crawl websites with streamed JSONL results and durable checkpoints"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Follow links and emit page, failure, skip and progress events as JSONL.
    Crawl(Options),
    /// Fetch a single page, without following its links.
    Scrape(Options),
    /// Crawl the site and print each successfully visited URL, one per line.
    Map(Options),
}

#[derive(Args)]
struct Options {
    url: String,
    #[arg(long)]
    limit: Option<usize>,
    #[arg(long)]
    depth: Option<usize>,
    #[arg(long, default_value_t = 10)]
    concurrency: usize,
    /// Reuse this SQLite checkpoint to continue the same crawl.
    #[arg(long)]
    checkpoint: Option<PathBuf>,
    /// Include main-content Markdown in each JSONL page event.
    #[arg(long)]
    markdown: bool,
    /// Append output to a file rather than stdout.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Regular expression matched against the full URL. Repeatable.
    #[arg(long)]
    include: Vec<String>,
    #[arg(long)]
    exclude: Vec<String>,
    /// Permit loopback/private targets. Never expose this mode to untrusted input.
    #[arg(long)]
    allow_private: bool,
    #[arg(long)]
    ignore_robots: bool,
    #[arg(long, default_value_t = 0)]
    delay_ms: u64,
    #[arg(long, default_value_t = 30)]
    timeout_secs: u64,
    #[arg(long)]
    time_limit_secs: Option<u64>,
    #[arg(long, default_value_t = 2_097_152)]
    max_bytes: usize,
    /// Request header in NAME:VALUE form. Repeatable. Prefer library hooks for secrets.
    #[arg(long)]
    header: Vec<String>,
    #[arg(long, default_value = "SpatieCrawler/0.1")]
    user_agent: String,
    /// Write a final Prometheus text-format progress snapshot.
    #[arg(long)]
    metrics: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .json()
        .init();
    match run(Cli::parse()).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let (options, single, map) = match cli.command {
        Command::Crawl(options) => (options, false, false),
        Command::Scrape(options) => (options, true, false),
        Command::Map(options) => (options, false, true),
    };
    let fetcher = HttpFetcher::builder()
        .allow_private_networks(options.allow_private)
        .build()?;
    let mut builder = Crawler::builder(&options.url)?
        .fetcher(fetcher)
        .extractor(HtmlExtractor::default().markdown(options.markdown))
        .concurrency(options.concurrency)
        .respect_robots(!options.ignore_robots)
        .delay(Duration::from_millis(options.delay_ms))
        .request_timeout(Duration::from_secs(options.timeout_secs))
        .max_response_bytes(options.max_bytes)
        .user_agent(&options.user_agent);
    if let Some(limit) = options.limit {
        builder = builder.max_pages(limit);
    }
    if let Some(depth) = options.depth {
        builder = builder.max_depth(depth);
    }
    if let Some(limit) = options.time_limit_secs {
        builder = builder.time_limit(Duration::from_secs(limit));
    }
    if single {
        builder = builder.max_pages(1).max_depth(0);
    }
    for pattern in &options.include {
        builder = builder.include(pattern);
    }
    for pattern in &options.exclude {
        builder = builder.exclude(pattern);
    }
    for header in &options.header {
        let (name, value) = header
            .split_once(':')
            .ok_or("headers must use NAME:VALUE syntax")?;
        builder = builder.header(name.trim(), value.trim());
    }
    if let Some(path) = options.checkpoint {
        builder = builder.store(SqliteStore::open(path)?);
    }
    let mut crawl = builder.build()?.crawl();
    let cancellation = crawl.cancellation_token();
    let signal = tokio::spawn(async move {
        #[cfg(unix)]
        {
            let mut terminate =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
            tokio::select! { result = tokio::signal::ctrl_c() => { result?; }, _ = terminate.recv() => {} }
        }
        #[cfg(not(unix))]
        tokio::signal::ctrl_c().await?;
        cancellation.cancel();
        Ok::<_, std::io::Error>(())
    });
    let output: Box<dyn AsyncWrite + Unpin + Send> = match options.out {
        Some(path) => Box::new(
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .await?,
        ),
        None => Box::new(tokio::io::stdout()),
    };
    let mut output = BufWriter::new(output);
    let mut exit = ExitCode::SUCCESS;
    let mut finished = false;
    while let Some(event) = crawl.next().await {
        if map {
            if let CrawlEvent::Page { page, .. } = &event {
                output
                    .write_all(format!("{}\n", page.url).as_bytes())
                    .await?;
            }
        } else {
            let mut line = serde_json::to_vec(&event)?;
            line.push(b'\n');
            output.write_all(&line).await?;
        }
        // Flush before requesting the next event so slow consumers exert backpressure.
        output.flush().await?;
        if let CrawlEvent::Finished {
            reason,
            progress,
            error,
        } = event
        {
            finished = true;
            if let Some(path) = &options.metrics {
                tokio::fs::write(path, progress.prometheus()).await?;
            }
            if let Some(error) = error {
                eprintln!("{error}");
            }
            if matches!(
                reason,
                FinishReason::Failed | FinishReason::Cancelled | FinishReason::TimeLimit
            ) || progress.failed > 0
            {
                exit = ExitCode::FAILURE;
            }
        }
    }
    signal.abort();
    if !finished {
        return Err("crawler terminated without a final event".into());
    }
    Ok(exit)
}
