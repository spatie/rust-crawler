use spatie_crawler::{Document, Error, Extractor, HtmlExtractor, ResourceType};
use url::Url;

fn extract(extractor: HtmlExtractor, body: &str) -> Document {
    extractor
        .extract(
            body,
            &Url::parse("https://origin.test/dir/page").unwrap(),
            "text/html",
        )
        .unwrap()
}

#[test]
fn resolves_asymmetric_base_urls_and_keeps_first_text() {
    let document = extract(
        HtmlExtractor::default(),
        r##"
        <base href="https://cdn.test/assets/"><base href="https://ignored.test/">
        <a href="child#one"> First <b>link</b> </a>
        <a href="child#two">Replacement</a>
        <a href="/root">Root</a><a href="//other.test/page">Other</a>
        <a href="https://absolute.test/a#fragment">Absolute</a>
        <a href="mailto:a@example.test">Mail</a><a href="javascript:alert(1)">JS</a>
        <a href="data:text/plain,no">Data</a><a href="">Empty</a>
        <link rel="NEXT" href="?page=2"><link rel="prev" href="../previous">
        <link rel="alternate" hreflang="nl" href="/nl">
    "##,
    );
    let urls: Vec<_> = document
        .links
        .iter()
        .map(|link| link.url.as_str())
        .collect();
    assert_eq!(
        urls,
        [
            "https://cdn.test/assets/child",
            "https://cdn.test/root",
            "https://other.test/page",
            "https://absolute.test/a",
            "https://cdn.test/assets/?page=2",
            "https://cdn.test/previous",
            "https://cdn.test/nl",
        ]
    );
    assert_eq!(document.links[0].link_text.as_deref(), Some("First link"));

    let relative = extract(
        HtmlExtractor::default(),
        r#"<base href="../elsewhere/"><a href="child">go</a>"#,
    );
    assert_eq!(
        relative.links[0].url.as_str(),
        "https://origin.test/elsewhere/child"
    );
    let invalid = extract(
        HtmlExtractor::default(),
        r#"<base href="http://["><a href="child">go</a>"#,
    );
    assert_eq!(
        invalid.links[0].url.as_str(),
        "https://origin.test/dir/child"
    );
}

#[test]
fn respects_nofollow_and_case_insensitive_restrictive_robots() {
    let html = r#"
        <meta name="RoBoTs" content="NOINDEX, noFOLLOW">
        <meta name="robots" content="index, follow">
        <a rel="external NoFoLlOw" href="/private">private</a>
        <a href="/public">public</a>
    "#;
    let document = extract(HtmlExtractor::default(), html);
    assert!(!document.may_index);
    assert!(!document.may_follow);
    assert_eq!(document.links.len(), 1);
    assert_eq!(document.links[0].url.path(), "/public");
    let document = extract(HtmlExtractor::default().follow_nofollow(true), html);
    assert_eq!(document.links.len(), 2);
    assert!(!document.may_follow);
    let document = extract(
        HtmlExtractor::default(),
        r#"<meta name="ROBOTS" content="NoNe">"#,
    );
    assert!(!document.may_index && !document.may_follow);
    let document = extract(
        HtmlExtractor::default(),
        r#"<meta name="robots" content="noindex">"#,
    );
    assert!(!document.may_index && document.may_follow);
    assert!(Document::default().may_follow && Document::default().may_index);
}

#[test]
fn extracts_opt_in_resources_and_deduplicates_per_type() {
    let html = r#"
        <a href="/same">page</a><img src="/same" data-src="/lazy.png">
        <img src="/same#duplicate"><img src="data:image/png,invalid">
        <script src="/app.js"></script><link rel="modulepreload" href="/app.js#preload">
        <link rel="modulepreload" href="/module.js"><link rel="stylesheet" href="/style.css">
        <meta property="og:image" content="/same"><meta name="twitter:image" content="/social.png">
    "#;
    assert_eq!(extract(HtmlExtractor::default(), html).links.len(), 1);
    let document = extract(
        HtmlExtractor::default()
            .also_extract(ResourceType::Image)
            .also_extract(ResourceType::Script)
            .also_extract(ResourceType::Stylesheet)
            .also_extract(ResourceType::OpenGraphImage),
        html,
    );
    let resources: Vec<_> = document
        .links
        .iter()
        .map(|link| (link.url.path(), link.resource_type))
        .collect();
    assert_eq!(
        resources,
        [
            ("/same", ResourceType::Link),
            ("/same", ResourceType::Image),
            ("/lazy.png", ResourceType::Image),
            ("/app.js", ResourceType::Script),
            ("/module.js", ResourceType::Script),
            ("/style.css", ResourceType::Stylesheet),
            ("/same", ResourceType::OpenGraphImage),
            ("/social.png", ResourceType::OpenGraphImage),
        ]
    );
    let encoded = serde_json::to_value(&document).unwrap();
    assert_eq!(encoded["links"][7]["resource_type"], "open_graph_image");
    let decoded: Document = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded.links.len(), document.links.len());
    let defaults: Document = serde_json::from_str("{}").unwrap();
    assert!(defaults.may_index && defaults.may_follow);
}

#[test]
fn bounds_unicode_link_text_without_losing_first_discovery() {
    let document = extract(
        HtmlExtractor::default(),
        &format!(
            "<a href='/long'>{}</a><a href='/long'>second</a>",
            "é".repeat(20_000)
        ),
    );
    assert_eq!(document.links.len(), 1);
    assert_eq!(
        document.links[0]
            .link_text
            .as_ref()
            .unwrap()
            .chars()
            .count(),
        512
    );
}

#[test]
fn extracts_sitemaps_by_expanded_namespace_not_local_name() {
    let base = Url::parse("https://example.test/maps/index.xml").unwrap();
    let document = HtmlExtractor::default().extract(r#"
        <?xml version="1.0"?>
        <sm:urlset xmlns:sm="http://www.sitemaps.org/schemas/sitemap/0.9"
            xmlns:image="http://www.google.com/schemas/sitemap-image/1.1">
            <sm:url>
                <sm:loc>https://example.test/page?a=1&amp;b=&#50;#top</sm:loc>
                <image:loc>https://example.test/direct-image.jpg</image:loc>
                <image:image><image:loc>https://example.test/nested-image.jpg</image:loc></image:image>
            </sm:url>
            <sm:url><sm:loc><![CDATA[../other?a=1&b=2]]></sm:loc></sm:url>
            <sm:url><sm:loc>mailto:no@example.test</sm:loc></sm:url>
        </sm:urlset>
    "#.trim(), &base, "Application/XML; charset=utf-8").unwrap();
    let urls: Vec<_> = document
        .links
        .iter()
        .map(|link| link.url.as_str())
        .collect();
    assert_eq!(
        urls,
        [
            "https://example.test/page?a=1&b=2",
            "https://example.test/other?a=1&b=2"
        ]
    );
    assert!(
        document
            .links
            .iter()
            .all(|link| link.resource_type == ResourceType::Link)
    );
    assert!(document.markdown.is_none());

    for namespace in ["", " xmlns='http://www.sitemaps.org/schemas/sitemap/0.9'"] {
        let document = HtmlExtractor::default().extract(&format!(
            "<sitemapindex{namespace}><sitemap><loc>/one.xml#part</loc></sitemap><sitemap><loc>/one.xml</loc></sitemap></sitemapindex>"
        ), &base, "text/xml").unwrap();
        assert_eq!(document.links.len(), 1);
        assert_eq!(
            document.links[0].url.as_str(),
            "https://example.test/one.xml"
        );
    }
    let error = HtmlExtractor::default()
        .extract("<urlset><url><loc>broken</url>", &base, "text/xml")
        .unwrap_err();
    assert!(matches!(error, Error::Extraction(_)));
}

#[test]
fn markdown_cleans_content_without_hiding_discovery_links() {
    let html = r#"
        <title> A &amp; B </title><meta name="description" content="A useful description">
        <nav><a href="/nav">Navigation</a></nav>
        <main><article><h1>Readable title</h1><p>Main <strong>content</strong>.</p>
            <div class="ad"><a href="/advert">Advertisement</a></div>
            <script>Tracking script</script><style>.hidden { display: none }</style>
        </article></main><footer><a href="/footer">Footer</a></footer>
    "#;
    let document = extract(
        HtmlExtractor::default()
            .markdown(true)
            .only_main_content(true)
            .exclude_selector(".ad")
            .unwrap(),
        html,
    );
    assert_eq!(document.title.as_deref(), Some("A & B"));
    assert_eq!(
        document.description.as_deref(),
        Some("A useful description")
    );
    let markdown = document.markdown.unwrap();
    assert!(markdown.contains("# Readable title"), "{markdown}");
    assert!(markdown.contains("**content**"), "{markdown}");
    assert_eq!(markdown.matches("Readable title").count(), 1);
    for unwanted in [
        "Navigation",
        "Advertisement",
        "Tracking script",
        "display",
        "Footer",
    ] {
        assert!(!markdown.contains(unwanted), "{markdown}");
    }
    assert_eq!(document.links.len(), 3);
    assert!(extract(HtmlExtractor::default(), html).markdown.is_none());
    let fallback = extract(
        HtmlExtractor::default()
            .markdown(true)
            .only_main_content(true),
        "<nav>Navigation</nav><p>Fallback body</p>",
    );
    assert_eq!(fallback.markdown.as_deref(), Some("Fallback body"));
}

#[test]
fn include_selectors_union_without_duplicate_nested_output_and_exclusions_win() {
    let document = extract(
        HtmlExtractor::default()
            .markdown(true)
            .include_selector("h2, .extra")
            .unwrap()
            .include_selector(".keep")
            .unwrap()
            .exclude_selector(".remove")
            .unwrap(),
        r#"
        <p>Outside</p><section class="keep"><h2>Included</h2><p>Keep this</p>
        <p class="remove">Remove this</p></section><p class="extra">Extra</p>
    "#,
    );
    let markdown = document.markdown.unwrap();
    assert_eq!(markdown.matches("Included").count(), 1);
    assert!(markdown.contains("Keep this") && markdown.contains("Extra"));
    assert!(markdown.find("Keep this").unwrap() < markdown.find("Extra").unwrap());
    assert!(!markdown.contains("Outside") && !markdown.contains("Remove this"));
    let document = extract(
        HtmlExtractor::default()
            .markdown(true)
            .include_selector(".missing")
            .unwrap(),
        "<p>Do not fall back</p>",
    );
    assert_eq!(document.markdown.as_deref(), Some(""));
    assert!(matches!(
        HtmlExtractor::default().include_selector("["),
        Err(Error::Configuration(_))
    ));
    assert!(matches!(
        HtmlExtractor::default().exclude_selector("["),
        Err(Error::Configuration(_))
    ));
}

#[test]
fn empty_and_non_html_documents_are_empty() {
    let base = Url::parse("https://example.test").unwrap();
    for (body, mime) in [
        (" ", "text/html"),
        ("<a href='/no'>no</a>", "text/plain"),
        ("{\"data\": true}", "application/json"),
        ("<feed><loc>/no</loc></feed>", "text/xml"),
    ] {
        let document = HtmlExtractor::default()
            .markdown(true)
            .extract(body, &base, mime)
            .unwrap();
        assert!(document.links.is_empty() && document.markdown.is_none());
        assert!(document.may_index && document.may_follow);
    }
}
