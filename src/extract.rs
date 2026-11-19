//! HTML discovery is independent of the content selected for Markdown output.

use std::collections::HashSet;

use quick_xml::{events::Event, name::ResolveResult, reader::NsReader};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceType {
    Link,
    Image,
    Script,
    Stylesheet,
    OpenGraphImage,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExtractedLink {
    pub url: Url,
    pub link_text: Option<String>,
    pub resource_type: ResourceType,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Document {
    pub title: Option<String>,
    pub description: Option<String>,
    pub markdown: Option<String>,
    pub links: Vec<ExtractedLink>,
    pub may_index: bool,
    pub may_follow: bool,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            title: None,
            description: None,
            markdown: None,
            links: Vec::new(),
            may_index: true,
            may_follow: true,
        }
    }
}

pub trait Extractor: Send + Sync {
    fn extract(&self, body: &str, base_url: &Url, content_type: &str) -> Result<Document>;
}

/// By default, discovers page links only; Markdown and main-content filtering
/// are opt-in. Repeated include selectors form a union, as do exclusions.
#[derive(Clone, Debug, Default)]
pub struct HtmlExtractor {
    markdown: bool,
    only_main_content: bool,
    follow_nofollow: bool,
    resources: HashSet<ResourceType>,
    includes: Vec<Selector>,
    excludes: Vec<Selector>,
}

impl HtmlExtractor {
    pub fn markdown(mut self, enabled: bool) -> Self {
        self.markdown = enabled;
        self
    }

    pub fn only_main_content(mut self, enabled: bool) -> Self {
        self.only_main_content = enabled;
        self
    }

    /// Overrides link-level `rel=nofollow`, not the document's robots flags.
    pub fn follow_nofollow(mut self, enabled: bool) -> Self {
        self.follow_nofollow = enabled;
        self
    }

    pub fn also_extract(mut self, resource_type: ResourceType) -> Self {
        self.resources.insert(resource_type);
        self
    }

    pub fn include_selector(mut self, selector: &str) -> Result<Self> {
        self.includes.push(parse_selector(selector)?);
        Ok(self)
    }

    pub fn exclude_selector(mut self, selector: &str) -> Result<Self> {
        self.excludes.push(parse_selector(selector)?);
        Ok(self)
    }

    fn extract_html(&self, body: &str, base_url: &Url) -> Result<Document> {
        let html = Html::parse_document(body);
        let mut document = Document::default();
        let base = html
            .select(&selector("base[href]"))
            .next()
            .and_then(|element| base_url.join(element.attr("href")?.trim()).ok())
            .unwrap_or_else(|| base_url.clone());

        document.title = html
            .select(&selector("title"))
            .next()
            .and_then(|element| bounded_text(element.text(), 1024));
        for meta in html.select(&selector("meta")) {
            let name = meta.attr("name").unwrap_or_default();
            let value = meta.attr("content").unwrap_or_default();
            if name.eq_ignore_ascii_case("description") && document.description.is_none() {
                document.description = bounded_text(std::iter::once(value), 4096);
            }
            if name.eq_ignore_ascii_case("robots") {
                for token in value.split(|c: char| c == ',' || c.is_ascii_whitespace()) {
                    if token.eq_ignore_ascii_case("none") || token.eq_ignore_ascii_case("noindex") {
                        document.may_index = false;
                    }
                    if token.eq_ignore_ascii_case("none") || token.eq_ignore_ascii_case("nofollow")
                    {
                        document.may_follow = false;
                    }
                }
            }
        }

        let mut seen = HashSet::new();
        for element in html.select(&selector(
            "a[href], area[href], link[href], img, script[src], meta",
        )) {
            if !self.follow_nofollow && has_rel(element, "nofollow") {
                continue;
            }
            let mut add = |value: &str, resource_type, link_text| {
                if resource_type != ResourceType::Link && !self.resources.contains(&resource_type) {
                    return;
                }
                add_link(
                    &mut document.links,
                    &mut seen,
                    &base,
                    value,
                    resource_type,
                    link_text,
                );
            };
            match element.value().name() {
                "a" | "area" => {
                    if let Some(href) = element.attr("href") {
                        let text = bounded_text(element.text(), 512).or_else(|| {
                            element.attr("alt").and_then(|alt| bounded_text([alt], 512))
                        });
                        add(href, ResourceType::Link, text);
                    }
                }
                "link" => {
                    let href = element.attr("href").unwrap_or_default();
                    if has_rel(element, "next")
                        || has_rel(element, "prev")
                        || (has_rel(element, "alternate")
                            && (element.attr("hreflang").is_some()
                                || element
                                    .attr("type")
                                    .is_some_and(|v| v.eq_ignore_ascii_case("text/html"))))
                    {
                        add(href, ResourceType::Link, None);
                    }
                    if has_rel(element, "stylesheet") {
                        add(href, ResourceType::Stylesheet, None);
                    }
                    if has_rel(element, "modulepreload") {
                        add(href, ResourceType::Script, None);
                    }
                }
                "img" => {
                    for attribute in ["src", "data-src"] {
                        if let Some(src) = element.attr(attribute) {
                            add(src, ResourceType::Image, None);
                        }
                    }
                }
                "script" => add(
                    element.attr("src").unwrap_or_default(),
                    ResourceType::Script,
                    None,
                ),
                "meta" => {
                    let name = element
                        .attr("property")
                        .or_else(|| element.attr("name"))
                        .unwrap_or_default();
                    if [
                        "og:image",
                        "og:image:url",
                        "og:image:secure_url",
                        "twitter:image",
                        "twitter:image:src",
                    ]
                    .iter()
                    .any(|candidate| name.eq_ignore_ascii_case(candidate))
                    {
                        add(
                            element.attr("content").unwrap_or_default(),
                            ResourceType::OpenGraphImage,
                            None,
                        );
                    }
                }
                _ => {}
            }
        }
        if self.markdown {
            document.markdown = Some(self.to_markdown(html)?);
        }
        Ok(document)
    }

    fn to_markdown(&self, mut html: Html) -> Result<String> {
        let mut exclusions = vec![selector(
            "head, script, style, noscript, template, svg, canvas, iframe",
        )];
        if self.only_main_content {
            exclusions.push(selector(
                "nav, header, footer, aside, form, [role=navigation]",
            ));
        }
        exclusions.extend(self.excludes.iter().cloned());
        let removed: Vec<_> = exclusions
            .iter()
            .flat_map(|s| html.select(s).map(|e| e.id()))
            .collect();
        for id in removed {
            if let Some(mut node) = html.tree.get_mut(id) {
                node.detach();
            }
        }

        let main = selector("main, article, [role=main], #main, #main-content, .main-content");
        let body = selector("body");
        let roots: Vec<_> = if !self.includes.is_empty() {
            html.select(&selector("*"))
                .filter(|element| self.includes.iter().any(|s| s.matches(element)))
                .collect()
        } else if self.only_main_content && html.select(&main).next().is_some() {
            html.select(&main).collect()
        } else {
            html.select(&body).collect()
        };
        let ids: HashSet<_> = roots.iter().map(|root| root.id()).collect();
        let mut selected_html = String::new();
        for root in roots {
            if root
                .ancestors()
                .any(|ancestor| ids.contains(&ancestor.id()))
            {
                continue;
            }
            selected_html.push_str(&root.html());
            selected_html.push('\n');
        }
        htmd::convert(&selected_html)
            .map(|markdown| markdown.trim().to_owned())
            .map_err(|error| Error::Extraction(error.to_string()))
    }
}

impl Extractor for HtmlExtractor {
    fn extract(&self, body: &str, base_url: &Url, content_type: &str) -> Result<Document> {
        if body.trim().is_empty() {
            return Ok(Document::default());
        }
        let mime = content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match mime.as_str() {
            "text/html" | "application/xhtml+xml" => self.extract_html(body, base_url),
            "application/xml" | "text/xml" => extract_sitemap(body, base_url),
            mime if mime.ends_with("+xml") => extract_sitemap(body, base_url),
            _ => Ok(Document::default()),
        }
    }
}

fn parse_selector(value: &str) -> Result<Selector> {
    Selector::parse(value)
        .map_err(|error| Error::Configuration(format!("invalid CSS selector {value:?}: {error}")))
}

fn selector(value: &str) -> Selector {
    Selector::parse(value).expect("built-in CSS selector must be valid")
}

fn has_rel(element: ElementRef<'_>, value: &str) -> bool {
    element.attr("rel").is_some_and(|rel| {
        rel.split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case(value))
    })
}

fn bounded_text<'a>(parts: impl IntoIterator<Item = &'a str>, limit: usize) -> Option<String> {
    let mut result = String::new();
    let mut length = 0;
    let mut space = false;
    for character in parts.into_iter().flat_map(str::chars) {
        if length == limit {
            break;
        }
        if character.is_whitespace() {
            space = !result.is_empty();
            continue;
        }
        if space {
            result.push(' ');
            length += 1;
            space = false;
        }
        if length == limit {
            break;
        }
        result.push(character);
        length += 1;
    }
    if result.is_empty() {
        None
    } else {
        Some(result)
    }
}

fn add_link(
    links: &mut Vec<ExtractedLink>,
    seen: &mut HashSet<(Url, ResourceType)>,
    base: &Url,
    value: &str,
    resource_type: ResourceType,
    link_text: Option<String>,
) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    let Ok(mut url) = base.join(value) else {
        return;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return;
    }
    url.set_fragment(None);
    if seen.insert((url.clone(), resource_type)) {
        links.push(ExtractedLink {
            url,
            link_text,
            resource_type,
        });
    }
}

fn extract_sitemap(body: &str, base_url: &Url) -> Result<Document> {
    let mut reader = NsReader::from_str(body);
    let mut document = Document::default();
    let mut stack = Vec::new();
    let mut location = None;
    let mut seen = HashSet::new();
    loop {
        let (namespace, event) = reader
            .read_resolved_event()
            .map_err(|e| Error::Extraction(e.to_string()))?;
        let sitemap_namespace = match namespace {
            ResolveResult::Unbound => true,
            ResolveResult::Bound(ns) => matches!(
                ns.as_ref(),
                b"http://www.sitemaps.org/schemas/sitemap/0.9"
                    | b"https://www.sitemaps.org/schemas/sitemap/0.9"
            ),
            ResolveResult::Unknown(_) => false,
        };
        match event {
            Event::Start(element) => {
                let local = element.local_name();
                let name = if sitemap_namespace {
                    local.as_ref().to_vec()
                } else {
                    Vec::new()
                };
                if stack.is_empty() && !matches!(name.as_slice(), b"urlset" | b"sitemapindex") {
                    return Ok(document);
                }
                if name == b"loc"
                    && stack.len() == 2
                    && ((stack[0] == b"urlset" && stack[1] == b"url")
                        || (stack[0] == b"sitemapindex" && stack[1] == b"sitemap"))
                {
                    location = Some(String::new());
                }
                stack.push(name);
            }
            Event::Text(text) if stack.len() == 3 && location.is_some() => {
                let text = text
                    .xml_content()
                    .map_err(|e| Error::Extraction(e.to_string()))?;
                location.as_mut().unwrap().push_str(&text);
            }
            Event::CData(text) if stack.len() == 3 && location.is_some() => {
                let text = text
                    .decode()
                    .map_err(|e| Error::Extraction(e.to_string()))?;
                location.as_mut().unwrap().push_str(&text);
            }
            Event::GeneralRef(reference) if stack.len() == 3 && location.is_some() => {
                let name = reference
                    .decode()
                    .map_err(|e| Error::Extraction(e.to_string()))?;
                let escaped = format!("&{name};");
                let text = quick_xml::escape::unescape(&escaped)
                    .map_err(|e| Error::Extraction(e.to_string()))?;
                location.as_mut().unwrap().push_str(&text);
            }
            Event::End(_) => {
                if stack.len() == 3
                    && let Some(value) = location.take()
                {
                    add_link(
                        &mut document.links,
                        &mut seen,
                        base_url,
                        &value,
                        ResourceType::Link,
                        None,
                    );
                }
                stack.pop();
            }
            Event::Eof => {
                if !stack.is_empty() {
                    return Err(Error::Extraction("unclosed sitemap element".into()));
                }
                return Ok(document);
            }
            _ => {}
        }
    }
}
