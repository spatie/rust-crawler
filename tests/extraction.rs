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
fn response_dom_preserves_unicode_html_and_scraper_types() {
    let response = spatie_crawler::FetchResponse::new(
        Url::parse("https://origin.test/").unwrap(),
        200,
        "<a href='/café?x=1&amp;y=2'>Café 🦀 &amp; tea</a>",
    );
    let dom: scraper::Html = response.dom();
    let selector = scraper::Selector::parse("a").unwrap();
    assert_eq!(
        dom.select(&selector).next().unwrap().html(),
        "<a href=\"/café?x=1&amp;y=2\">Café 🦀 &amp; tea</a>"
    );
}

#[test]
fn streaming_and_dom_discovery_agree_on_entities_and_empty_attributes() {
    let html = format!(
        "<p>{}</p><html lang='nl'><title>Café &amp; 🦀</title>\
         <meta name=description content='&notit; &#x80; &quot;quoted&quot;'>\
         <base href='/assets/'><a HREF='child?x=&notit;&amp;y=&#49;' rel>\
         Café <b>&notit; &#x1f980;</b></a><img src='/photo' alt>",
        "é🦀".repeat(4096)
    );
    let streamed = extract(HtmlExtractor::default().extract_all(), &html);
    let mut dom = extract(HtmlExtractor::default().extract_all().markdown(true), &html);
    dom.markdown = None;
    assert_eq!(
        serde_json::to_value(&streamed).unwrap(),
        serde_json::to_value(&dom).unwrap()
    );
    assert_eq!(
        streamed.links[0].url.as_str(),
        "https://origin.test/assets/child?x=&notit;&y=1"
    );
    assert_eq!(streamed.links[0].link_text.as_deref(), Some("Café ¬it; 🦀"));
}

#[test]
fn markdown_preserves_padded_tables_and_unicode() {
    let document = extract(
        HtmlExtractor::default().markdown(true),
        "<table><tr><th>City</th><th>X</th></tr>\
         <tr><td>Café 🦀</td><td>é</td></tr></table>",
    );
    assert_eq!(
        document.markdown.as_deref(),
        Some("| City   | X |\n| ------ | - |\n| Café 🦀 | é |")
    );
}

#[test]
fn markdown_keeps_bare_pre_unfenced_and_code_blocks_fenced() {
    let document = extract(
        HtmlExtractor::default().markdown(true),
        "<pre>bare &lt;tag&gt;\n  é 🦀</pre><pre><code>let x = 1;\n</code></pre>",
    );
    assert_eq!(
        document.markdown.as_deref(),
        Some("bare <tag>\n  é 🦀\n\n```\nlet x = 1;\n```")
    );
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
    let late = extract(
        HtmlExtractor::default(),
        "<a href='child'>early</a><base href='/late/'>",
    );
    assert_eq!(late.links[0].url.as_str(), "https://origin.test/late/child");
}

#[test]
fn decodes_html_entities_with_distinct_attribute_and_text_rules() {
    let document = extract(
        HtmlExtractor::default(),
        r#"<title>A &amp; B &#x1f980;</title><svg><path/></svg>
        <meta name='description' content='named &notit; numeric &#128; &quot;quote&quot;'>
        <a href='child?raw=&notit;&amp;x=&#49;'>one<span> &notit; &#x80; </span>&lt;b&gt;</a>
        <base href='/changed/'>"#,
    );
    assert_eq!(document.title.as_deref(), Some("A & B 🦀"));
    assert_eq!(
        document.description.as_deref(),
        Some("named &notit; numeric € \"quote\"")
    );
    assert_eq!(
        document.links[0].url.as_str(),
        "https://origin.test/changed/child?raw=&notit;&x=1"
    );
    assert_eq!(
        document.links[0].link_text.as_deref(),
        Some("one ¬it; € <b>")
    );
    let long = extract(
        HtmlExtractor::default(),
        &format!("<a href='/long'>{}&amp;end</a>", " ".repeat(20_000)),
    );
    assert_eq!(long.links[0].link_text.as_deref(), Some("&end"));

    let shifted = extract(
        HtmlExtractor::default().extract_all(),
        &format!(
            "<p>{}</p><A HREF=child?x=1&amp;y=2 href='/ignored' rel>é &#x1f980;</A>\
             <IMG SRC=/photo alt>\
             <META NAME=description CONTENT='vélo &amp; café'>",
            "é🦀".repeat(4096)
        ),
    );
    let urls: Vec<_> = shifted.links.iter().map(|link| link.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://origin.test/dir/child?x=1&y=2",
            "https://origin.test/photo",
        ]
    );
    assert_eq!(shifted.links[0].link_text.as_deref(), Some("é 🦀"));
    assert_eq!(shifted.description.as_deref(), Some("vélo & café"));
}

#[test]
fn preserves_html_tree_repair_in_templates_and_misnested_anchors() {
    let template = extract(
        HtmlExtractor::default(),
        "<template><html lang='nl'><a href='/one'>inside</a></template>",
    );
    assert_eq!(template.metadata.language, None);
    assert_eq!(template.links[0].link_text.as_deref(), Some("inside"));
    let misnested = extract(
        HtmlExtractor::default(),
        "<b><a href='/one'><h1>one &amp; two</a>",
    );
    assert_eq!(misnested.links.len(), 1);
    assert_eq!(misnested.links[0].url.path(), "/one");
    assert_eq!(misnested.links[0].link_text, None);
    let nested = extract(
        HtmlExtractor::default(),
        "<a href='/outer'>outer<a href='/inner'>inner</a>tail",
    );
    let texts: Vec<_> = nested
        .links
        .iter()
        .map(|link| link.link_text.as_deref())
        .collect();
    assert_eq!(texts, [Some("outer"), Some("inner")]);
    let without_href = extract(
        HtmlExtractor::default(),
        "<a href='/outer'>outer<a>inner</a>tail",
    );
    assert_eq!(without_href.links.len(), 1);
    assert_eq!(without_href.links[0].link_text.as_deref(), Some("outer"));
    let foreign = extract(
        HtmlExtractor::default(),
        "<svg/><math/><a href='/after'>after</a>",
    );
    assert_eq!(foreign.links.len(), 1);
    assert_eq!(foreign.links[0].url.path(), "/after");
    assert_eq!(foreign.links[0].link_text.as_deref(), Some("after"));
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
    let document = extract(HtmlExtractor::default().extract_all(), html);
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
        assert!(document.is_sitemap);
        assert_eq!(document.links[0].resource_type, ResourceType::Sitemap);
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
    let extractor = HtmlExtractor::default().also_parse_mime_type(" TEXT/PLAIN ");
    let document = extractor
        .extract("<a href='/yes'>Yes</a>", &base, "Text/Plain; charset=utf-8")
        .unwrap();
    assert_eq!(document.links[0].url.as_str(), "https://example.test/yes");
    assert!(
        extractor
            .extract("<a href='/no'>No</a>", &base, "application/json")
            .unwrap()
            .links
            .is_empty()
    );
}

#[test]
fn shared_php_discovery_fixtures() {
    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        base_url: Url,
        content_type: String,
        resources: Vec<ResourceType>,
        body: String,
        links: Vec<ExpectedLink>,
        malformed_urls: Vec<String>,
    }
    #[derive(serde::Deserialize)]
    struct ExpectedLink {
        url: String,
        resource_type: ResourceType,
    }
    let cases: Vec<Case> = serde_json::from_str(include_str!("fixtures/discovery.json")).unwrap();
    for case in cases {
        let mut extractor = HtmlExtractor::default();
        for resource in case.resources {
            extractor = extractor.also_extract(resource);
        }
        let document = extractor
            .extract(&case.body, &case.base_url, &case.content_type)
            .unwrap();
        let mut actual: Vec<_> = document
            .links
            .iter()
            .map(|link| {
                (
                    link.url.to_string(),
                    serde_json::to_string(&link.resource_type).unwrap(),
                )
            })
            .collect();
        let mut expected: Vec<_> = case
            .links
            .iter()
            .map(|link| {
                (
                    link.url.clone(),
                    serde_json::to_string(&link.resource_type).unwrap(),
                )
            })
            .collect();
        actual.sort();
        expected.sort();
        assert_eq!(actual, expected, "{}", case.name);
        let actual: Vec<_> = document
            .malformed_links
            .iter()
            .map(|link| &link.url)
            .collect();
        assert_eq!(
            actual,
            case.malformed_urls.iter().collect::<Vec<_>>(),
            "{}",
            case.name
        );
        assert!(
            document
                .malformed_links
                .iter()
                .all(|link| !link.error.is_empty())
        );
    }
}

#[test]
fn extracts_structured_metadata_independently_of_markdown_selection() {
    let document = extract(
        HtmlExtractor::default()
            .markdown(true)
            .include_selector("main")
            .unwrap(),
        r#"<html lang="nl-BE"><head><base href="/assets/">
        <title>A &amp; B</title><meta name="DESCRIPTION" content=" First description ">
        <meta name="description" content="Ignored second description">
        <link rel="alternate canonical" href="../canonical?key=value">
        <meta property="OG:title" content="Social title">
        <meta property="og:image" content="/one.jpg"><meta property="og:image" content="/two.jpg">
        </head><body><main>Selected content</main></body></html>"#,
    );
    assert_eq!(document.metadata.title, document.title);
    assert_eq!(document.metadata.description, document.description);
    assert_eq!(
        document.metadata.description.as_deref(),
        Some("First description")
    );
    assert_eq!(document.metadata.language.as_deref(), Some("nl-BE"));
    assert_eq!(
        document.metadata.canonical.as_ref().unwrap().as_str(),
        "https://origin.test/canonical?key=value"
    );
    assert_eq!(document.metadata.open_graph["og:title"], ["Social title"]);
    assert_eq!(
        document.metadata.open_graph["og:image"],
        ["/one.jpg", "/two.jpg"]
    );
    assert_eq!(document.markdown.as_deref(), Some("Selected content"));
    assert!(document.links.is_empty());
    let decoded: Document =
        serde_json::from_str(&serde_json::to_string(&document).unwrap()).unwrap();
    assert_eq!(decoded.metadata, document.metadata);
    let defaults: Document = serde_json::from_str("{}").unwrap();
    assert!(defaults.malformed_links.is_empty());
    assert!(defaults.metadata.open_graph.is_empty());
}

#[test]
fn rejects_whatwg_repairs_and_preserves_raw_malformed_references() {
    for reference in [
        "https:///missing-host",
        "HTTPS:///missing-host",
        "https:/missing-host",
        "https:missing-host",
        "https://",
        "//",
        "///missing-host",
        "http://?query",
        "http://[invalid",
        "https://example.test:invalid/",
        "https://example.test/path\ttrap",
        "https://example.test/path\ntrap",
        "https://example.test/path\u{7f}trap",
        "https://example.test\\repaired",
    ] {
        let document = extract(
            HtmlExtractor::default().also_extract(ResourceType::Image),
            &format!("<a href='{reference}'>Bad link</a><img src='{reference}'>"),
        );
        assert!(document.links.is_empty(), "{reference:?}");
        assert_eq!(document.malformed_links.len(), 2, "{reference:?}");
        assert_eq!(document.malformed_links[0].url, reference);
        assert!(!document.malformed_links[0].error.is_empty());
        assert_eq!(
            document.malformed_links[0].resource_type,
            ResourceType::Link
        );
        assert_eq!(
            document.malformed_links[0].link_text.as_deref(),
            Some("Bad link")
        );
        assert_eq!(document.malformed_links[1].url, reference);
        assert_eq!(
            document.malformed_links[1].resource_type,
            ResourceType::Image
        );
        assert_eq!(document.malformed_links[1].link_text, None);
        let decoded: Document =
            serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
        assert_eq!(decoded.malformed_links, document.malformed_links);
    }
    let document = extract(HtmlExtractor::default(), "<img src='http://[invalid'>");
    assert!(document.malformed_links.is_empty());
    let document = extract(
        HtmlExtractor::default(),
        "<base href='https:///invalid'><a href='child'>Child</a>",
    );
    assert_eq!(
        document.links[0].url.as_str(),
        "https://origin.test/dir/child"
    );
}

#[test]
fn stylesheet_hints_and_language_links_do_not_require_rel() {
    let document = extract(
        HtmlExtractor::default().also_extract(ResourceType::Stylesheet),
        "<link as='STYLE' href='/preloaded.css'><link type='TEXT/CSS' href='/typed.css'>\
         <link rel='nofollow stylesheet' href='/protected.css'><link hreflang='de' href='/de'>",
    );
    assert_eq!(document.links.len(), 4);
    assert_eq!(document.links[2].resource_type, ResourceType::Stylesheet);
    assert_eq!(document.links[3].resource_type, ResourceType::Link);
}

#[test]
fn accepts_missing_html_content_type_and_xml_variants() {
    let base = Url::parse("https://example.test/").unwrap();
    for mime in ["", "TEXT/HTML; charset=UTF-8", "Application/XHTML+XML"] {
        let document = HtmlExtractor::default()
            .extract("<a href='/page'>Page</a>", &base, mime)
            .unwrap();
        assert_eq!(document.links.len(), 1, "{mime}");
    }
    for mime in ["application/xml", "text/xml", "application/sitemap+xml"] {
        let document = HtmlExtractor::default().extract(
            "<urlset><url><loc>https:///missing</loc></url><url><loc>https://example.test/page</loc></url></urlset>",
            &base, mime,
        ).unwrap();
        assert_eq!(document.links.len(), 1);
        assert_eq!(document.malformed_links.len(), 1);
    }
}

#[test]
fn identifies_empty_sitemaps_and_distinguishes_nested_indexes_from_page_targets() {
    let base = Url::parse("https://example.test/").unwrap();
    for root in ["urlset", "sitemapindex"] {
        for namespace in ["", " xmlns='http://www.sitemaps.org/schemas/sitemap/0.9'"] {
            for body in [
                format!("<{root}{namespace}/>"),
                format!("<{root}{namespace}></{root}>"),
            ] {
                let document = HtmlExtractor::default()
                    .extract(&body, &base, "application/xml")
                    .unwrap();
                assert!(document.is_sitemap, "{body}");
                assert!(document.links.is_empty());
            }
        }
    }
    for (body, is_sitemap, resource) in [
        (
            "<urlset><url><loc>/page</loc></url></urlset>",
            true,
            Some(ResourceType::Link),
        ),
        (
            "<urlset><url><loc>\n  https://example.test/tel:123\n</loc></url></urlset>",
            true,
            Some(ResourceType::Link),
        ),
        (
            "<sitemapindex><sitemap><loc>/nested.xml</loc></sitemap></sitemapindex>",
            true,
            Some(ResourceType::Sitemap),
        ),
        (
            "<feed><entry><loc>/not-a-sitemap</loc></entry></feed>",
            false,
            None,
        ),
        ("<urlset xmlns='urn:not-sitemaps'/>", false, None),
    ] {
        let document = HtmlExtractor::default()
            .extract(body, &base, "application/xml")
            .unwrap();
        assert_eq!(document.is_sitemap, is_sitemap, "{body}");
        assert_eq!(
            document.links.first().map(|link| link.resource_type),
            resource
        );
        let decoded: Document =
            serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
        assert_eq!(decoded.is_sitemap, is_sitemap);
    }
    assert!(!Document::default().is_sitemap);
    assert!(!serde_json::from_str::<Document>("{}").unwrap().is_sitemap);
}

#[test]
fn xml_without_a_media_type_is_never_parsed_as_html() {
    let base = Url::parse("https://example.test/").unwrap();
    for prefix in ["", "\u{feff}", "\n  "] {
        let body = format!(
            "{prefix}<?xml version=\"1.0\"?><rss><item><description><![CDATA[x> <a href=\"https://evil.test/\">y]]></description></item></rss>"
        );
        let document = HtmlExtractor::default().extract(&body, &base, "").unwrap();
        assert!(document.links.is_empty(), "{:?}", document.links);
    }
    let sitemap = "<?xml version=\"1.0\"?><urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"><url><loc>https://example.test/a</loc></url></urlset>";
    let document = HtmlExtractor::default()
        .extract(sitemap, &base, "")
        .unwrap();
    assert!(document.is_sitemap);
    assert_eq!(document.links[0].url.as_str(), "https://example.test/a");
}

#[test]
fn a_long_base_href_cannot_multiply_into_unbounded_urls() {
    let links: String = (0..1500).map(|i| format!("<a href='{i}'>l</a>")).collect();
    let body = format!(
        "<base href='https://origin.test/{}/'>{links}",
        "a".repeat(100_000)
    );
    let document = extract(HtmlExtractor::default(), &body);
    let bytes: usize = document
        .links
        .iter()
        .map(|link| link.url.as_str().len())
        .sum();
    assert!(!document.links.is_empty());
    assert!(bytes <= 8 * 1024 * 1024 + 100_100, "{bytes}");
}

#[test]
fn nested_link_text_belongs_to_the_innermost_link_only() {
    let document = extract(
        HtmlExtractor::default(),
        "<svg><a href='/outer'>outer <g>text</g><a href='/inner'>inner</a> tail</a></svg>",
    );
    let text: Vec<_> = document
        .links
        .iter()
        .map(|link| (link.url.path(), link.link_text.as_deref()))
        .collect();
    assert_eq!(
        text,
        [
            ("/outer", Some("outer text tail")),
            ("/inner", Some("inner"))
        ]
    );
    // Deep nesting stays linear instead of walking every subtree per link.
    let nested = format!("<svg>{}</svg>", "<a href='/x'>".repeat(20_000));
    let started = std::time::Instant::now();
    extract(HtmlExtractor::default(), &nested);
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn many_malformed_links_are_deduplicated_in_linear_time() {
    let body: String = (0..60_000)
        .map(|i| format!("<a href='http://:{i}'>m</a>"))
        .chain(std::iter::once("<a href='http://:0'>again</a>".to_owned()))
        .collect();
    let started = std::time::Instant::now();
    let document = extract(HtmlExtractor::default(), &body);
    assert_eq!(document.malformed_links.len(), 60_000);
    assert_eq!(document.malformed_links[0].link_text.as_deref(), Some("m"));
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
