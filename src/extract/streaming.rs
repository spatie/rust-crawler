use std::{borrow::Cow, cell::RefCell, rc::Rc, sync::LazyLock};

use html5ever::{
    tendril::StrTendril,
    tokenizer::{BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts},
};
use lol_html::{
    ElementContentHandlers, HtmlRewriter, Selector, Settings, end_tag,
    errors::RewritingError,
    html_content::{Element as HtmlElement, TextChunk},
};

use crate::{Error, Result};

pub(super) struct Element<'a> {
    pub name: String,
    pub attributes: Vec<(Cow<'a, str>, Cow<'a, str>)>,
    pub text: String,
}

static ELEMENTS: LazyLock<Selector> =
    LazyLock::new(|| selector("html, base, link, a, area[href], img, script[src], meta, title"));
static TEXT: LazyLock<Selector> = LazyLock::new(|| selector("a, title"));
static TREE_REPAIR: LazyLock<Selector> = LazyLock::new(|| {
    selector(
        "table, select, frameset, noscript, object, applet, marquee, foreignObject, desc, mi, mo, mn, ms, mtext, annotation-xml",
    )
});
static TEMPLATE: LazyLock<Selector> = LazyLock::new(|| selector("template"));
static FOREIGN: LazyLock<Selector> = LazyLock::new(|| selector("svg, math"));
static BLOCK: LazyLock<Selector> = LazyLock::new(|| {
    selector(
        "address, article, aside, blockquote, button, details, dialog, div, dl, fieldset, figcaption, figure, footer, form, h1, h2, h3, h4, h5, h6, header, hgroup, hr, li, listing, main, menu, nav, ol, p, pre, section, summary, textarea, ul",
    )
});
static FORMATTING: LazyLock<Selector> =
    LazyLock::new(|| selector("b, i, em, strong, u, s, small, font, nobr"));

fn selector(value: &str) -> Selector {
    value
        .parse()
        .expect("built-in streaming selector must be valid")
}

#[derive(Default)]
struct State {
    active: Vec<usize>,
    text_node: String,
    html_seen: bool,
    template_depth: usize,
    foreign_depth: usize,
}

#[derive(Debug, thiserror::Error)]
#[error("markup requires DOM tree repair")]
struct TreeRepair;

/// A token stream cannot reproduce HTML5 tree repair. Recognized repair cases
/// use the DOM path rather than changing discovery or anchor text.
pub(super) fn parse(body: &str) -> Result<Option<Vec<Element<'_>>>> {
    if body.contains('\0') {
        return Ok(None);
    }
    // End-tag callbacks require 'static; borrowed attributes stay outside State.
    let elements = RefCell::new(Vec::new());
    let state = Rc::new(RefCell::new(State::default()));
    let mut rewriter = HtmlRewriter::new(
        Settings {
            element_content_handlers: vec![
                (
                    Cow::Borrowed(&*ELEMENTS),
                    ElementContentHandlers::default().element(
                        |element: &mut HtmlElement<'_, '_>| {
                            let name = element.tag_name();
                            if element.namespace_uri() != "http://www.w3.org/1999/xhtml" {
                                return Err(TreeRepair.into());
                            }
                            let mut current = state.borrow_mut();
                            if name == "html" {
                                if current.html_seen || current.template_depth > 0 {
                                    return Err(TreeRepair.into());
                                }
                                current.html_seen = true;
                            }
                            if name == "a" && !current.active.is_empty() {
                                return Err(TreeRepair.into());
                            }
                            let attributes = element
                                .attributes()
                                .iter()
                                .filter_map(|attribute| {
                                    // Boolean attributes may not have source spans in lol_html.
                                    let name = match attribute.name_source_location() {
                                        Some(range) => {
                                            let name = &body[range.bytes()];
                                            if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
                                                Cow::Owned(name.to_ascii_lowercase())
                                            } else {
                                                Cow::Borrowed(name)
                                            }
                                        }
                                        None => Cow::Owned(attribute.name()),
                                    };
                                    matches!(
                                        name.as_ref(),
                                        "href"
                                            | "src"
                                            | "data-src"
                                            | "rel"
                                            | "type"
                                            | "as"
                                            | "hreflang"
                                            | "lang"
                                            | "alt"
                                            | "name"
                                            | "property"
                                            | "content"
                                    )
                                    .then(|| {
                                        let value = match attribute.value_source_location() {
                                            Some(range) => Cow::Borrowed(&body[range.bytes()]),
                                            None => Cow::Owned(attribute.value()),
                                        };
                                        (name, decode(value, true))
                                    })
                                })
                                .collect();
                            let text_tag = match name.as_str() {
                                "a" => Some("a"),
                                "title" => Some("title"),
                                _ => None,
                            };
                            let mut elements = elements.borrow_mut();
                            let index = elements.len();
                            elements.push(Element {
                                name,
                                attributes,
                                text: String::new(),
                            });
                            if let Some(name) = text_tag {
                                current.active.push(index);
                                let state = Rc::clone(&state);
                                element.on_end_tag(end_tag!(move |end| {
                                    let mut current = state.borrow_mut();
                                    if end.name() != name {
                                        return Err(TreeRepair.into());
                                    }
                                    current.active.retain(|active| *active != index);
                                    Ok(())
                                }))?;
                            }
                            Ok(())
                        },
                    ),
                ),
                (
                    Cow::Borrowed(&*TEXT),
                    ElementContentHandlers::default().text(|text: &mut TextChunk<'_>| {
                        let mut current = state.borrow_mut();
                        let State {
                            active, text_node, ..
                        } = &mut *current;
                        text_node.push_str(text.as_str());
                        if text.last_in_text_node() {
                            let value = if text.text_type().allows_html_entities() {
                                decode(Cow::Borrowed(text_node), false)
                            } else if text_node.contains('\r') {
                                Cow::Owned(text_node.replace("\r\n", "\n").replace('\r', "\n"))
                            } else {
                                Cow::Borrowed(text_node.as_str())
                            };
                            let mut elements = elements.borrow_mut();
                            for &index in active.iter() {
                                elements[index].text.push_str(&value);
                            }
                            text_node.clear();
                        }
                        Ok(())
                    }),
                ),
                (
                    Cow::Borrowed(&*TREE_REPAIR),
                    ElementContentHandlers::default()
                        .element(|_: &mut HtmlElement<'_, '_>| Err(TreeRepair.into())),
                ),
                (
                    Cow::Borrowed(&*TEMPLATE),
                    ElementContentHandlers::default().element(
                        |element: &mut HtmlElement<'_, '_>| {
                            if !element.can_have_content() || !state.borrow().active.is_empty() {
                                return Err(TreeRepair.into());
                            }
                            state.borrow_mut().template_depth += 1;
                            let state = Rc::clone(&state);
                            element.on_end_tag(end_tag!(move |end| {
                                if end.name() != "template" {
                                    return Err(TreeRepair.into());
                                }
                                state.borrow_mut().template_depth -= 1;
                                Ok(())
                            }))
                        },
                    ),
                ),
                (
                    Cow::Borrowed(&*FOREIGN),
                    ElementContentHandlers::default().element(
                        |element: &mut HtmlElement<'_, '_>| {
                            if !element.can_have_content() {
                                return Err(TreeRepair.into());
                            }
                            state.borrow_mut().foreign_depth += 1;
                            let name = element.tag_name();
                            let state = Rc::clone(&state);
                            element.on_end_tag(end_tag!(move |end| {
                                if end.name() != name {
                                    return Err(TreeRepair.into());
                                }
                                state.borrow_mut().foreign_depth -= 1;
                                Ok(())
                            }))
                        },
                    ),
                ),
                (
                    Cow::Borrowed(&*BLOCK),
                    ElementContentHandlers::default().element(|_: &mut HtmlElement<'_, '_>| {
                        if !state.borrow().active.is_empty() {
                            return Err(TreeRepair.into());
                        }
                        Ok(())
                    }),
                ),
                (
                    Cow::Borrowed(&*FORMATTING),
                    ElementContentHandlers::default().element(
                        |element: &mut HtmlElement<'_, '_>| {
                            if !element.can_have_content() {
                                return Err(TreeRepair.into());
                            }
                            let active = state.borrow().active.clone();
                            let name = element.tag_name();
                            let state = Rc::clone(&state);
                            element.on_end_tag(end_tag!(move |end| {
                                if end.name() != name || state.borrow().active != active {
                                    return Err(TreeRepair.into());
                                }
                                Ok(())
                            }))
                        },
                    ),
                ),
            ],
            ..Settings::new()
        },
        |_: &[u8]| {},
    );
    let result = rewriter
        .write(body.as_bytes())
        .and_then(|()| rewriter.end());
    match result {
        Ok(()) => {
            let current = state.borrow();
            if !current.active.is_empty() || current.template_depth > 0 || current.foreign_depth > 0
            {
                return Ok(None);
            }
            Ok(Some(elements.into_inner()))
        }
        Err(RewritingError::ParsingAmbiguity(_)) => Ok(None),
        Err(RewritingError::ContentHandlerError(error)) if error.is::<TreeRepair>() => Ok(None),
        Err(error) => Err(Error::Extraction(error.to_string())),
    }
}

/// Use the existing HTML5 tokenizer for the uncommon entity-bearing values.
/// Attribute references have different semicolon rules from text references.
fn decode(value: Cow<'_, str>, attribute: bool) -> Cow<'_, str> {
    if !value.contains(['&', '\r']) {
        return value;
    }
    struct Decoded {
        value: RefCell<String>,
        attribute: bool,
    }
    impl TokenSink for Decoded {
        type Handle = ();

        fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
            match token {
                Token::TagToken(tag) if self.attribute => {
                    if let Some(attribute) = tag.attrs.first() {
                        self.value.borrow_mut().push_str(&attribute.value);
                    }
                }
                Token::CharacterTokens(text) if !self.attribute => {
                    self.value.borrow_mut().push_str(&text);
                }
                _ => {}
            }
            TokenSinkResult::Continue
        }
    }
    let input = if attribute {
        format!("<a v=\"{}\">", value.replace('"', "&quot;"))
    } else {
        value.replace('<', "&lt;")
    };
    let tokenizer = Tokenizer::new(
        Decoded {
            value: RefCell::new(String::new()),
            attribute,
        },
        TokenizerOpts::default(),
    );
    let buffer = BufferQueue::default();
    buffer.push_back(StrTendril::from(input));
    let _ = tokenizer.feed(&buffer);
    tokenizer.end();
    Cow::Owned(tokenizer.sink.value.into_inner())
}
