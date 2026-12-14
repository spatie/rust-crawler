//! HTML discovery is independent of the content selected for Markdown output.

use std::collections::{BTreeMap, HashSet};

use quick_xml::{events::Event, name::ResolveResult, reader::NsReader};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{Error, Result};

mod streaming;

/// Every relative link repeats the base URL, so the resolved URLs of a page
/// can take far more memory than the page itself. Links beyond this many bytes
/// of resolved URLs per document are dropped.
const MAX_URL_BYTES_PER_DOCUMENT: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceType {
    #[default]
    Link,
    Sitemap,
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MalformedLink {
    pub url: String,
    pub error: String,
    #[serde(default)]
    pub resource_type: ResourceType,
    #[serde(default)]
    pub link_text: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageMetadata {
    pub title: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    pub canonical: Option<Url>,
    pub open_graph: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Document {
    pub title: Option<String>,
    pub description: Option<String>,
    pub metadata: PageMetadata,
    pub markdown: Option<String>,
    pub links: Vec<ExtractedLink>,
    pub malformed_links: Vec<MalformedLink>,
    pub is_sitemap: bool,
    pub may_index: bool,
    pub may_follow: bool,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            title: None,
            description: None,
            metadata: PageMetadata::default(),
            markdown: None,
            links: Vec::new(),
            malformed_links: Vec::new(),
            is_sitemap: false,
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
#[must_use]
pub struct HtmlExtractor {
    markdown: bool,
    only_main_content: bool,
    follow_nofollow: bool,
    resources: HashSet<ResourceType>,
    additional_html_mime_types: HashSet<String>,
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

    /// Parse an additional media type as HTML, for servers that mislabel pages.
    /// This controls extraction, not whether the response emits a page event.
    pub fn also_parse_mime_type(mut self, mime: &str) -> Self {
        self.additional_html_mime_types
            .insert(mime.trim().to_ascii_lowercase());
        self
    }

    pub fn extract_all(mut self) -> Self {
        self.resources.extend([
            ResourceType::Image,
            ResourceType::Script,
            ResourceType::Stylesheet,
            ResourceType::OpenGraphImage,
        ]);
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
        if !self.markdown {
            if let Some(elements) = streaming::parse(body)? {
                return Ok(self.extract_elements(elements.iter().map(Element::Stream), base_url));
            }
            tracing::debug!("using DOM extraction for HTML tree repair");
        }
        let html = Html::parse_document(body);
        let mut document = self.extract_elements(
            html.tree
                .nodes()
                .filter_map(ElementRef::wrap)
                .map(Element::Dom),
            base_url,
        );
        if self.markdown {
            document.markdown = Some(self.to_markdown(html)?);
        }
        Ok(document)
    }

    fn extract_elements<'a>(
        &self,
        elements: impl Iterator<Item = Element<'a>> + Clone,
        base_url: &Url,
    ) -> Document {
        let mut document = Document::default();
        let mut base_href = None;
        let mut canonical_href = None;
        let mut title_seen = false;
        for element in elements.clone() {
            match element.name() {
                "base" if base_href.is_none() => base_href = element.attr("href"),
                "html" => {
                    document.metadata.language = element
                        .attr("lang")
                        .and_then(|language| bounded_text([language], 128));
                }
                "link" if canonical_href.is_none() && has_rel(element, "canonical") => {
                    canonical_href = element.attr("href");
                }
                "title" if !title_seen => {
                    title_seen = true;
                    document.title = element.text(1024);
                }
                "meta" => {}
                _ => continue,
            }
            if element.name() != "meta" {
                continue;
            }
            let meta = element;
            let name = meta.attr("name").unwrap_or_default();
            let value = meta.attr("content").unwrap_or_default();
            if name.eq_ignore_ascii_case("description") && document.description.is_none() {
                document.description = bounded_text(std::iter::once(value), 4096);
            }
            if let Some(property) = meta.attr("property").or_else(|| meta.attr("name")) {
                let property = property.to_ascii_lowercase();
                if property.starts_with("og:")
                    && let Some(value) = bounded_text([value], 4096)
                {
                    document
                        .metadata
                        .open_graph
                        .entry(property)
                        .or_default()
                        .push(value);
                }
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

        let base = base_href
            .and_then(|href| resolve_http_url(base_url, href).ok().flatten())
            .unwrap_or_else(|| base_url.clone());
        document.metadata.canonical =
            canonical_href.and_then(|href| resolve_http_url(&base, href).ok().flatten());

        let mut seen = Seen::default();
        let mut remaining_url_bytes = MAX_URL_BYTES_PER_DOCUMENT;
        for element in elements {
            let mut add = |value: &str, resource_type, link_text| {
                if remaining_url_bytes == 0 {
                    return;
                }
                if resource_type != ResourceType::Link && !self.resources.contains(&resource_type) {
                    return;
                }
                if resource_type == ResourceType::Link
                    && !self.follow_nofollow
                    && has_rel(element, "nofollow")
                {
                    return;
                }
                let resolved = resolve_http_url(&base, value);
                if let Ok(Some(url)) = &resolved {
                    remaining_url_bytes = remaining_url_bytes.saturating_sub(url.as_str().len());
                }
                if resource_type == ResourceType::Link
                    && match &resolved {
                        Ok(Some(url)) => url.path().contains("/tel:"),
                        // Preserve phone-path filtering for references repaired by Url::join.
                        Err(_) => base
                            .join(value)
                            .is_ok_and(|url| url.path().contains("/tel:")),
                        Ok(None) => false,
                    }
                {
                    return;
                }
                add_link(
                    &mut document.links,
                    &mut document.malformed_links,
                    &mut seen,
                    resolved,
                    value,
                    resource_type,
                    link_text,
                );
            };
            match element.name() {
                "a" | "area" => {
                    if let Some(href) = element.attr("href") {
                        let text = element.text(512).or_else(|| {
                            element.attr("alt").and_then(|alt| bounded_text([alt], 512))
                        });
                        add(href, ResourceType::Link, text);
                    }
                }
                "link" => {
                    let href = element.attr("href").unwrap_or_default();
                    if has_rel(element, "next")
                        || has_rel(element, "prev")
                        || element.attr("hreflang").is_some()
                        || (has_rel(element, "alternate")
                            && element
                                .attr("type")
                                .is_some_and(|v| v.eq_ignore_ascii_case("text/html")))
                    {
                        add(href, ResourceType::Link, None);
                    }
                    if has_rel(element, "stylesheet")
                        || element
                            .attr("as")
                            .is_some_and(|v| v.eq_ignore_ascii_case("style"))
                        || element
                            .attr("type")
                            .is_some_and(|v| v.eq_ignore_ascii_case("text/css"))
                    {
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
        document.metadata.title.clone_from(&document.title);
        document
            .metadata
            .description
            .clone_from(&document.description);
        document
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
        if self.additional_html_mime_types.contains(&mime) {
            return self.extract_html(body, base_url);
        }
        // HTML has no CDATA sections, so XML parsed as HTML would turn escaped
        // text inside them into elements. Without a media type, an XML
        // declaration (also after a byte order mark or whitespace) means XML.
        let xml = body.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
        if mime.is_empty() && xml.starts_with("<?xml") {
            return extract_sitemap(xml, base_url);
        }
        match mime.as_str() {
            "" | "text/html" | "application/xhtml+xml" => self.extract_html(body, base_url),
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

#[derive(Clone, Copy)]
enum Element<'a> {
    Dom(ElementRef<'a>),
    Stream(&'a streaming::Element<'a>),
}

impl<'a> Element<'a> {
    fn name(self) -> &'a str {
        match self {
            Self::Dom(element) => element.value().name(),
            Self::Stream(element) => &element.name,
        }
    }

    fn attr(self, name: &str) -> Option<&'a str> {
        match self {
            Self::Dom(element) => element.attr(name),
            Self::Stream(element) => element
                .attributes
                .iter()
                .find(|(key, _)| key.as_ref() == name)
                .map(|(_, value)| value.as_ref()),
        }
    }

    fn text(self, limit: usize) -> Option<String> {
        match self {
            Self::Dom(element) => bounded_text(own_text(element), limit),
            Self::Stream(element) => bounded_text([element.text.as_str()], limit),
        }
    }
}

/// The text of an element, read lazily so it stops at the length limit. Text
/// of a nested link belongs to that link only: otherwise every link around it
/// would walk and copy the same text, which is quadratic for deep nesting.
fn own_text<'a>(element: ElementRef<'a>) -> impl Iterator<Item = &'a str> {
    let mut next = element.first_child();
    let mut depth = 0usize;
    std::iter::from_fn(move || {
        while let Some(node) = next {
            let descend = match node.value() {
                scraper::Node::Element(child) => child.name() != "a" && node.has_children(),
                _ => false,
            };
            next = if descend {
                depth += 1;
                node.first_child()
            } else {
                let mut current = node;
                loop {
                    if let Some(sibling) = current.next_sibling() {
                        break Some(sibling);
                    }
                    if depth == 0 {
                        break None;
                    }
                    depth -= 1;
                    current = current.parent()?;
                }
            };
            if let scraper::Node::Text(text) = node.value() {
                return Some(&**text);
            }
        }
        None
    })
}

fn has_rel(element: Element<'_>, value: &str) -> bool {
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

/// URLs already added to a document. Malformed references deduplicate by raw
/// value; a set keeps that linear, as a page decides how many there are.
#[derive(Default)]
struct Seen {
    links: HashSet<(Url, ResourceType)>,
    malformed: HashSet<(String, ResourceType)>,
}

fn add_link(
    links: &mut Vec<ExtractedLink>,
    malformed: &mut Vec<MalformedLink>,
    seen: &mut Seen,
    resolved: std::result::Result<Option<Url>, String>,
    value: &str,
    resource_type: ResourceType,
    link_text: Option<String>,
) {
    let mut url = match resolved {
        Ok(Some(url)) => url,
        Ok(None) => return,
        Err(error) => {
            if seen.malformed.insert((value.to_owned(), resource_type)) {
                malformed.push(MalformedLink {
                    url: value.to_owned(),
                    error,
                    resource_type,
                    link_text,
                });
            }
            return;
        }
    };
    url.set_fragment(None);
    if seen.links.insert((url.clone(), resource_type)) {
        links.push(ExtractedLink {
            url,
            link_text,
            resource_type,
        });
    }
}

fn resolve_http_url(base: &Url, value: &str) -> std::result::Result<Option<Url>, String> {
    if value.bytes().any(|c| c.is_ascii_control()) {
        return Err("URL contains control characters".into());
    }
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if let Some(authority) = value.strip_prefix("//")
        && (authority.is_empty() || authority.starts_with(['/', '\\', '?', '#']))
    {
        return Err("HTTP URL must contain a non-empty authority after //".into());
    }
    if let Some((scheme, authority)) = value.split_once(':')
        && (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && (!authority.starts_with("//")
            || authority[2..].starts_with(['/', '\\', '?', '#'])
            || authority.len() == 2)
    {
        // WHATWG parsing repairs these references; PHP reports them as malformed.
        return Err("HTTP URL must contain a non-empty authority after //".into());
    }
    if value.contains('\\') {
        return Err("URL contains a backslash".into());
    }
    let url = base.join(value).map_err(|error| error.to_string())?;
    Ok(matches!(url.scheme(), "http" | "https").then_some(url))
}

fn extract_sitemap(body: &str, base_url: &Url) -> Result<Document> {
    let mut reader = NsReader::from_str(body);
    let mut document = Document::default();
    let mut stack = Vec::new();
    let mut location = None;
    let mut seen = Seen::default();
    loop {
        let (namespace, event) = reader
            .read_resolved_event()
            .map_err(|e| Error::Extraction(e.to_string()))?;
        let sitemap_namespace = match namespace {
            ResolveResult::Unbound => true,
            ResolveResult::Bound(ns) => matches!(
                ns.as_ref(),
                "http://www.sitemaps.org/schemas/sitemap/0.9"
                    | "https://www.sitemaps.org/schemas/sitemap/0.9"
            ),
            ResolveResult::Unknown(_) => false,
        };
        match event {
            Event::Start(element) => {
                let local = element.local_name();
                let name = if sitemap_namespace {
                    local.as_ref().to_owned()
                } else {
                    String::new()
                };
                if stack.is_empty() && !matches!(name.as_str(), "urlset" | "sitemapindex") {
                    return Ok(document);
                }
                if stack.is_empty() {
                    document.is_sitemap = true;
                }
                if name == "loc"
                    && stack.len() == 2
                    && ((stack[0] == "urlset" && stack[1] == "url")
                        || (stack[0] == "sitemapindex" && stack[1] == "sitemap"))
                {
                    location = Some(String::new());
                }
                stack.push(name);
            }
            Event::Empty(element) if stack.is_empty() => {
                document.is_sitemap = sitemap_namespace
                    && matches!(element.local_name().as_ref(), "urlset" | "sitemapindex");
                return Ok(document);
            }
            Event::Text(text) if stack.len() == 3 && location.is_some() => {
                let text = text.xml11_content();
                location.as_mut().unwrap().push_str(&text);
            }
            Event::CData(text) if stack.len() == 3 && location.is_some() => {
                location.as_mut().unwrap().push_str(text.as_ref());
            }
            Event::GeneralRef(reference) if stack.len() == 3 && location.is_some() => {
                let name = reference.as_ref();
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
                        &mut document.malformed_links,
                        &mut seen,
                        resolve_http_url(base_url, value.trim()),
                        value.trim(),
                        if stack[0] == "sitemapindex" {
                            ResourceType::Sitemap
                        } else {
                            ResourceType::Link
                        },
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
