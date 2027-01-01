//! Each section of CommonMark 0.31.2 and of GFM's tables, strikethrough, task lists and autolinks, and what `Markdown`
//! leaves out of a text a visitor wrote.

use std::thread;

use sharp_runtime::markdown::ALLOW_RAW_HTML;
use sharp_runtime::markdown::ALLOW_UNSAFE_LINKS;
use sharp_runtime::markdown::AUTOLINKS;
use sharp_runtime::markdown::STRIKETHROUGH;
use sharp_runtime::markdown::TABLES;
use sharp_runtime::markdown::TASK_LISTS;
use sharp_runtime::markdown::html;
use sharp_runtime::markdown::plain_text;
use sharp_runtime::markdown::sharp_markdown_html;
use sharp_runtime::markdown::sharp_markdown_plain_text;
use sharp_runtime::value::Text;

/// The options of a `MarkdownOptions()`.
const DEFAULTS: i64 = TABLES | STRIKETHROUGH | TASK_LISTS | AUTOLINKS;

fn gives(cases: &[(&str, &str)]) {
    for (markdown, expected) in cases {
        assert_eq!(html(markdown, DEFAULTS), *expected, "{markdown:?}");
    }
}

#[test]
fn blocks_read_as_commonmark_says() {
    gives(&[
        (
            "# One\n\nTwo\n===\n\nThree\n---\n\n###### Six #\n",
            "<h1>One</h1>\n<h1>Two</h1>\n<h2>Three</h2>\n<h6>Six</h6>\n",
        ),
        ("####### seven\n\n#none\n", "<p>####### seven</p>\n<p>#none</p>\n"),
        ("a\nb\n\nc  \nd\\\ne\n", "<p>a\nb</p>\n<p>c<br />\nd<br />\ne</p>\n"),
        ("> # Foo\n> bar\nbaz\n", "<blockquote>\n<h1>Foo</h1>\n<p>bar\nbaz</p>\n</blockquote>\n"),
        ("***\n- - -\n", "<hr />\n<hr />\n"),
        (
            "- a\n  - b\n\n    c\n- d\n",
            "<ul>\n<li>a\n<ul>\n<li>\n<p>b</p>\n<p>c</p>\n</li>\n</ul>\n</li>\n<li>d</li>\n</ul>\n",
        ),
        ("7) a\n8) b\n\n1. c\n", "<ol start=\"7\">\n<li>a</li>\n<li>b</li>\n</ol>\n<ol>\n<li>c</li>\n</ol>\n"),
        ("- a\n\n- b\n", "<ul>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>\n"),
        (
            "```rust ignore\nfn main() { \"<&>\" }\n\n```\n",
            "<pre><code class=\"language-rust\">fn main() { \"&lt;&amp;&gt;\" }\n\n</code></pre>\n",
        ),
        ("~~~~\n~~~\n*a*\n~~~~\n", "<pre><code>~~~\n*a*\n</code></pre>\n"),
        ("\ta\n\t  b\n", "<pre><code>a\n  b\n</code></pre>\n"),
        ("", ""),
        ("a\0b\r\nc\rd", "<p>a\u{FFFD}b\nc\nd</p>\n"),
    ]);
}

#[test]
fn inlines_read_as_commonmark_says() {
    gives(&[
        (
            "*a* _b_ **c** __d__ ***e*** snake_case_name",
            "<p><em>a</em> <em>b</em> <strong>c</strong> <strong>d</strong> <em><strong>e</strong></em> snake_case_name</p>\n",
        ),
        ("`` a`b `` `<b>`", "<p><code>a`b</code> <code>&lt;b&gt;</code></p>\n"),
        ("\\*a\\* &copy; &amp; &#35; &nope; \"q\" <", "<p>*a* © &amp; # &amp;nope; \"q\" &lt;</p>\n"),
        (
            "[a *b*](/c \"d & e\") [f][g] [g]\n\n[g]: <h i> 'j'\n",
            "<p><a href=\"/c\" title=\"d &amp; e\">a <em>b</em></a> <a href=\"h%20i\" title=\"j\">f</a> <a href=\"h%20i\" title=\"j\">g</a></p>\n",
        ),
        ("![a *b*](/c.png \"d\")", "<p><img src=\"/c.png\" alt=\"a b\" title=\"d\" /></p>\n"),
        (
            "<https://a.example/?b=1&amp;c=2> <me@a.example>",
            "<p><a href=\"https://a.example/?b=1&amp;c=2\">https://a.example/?b=1&amp;c=2</a> <a href=\"mailto:me@a.example\">me@a.example</a></p>\n",
        ),
    ]);
}

#[test]
fn a_table_needs_its_option() {
    let table = "| a | b | c | d |\n| --- | :-- | :-: | --: |\n| 1 \\| 2 | `x\\|y` | *z* |\n";
    gives(&[(
        table,
        "<table><thead><tr><th>a</th><th style=\"text-align: left\">b</th><th style=\"text-align: center\">c</th><th style=\"text-align: right\">d</th></tr></thead><tbody>\n<tr><td>1 | 2</td><td style=\"text-align: left\"><code>x|y</code></td><td style=\"text-align: center\"><em>z</em></td><td style=\"text-align: right\"></td></tr>\n</tbody></table>\n",
    )]);
    assert_eq!(html("| a |\n| - |\n", DEFAULTS & !TABLES), "<p>| a |\n| - |</p>\n");
}

#[test]
fn strikethrough_needs_its_option() {
    gives(&[
        ("~~Hi~~ Hello, ~there~ world! ~~~no~~~", "<p><del>Hi</del> Hello, <del>there</del> world! ~~~no~~~</p>\n"),
        ("This ~~has a\n\nnew paragraph~~.", "<p>This ~~has a</p>\n<p>new paragraph~~.</p>\n"),
    ]);
    assert_eq!(html("~~Hi~~", DEFAULTS & !STRIKETHROUGH), "<p>~~Hi~~</p>\n");
}

#[test]
fn a_task_list_needs_its_option() {
    gives(&[(
        "- [ ] a\n- [x] b\n- [y] c\n",
        "<ul>\n<li><input disabled=\"\" type=\"checkbox\"/>\na</li>\n<li><input disabled=\"\" type=\"checkbox\" checked=\"\"/>\nb</li>\n<li>[y] c</li>\n</ul>\n",
    )]);
    assert_eq!(html("- [x] b\n", DEFAULTS & !TASK_LISTS), "<ul>\n<li>[x] b</li>\n</ul>\n");
}

/// The HTML of a paragraph, each `{address}` or `{address|text}` of `expected` as its link.
fn links(expected: &str) -> String {
    let parts = expected.split(['{', '}']).enumerate().map(|(at, part)| {
        let (address, text) = part.split_once('|').unwrap_or((part, part));

        if at % 2 == 0 { part.to_owned() } else { format!("<a href=\"{address}\">{text}</a>") }
    });

    format!("<p>{}</p>\n", parts.collect::<String>())
}

#[test]
fn a_bare_address_is_a_link_where_gfm_reads_one() {
    for (markdown, expected) in [
        ("www.commonmark.org/help now", "{http://www.commonmark.org/help|www.commonmark.org/help} now"),
        ("Visit www.a.example/a.b.", "Visit {http://www.a.example/a.b|www.a.example/a.b}."),
        ("(https://a.example/b+(c)))", "({https://a.example/b+(c)}))"),
        ("https://a.example/?b=(c))+d", "{https://a.example/?b=(c))+d}"),
        ("https://a.example/?b=c&hl; d", "{https://a.example/?b=c}&amp;hl; d"),
        ("https://a.example/?b=c&copy;", "{https://a.example/?b=c}©"),
        ("https://a.example/?b=1&amp;c=2&d=3", "{https://a.example/?b=1&amp;c=2&amp;d=3}"),
        ("https://a.example\\<b>", "{https://a.example}&lt;b&gt;"),
        ("http://a.example/he<lp", "{http://a.example/he}&lt;lp"),
        (
            "HTTPS://a.example, ftp://b.example, http://localhost:80/",
            "{HTTPS://a.example}, {ftp://b.example}, {http://localhost:80/}",
        ),
        ("\"https://a.example/b\"", "\"{https://a.example/b}\""),
        (
            "https://a.example/b/__init__.py and https://a.example/*c*/[d]",
            "{https://a.example/b/__init__.py} and {https://a.example/*c*/%5Bd%5D|https://a.example/*c*/[d]}",
        ),
        (
            "**https://a.example/b_c** 詳細は**https://b.example** を",
            "<strong>{https://a.example/b_c}</strong> 詳細は<strong>{https://b.example}</strong> を",
        ),
        ("*a https://b.example/c*", "<em>a {https://b.example/c}</em>"),
        ("https://a.example/å", "{https://a.example/%C3%A5|https://a.example/å}"),
        ("https://a.example/b>c", "{https://a.example/b%3Ec|https://a.example/b&gt;c}"),
        ("a.b-c_d+e@f.example. x@y", "{mailto:a.b-c_d+e@f.example|a.b-c_d+e@f.example}. x@y"),
        ("a@b.example- a@b.example_ a@b+c.example", "a@b.example- a@b.example_ a@b+c.example"),
        ("mailto:a@b.example/ xmpp:a@b.example/c@d.", "{mailto:a@b.example}/ {xmpp:a@b.example/c@d}."),
        ("www.a_b.example www._a.b.example", "www.a_b.example {http://www._a.b.example|www._a.b.example}"),
        (
            "xwww.a.example xhttps://a.example www. www.( https:// //a.example",
            "xwww.a.example xhttps://a.example www. www.( https:// //a.example",
        ),
        (
            "`https://a.example` [b](https://c.example) [www.d.example](/e)",
            "<code>https://a.example</code> {https://c.example|b} {/e|www.d.example}",
        ),
    ] {
        assert_eq!(html(markdown, DEFAULTS), links(expected), "{markdown:?}");
    }
    gives(&[
        ("    https://a.example\n", "<pre><code>https://a.example\n</code></pre>\n"),
        ("![https://a.example](b)", "<p><img src=\"b\" alt=\"https://a.example\" /></p>\n"),
        (
            "| www.a.example/b\\|c |\n| - |\n|www.d.example|\n",
            "<table><thead><tr><th><a href=\"http://www.a.example/b%7Cc\">www.a.example/b|c</a></th></tr></thead><tbody>\n<tr><td><a href=\"http://www.d.example\">www.d.example</a></td></tr>\n</tbody></table>\n",
        ),
        (
            ">www.a.example\nhttps://b.example\n",
            "<blockquote>\n<p><a href=\"http://www.a.example\">www.a.example</a>\n<a href=\"https://b.example\">https://b.example</a></p>\n</blockquote>\n",
        ),
    ]);
    let bare = "www.a.example https://b.example c@d.example";
    assert_eq!(html(bare, DEFAULTS & !AUTOLINKS), format!("<p>{bare}</p>\n"));
    assert_eq!(html("<https://b.example>", 0), links("{https://b.example}"));
}

#[test]
fn raw_html_is_left_out_unless_it_is_allowed() {
    gives(&[
        ("<script>alert(1)</script>", ""),
        ("<img src=x onerror=alert(1)>", ""),
        ("a <img src=x onerror=alert(1)> b <b onclick='x'>c</b><!-- d -->", "<p>a  b c</p>\n"),
        ("a\n\n<div onclick=x>\n\n*b*\n\n</div>\n\nc", "<p>a</p>\n<p><em>b</em></p>\n<p>c</p>\n"),
        ("- <iframe src=x></iframe>\n- <svg onload=alert(1)>\n", "<ul>\n<li></li>\n<li></li>\n</ul>\n"),
        ("![<b onx>](a)", "<p><img src=\"a\" alt=\"\" /></p>\n"),
        ("&lt;script&gt; \\<b>", "<p>&lt;script&gt; &lt;b&gt;</p>\n"),
        (
            "```\"><script>\n</code><script>\n```\n",
            "<pre><code class=\"language-&quot;&gt;&lt;script&gt;\">&lt;/code&gt;&lt;script&gt;\n</code></pre>\n",
        ),
        (
            "[a](<b\"onclick=\"c> 'd\"><script>')",
            "<p><a href=\"b%22onclick=%22c\" title=\"d&quot;&gt;&lt;script&gt;\">a</a></p>\n",
        ),
        (
            "https://a.example/\"onclick=\"b",
            "<p><a href=\"https://a.example/%22onclick=%22b\">https://a.example/\"onclick=\"b</a></p>\n",
        ),
    ]);
    let kept = "<div class=\"a\">b</div>\n";
    assert_eq!(html(kept, ALLOW_RAW_HTML), kept);
    assert_eq!(html("a <b>c</b>", ALLOW_RAW_HTML), "<p>a <b>c</b></p>\n");
}

#[test]
fn a_link_that_runs_script_is_its_text_unless_it_is_allowed() {
    for address in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html;base64,PHNjcmlwdD4=",
        "data:image/svg+xml,x",
        "javascript&colon;alert(1)",
        "&#106;avascript&#58;alert(1)",
        "java&#10;script&#x3a;alert(1)",
        "java&Tab;script:alert(1)",
        "&#1;javascript:alert(1)",
        "javascript\\:alert(1)",
        "<&#32;javascript:alert(1)>",
    ] {
        gives(&[
            (&format!("[click *me*]({address})"), "<p>click <em>me</em></p>\n"),
            (&format!("![click]({address})"), "<p>click</p>\n"),
            (&format!("[click][a]\n\n[a]: {address}\n"), "<p>click</p>\n"),
        ]);
    }
    gives(&[
        ("<javascript:alert(1)>", "<p>javascript:alert(1)</p>\n"),
        (
            "[![a](data:b)](https://c.example) [![d](e)](javascript:f)",
            "<p><a href=\"https://c.example\">a</a> <img src=\"e\" alt=\"d\" /></p>\n",
        ),
        (
            "[a](/javascript:b) [c](#data:d) [e](mailto:f)",
            "<p><a href=\"/javascript:b\">a</a> <a href=\"#data:d\">c</a> <a href=\"mailto:f\">e</a></p>\n",
        ),
        ("[a](java%0Ascript:b)", "<p><a href=\"java%0Ascript:b\">a</a></p>\n"),
    ]);
    assert_eq!(html("[a](javascript:b)", ALLOW_UNSAFE_LINKS), "<p><a href=\"javascript:b\">a</a></p>\n");
}

#[test]
fn plain_text_is_what_a_reader_sees() {
    for (markdown, expected) in [
        (
            "# Hello *there*\n\nThis is **bold**,\n`code` and [a link](https://a.example \"t\").\n",
            "Hello there\n\nThis is bold, code and a link.",
        ),
        ("Tom &amp; Jo &lt;3 &copy; \\*x\\* &nbsp;", "Tom & Jo <3 © *x* \u{A0}"),
        ("- a\n- b\n  1. c\n  2. d\n- e\n\nf", "a\nb\nc\nd\ne\n\nf"),
        ("- a\n\n  b\n- c\n", "a\n\nb\n\nc"),
        ("- [x] done\n- [ ] ~~open~~\n", "done\nopen"),
        ("| a | b |\n|---|---|\n| *1* |  |\n| | 2 |\n\nend", "a b\n1\n2\n\nend"),
        ("> quote\n> more\n\n***\n\n![alt *text*](a.png)", "quote more\n\nalt text"),
        ("a\n\n```php\n  if (a &amp; b) {  \n\n  }  \n```\n\nb", "a\n\n  if (a &amp; b) {  \n\n  }  \n\nb"),
        ("- a\n  ```\n  b\n  ```\n- c\n", "a\nb\n\nc"),
        ("```\n```\n\na", "a"),
        ("a  \nb\\\nc<br>d <BR/> e", "a\nb\nc\nd\ne"),
        ("a <img src=x> b <!-- c --> d <b>e</b>\n<i>\nf <i>", "a b d e f"),
        ("a\n\n<script>alert(1)</script>\n\n<div>b</div>\n\nc", "a\n\nc"),
        ("<https://a.example/?b&amp;c> www.d.example [x](javascript:y)", "https://a.example/?b&c www.d.example x"),
        ("  \n\n", ""),
    ] {
        assert_eq!(plain_text(markdown), expected, "{markdown:?}");
    }
}

#[test]
fn a_byte_that_is_no_utf8_reads_as_the_replacement_character() {
    use std::mem::ManuallyDrop;

    let markdown = ManuallyDrop::new(Text::new(b"*a\xFF* www.b.example".to_vec()));
    let html = sharp_markdown_html(ManuallyDrop::new(Text::clone(&markdown)), TABLES);
    assert_eq!(&*html, "<p><em>a\u{FFFD}</em> www.b.example</p>\n".as_bytes());
    assert_eq!(&*sharp_markdown_plain_text(markdown), "a\u{FFFD} www.b.example".as_bytes());
}

/// A visitor's text of one repeated part, 64 KiB long. A reader that calls itself for each part ends the thread on it,
/// and one that reads the rest again for each part never ends.
#[test]
fn a_text_written_to_take_long_is_read_on_a_small_stack() {
    let reader = thread::Builder::new().stack_size(256 * 1024).spawn(|| {
        for part in [
            "[",
            "![a](",
            "**a *b ",
            "> ",
            "- ",
            "`a``",
            "<a ",
            "&a;",
            "(www.",
            "_www.a_",
            "www.a(",
            "xwww.a.b/",
            "a@",
            "https://a_b.",
            "http://",
            "https://a.b/(",
            ")",
            "a.b@c.",
            "[a](javascript:",
            "| a ",
            "&#",
            "~~a~",
            "<!--",
        ] {
            let text = part.repeat(64 * 1024 / part.len());
            assert!(html(&text, DEFAULTS).len() < 64 * text.len(), "{part}");
            assert!(plain_text(&text).len() <= text.len(), "{part}");
        }
    });
    assert!(reader.is_ok_and(|reader| reader.join().is_ok()));
}
