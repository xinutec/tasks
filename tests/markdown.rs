//! A body's markdown as the page draws it: a task named in prose opens that
//! task, and nothing else about the text moves.

use tasks::tasks::markdown::render;

fn links(html: &str) -> usize {
    html.matches("<a ").count()
}

#[test]
fn a_task_named_in_prose_opens_that_task() {
    let html = render("Part of #2219.");
    assert!(
        html.contains(r#"Part of <a href="/t/2219">#2219</a>."#),
        "{html}"
    );
}

#[test]
fn each_of_several_is_linked_and_the_words_between_stay() {
    let html = render("after #1, (#22) and #333");
    assert!(
        html.contains(
            r#"after <a href="/t/1">#1</a>, (<a href="/t/22">#22</a>) and <a href="/t/333">#333</a>"#
        ),
        "{html}"
    );
}

#[test]
fn code_is_left_as_written() {
    let html = render("`#12` and\n\n```\ngrep '#34'\n```\n");
    assert_eq!(links(&html), 0, "{html}");
}

#[test]
fn a_link_is_not_linked_again_inside() {
    let html = render("[see #12](https://example.org/x) and https://example.org/page#34");
    assert_eq!(links(&html), 2, "{html}");
    assert!(!html.contains("/t/"), "{html}");
}

/// `recall#79` named a task in another numbering, and a hex colour is no task.
#[test]
fn another_numbering_is_not_a_task() {
    let html = render("was recall#79, drawn in #000 and #12ab, ticket #007");
    assert_eq!(links(&html), 0, "{html}");
}

#[test]
fn headings_lists_and_tables_link_too() {
    let html = render("## Waits for #5\n\n- then #6\n\n| a |\n| --- |\n| #7 |\n");
    for id in [5, 6, 7] {
        assert!(
            html.contains(&format!(r#"<a href="/t/{id}">#{id}</a>"#)),
            "#{id} in {html}"
        );
    }
}

#[test]
fn raw_html_stays_escaped_beside_a_link() {
    let html = render("a <b>bold</b> word and #5");
    assert!(html.contains("&lt;b&gt;bold&lt;/b&gt;"), "{html}");
    assert!(html.contains(r#"<a href="/t/5">#5</a>"#), "{html}");
}
