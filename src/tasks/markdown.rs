//! A body's markdown, as the HTML the page draws.

use comrak::nodes::{AstNode, NodeLink, NodeValue};
use comrak::{Arena, Options, format_html, parse_document};

use crate::tasks::lifecycle::mentions;

/// Render a body (tables, strikethrough and task lists are in use). Raw HTML is
/// escaped, not dropped, so it stays visible. A task named in prose links to it
/// ([`mentions`]).
pub fn render(md: &str) -> String {
    let mut options = Options::default();
    options.extension.table = true;
    options.extension.strikethrough = true;
    options.extension.tasklist = true;
    options.extension.autolink = true;
    options.render.escape = true;
    let arena = Arena::new();
    let root = parse_document(&arena, md, &options);
    link_tasks(&arena, root);
    let mut html = String::new();
    format_html(root, &options, &mut html).expect("writing to a String cannot fail");
    html
}

fn is_text(node: &AstNode<'_>) -> bool {
    matches!(node.data.borrow().value, NodeValue::Text(_))
}

fn is_link(node: &AstNode<'_>) -> bool {
    matches!(
        node.data.borrow().value,
        NodeValue::Link(_) | NodeValue::Image(_)
    )
}

/// Replace each task named in running text with a link to it. Code is not text
/// to the parser, and a link is left as its author made it.
fn link_tasks<'a>(arena: &'a Arena<'a>, root: &'a AstNode<'a>) {
    let texts: Vec<&AstNode<'a>> = root
        .descendants()
        .filter(|node| is_text(node) && !node.ancestors().any(is_link))
        .collect();
    let piece = |value: NodeValue| &*arena.alloc(AstNode::from(value));
    let words = |text: &str| piece(NodeValue::Text(text.to_string().into()));
    for node in texts {
        let NodeValue::Text(text) = node.data.borrow().value.clone() else {
            continue;
        };
        let named = mentions(&text);
        if named.is_empty() {
            continue;
        }
        let mut done = 0;
        for (span, id) in named {
            node.insert_before(words(&text[done..span.start]));
            let link = piece(NodeValue::Link(Box::new(NodeLink {
                url: format!("/t/{id}"),
                title: String::new(),
            })));
            link.append(words(&text[span.clone()]));
            node.insert_before(link);
            done = span.end;
        }
        node.insert_before(words(&text[done..]));
        node.detach();
    }
}
