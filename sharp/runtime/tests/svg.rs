//! The vectors are DOMPurify's, OWASP's and svg-sanitize's for SVG, each as a document of its own.

use sharp_runtime::svg::Options;
use sharp_runtime::svg::Refusal;
use sharp_runtime::svg::sanitize;

const ROOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg">"#;

/// What is written of `body` in an `svg` that declares `xlink`.
#[track_caller]
fn inside(body: &str) -> String {
    inside_with(body, &Options::default())
}

#[track_caller]
fn inside_with(body: &str, options: &Options<'_>) -> String {
    let input = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:x="urn:x">{body}</svg>"#
    );
    let svg = match sanitize(input.as_bytes(), options) {
        Ok(svg) => svg,
        Err(refusal) => panic!("{body} is refused: {refusal:?}"),
    };
    let rest = svg.strip_prefix(r#"<svg xmlns="http://www.w3.org/2000/svg""#).unwrap_or_default();
    let rest = rest.strip_prefix(r#" xmlns:xlink="http://www.w3.org/1999/xlink""#).unwrap_or(rest);

    match rest.strip_prefix('>').and_then(|rest| rest.strip_suffix("</svg>")) {
        Some(body) => body.to_owned(),
        None if rest == "/>" => String::new(),
        None => panic!("{svg} is no whole svg"),
    }
}

fn repeated(count: usize, part: impl Fn(usize) -> String) -> String {
    (0..count).map(part).collect::<Vec<_>>().concat()
}

fn refusal(input: &str) -> Option<Refusal> {
    sanitize(input.as_bytes(), &Options::default()).err()
}

#[test]
fn an_element_no_list_names_goes_with_all_it_holds() {
    for body in [
        "<script>alert(1)</script>",
        r#"<script href="https://evil.example/x.js"/>"#,
        r#"<script xlink:href="data:,alert(1)"/>"#,
        "<script><![CDATA[alert(1)]]></script>",
        "<SCRIPT>alert(1)</SCRIPT>",
        "<scr\u{131}pt>alert(1)</scr\u{131}pt>",
        "<x:script>alert(1)</x:script>",
        r#"<script xmlns="http://www.w3.org/1999/xhtml">alert(1)</script>"#,
        r#"<path xmlns="http://www.w3.org/1999/xhtml" d="M0 0"/>"#,
        r#"<foreignObject><body xmlns="http://www.w3.org/1999/xhtml" onload="alert(1)"/></foreignObject>"#,
        "<foreignObject><g><path d='M0 0'/></g></foreignObject>",
        r#"<iframe src="javascript:alert(1)"/>"#,
        r#"<object data="javascript:alert(1)"/>"#,
        r#"<embed src="javascript:alert(1)"/>"#,
        r#"<img src="x" onerror="alert(1)"/>"#,
        r#"<audio src="x" onerror="alert(1)"/>"#,
        r#"<handler type="application/javascript" xmlns:ev="http://www.w3.org/2001/xml-events" ev:event="load">alert(1)</handler>"#,
        r#"<listener event="load" handler="\#x"/>"#,
        r#"<animate attributeName="href" values="javascript:alert(1)"/>"#,
        r#"<animate attributeName="xlink:href" to="javascript:alert(1)" begin="0s"/>"#,
        r#"<animate onbegin="alert(1)" attributeName="x" dur="1s"/>"#,
        r##"<set attributeName="xlink:href" to="javascript:alert(1)"/>"##,
        r#"<set attributeName="onmouseover" to="alert(1)"/>"#,
        "<unknown><path d='M0 0'/></unknown>",
        "<metadata><x:rdf/></metadata>",
        "<!-- <script>alert(1)</script> -->",
        "<?xml-stylesheet href=\"javascript:alert(1)\"?>",
        "<?php system('id'); ?>",
    ] {
        assert_eq!(inside(body), "", "{body}");
    }
}

#[test]
fn elements_nested_to_rebuild_a_script_are_gone_whole() {
    assert_eq!(inside("<g><script><g><script/></g>alert(1)</script><path/></g>"), "<g><path/></g>");
    assert_eq!(inside("<g>&lt;script&gt;alert(1)&lt;/script&gt;</g>"), "<g>&lt;script&gt;alert(1)&lt;/script&gt;</g>");
    assert_eq!(
        inside("<text><![CDATA[</text><script>alert(1)</script>]]></text>"),
        "<text>&lt;/text&gt;&lt;script&gt;alert(1)&lt;/script&gt;</text>"
    );
    assert!(matches!(refusal("<svg><scr<script>ipt>alert(1)</scr</script>ipt></svg>"), Some(Refusal::Xml(_))));
}

#[test]
fn a_title_and_a_description_hold_text_alone() {
    assert_eq!(
        inside("<title>Logo<style>&lt;/style&gt;&lt;img src=x onerror=alert(1)&gt;</style></title>"),
        "<title>Logo</title>"
    );
    assert_eq!(inside("<desc><a href='https://a.example'>x</a>A &amp; B</desc>"), "<desc>A &amp; B</desc>");
}

#[test]
fn an_event_handler_and_any_other_unknown_attribute_are_left_out() {
    for attribute in [
        r#"onload="alert(1)""#,
        r#"onerror="alert(1)""#,
        r#"onclick="alert(1)""#,
        r#"ONLOAD="alert(1)""#,
        r#"onLoad="alert(1)""#,
        "onfocusin='alert(1)'",
        "onbegin='alert(1)'",
        "x:onload='alert(1)'",
        "x:href='javascript:alert(1)'",
        "src='javascript:alert(1)'",
        "xml:base='javascript:alert(1)'",
        "data-bind='alert(1)'",
        "xlink:actuate='onLoad'",
        "target='_blank'",
        "ping='https://evil.example'",
        "ON\u{17f}='x'",
    ] {
        assert_eq!(inside(&format!("<rect {attribute} width=\"1\"/>")), r#"<rect width="1"/>"#, "{attribute}");
    }
    assert_eq!(
        sanitize(br#"<svg onload="alert(1)" viewBox="0 0 1 1"/>"#, &Options::default()),
        Ok(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#.to_owned())
    );
}

#[test]
fn an_address_that_could_run_code_is_left_out() {
    for address in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        " javascript:alert(1)",
        "java&#9;script:alert(1)",
        "java&#10;script:alert(1)",
        "java&#13;script:alert(1)",
        "&#x6A;avascript:alert(1)",
        "\u{a0}javascript:alert(1)",
        "\u{2028}javascript:alert(1)",
        "java\u{200b}script\u{85}:alert(1)",
        "javascript&#58;alert(1)",
        "vbscript:msgbox(1)",
        "livescript:alert(1)",
        "data:text/html,&lt;script>alert(1)&lt;/script>",
        "data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==",
        "data:image/svg+xml,&lt;svg onload='alert(1)'/>",
        "data:image/png,text/html",
        "data:,x",
        "blob:https://a.example/1",
        "file:///etc/passwd",
        "filesystem:https://a.example/x",
        "feed:javascript:alert(1)",
        "view-source:javascript:alert(1)",
    ] {
        for name in ["href", "xlink:href"] {
            assert_eq!(inside(&format!("<a {name}=\"{address}\"/>")), "<a/>", "{address}");
        }
    }
    for address in [
        "data:text/html,x",
        "data:image/svg+xml;base64,PHN2Zy8+",
        "data:IMAGE/SVG+XML,x",
        "data:image/pngx,x",
        "javascript:alert(1)",
    ] {
        assert_eq!(inside(&format!("<image href=\"{address}\"/>")), "<image/>", "{address}");
    }
}

#[test]
fn a_link_and_an_image_keep_an_address_that_runs_nothing() {
    for address in [
        "https://a.example/?a=1&amp;b=2",
        "http://a.example",
        "mailto:a@a.example",
        "tel:+1",
        "/about",
        "b/../c",
        "#top",
        "//a.example/x",
    ] {
        let link = format!("<a href=\"{address}\"/>");
        assert_eq!(inside(&link), link);
    }
    for kind in ["png", "jpeg", "gif", "webp"] {
        let image = format!("<image href=\"data:image/{kind};base64,iVBORw0KGgo=\"/>");
        assert_eq!(inside(&image), image);
    }
    assert_eq!(
        inside("<image xlink:href=\"data:image/png;base64,iVBO\nRw0K\"/>"),
        r#"<image xlink:href="data:image/png;base64,iVBO Rw0K"/>"#
    );
}

#[test]
fn only_a_link_and_an_image_leave_the_document() {
    for address in [
        "https://evil.example/x.svg#a",
        "//evil.example/x.svg#a",
        "/x.svg#a",
        "x.svg#a",
        "data:image/svg+xml,&lt;svg id='a'/>#a",
        "data:image/png;base64,AAAA",
        "\u{a0}#a",
        "",
    ] {
        for element in ["use", "linearGradient", "pattern", "filter", "textPath", "mpath"] {
            let body = format!("<{element} href=\"{address}\" xlink:href=\"{address}\"/>");
            assert_eq!(inside(&body), format!("<{element}/>"), "{body}");
        }
    }
    for body in [r##"<use href="#a"/>"##, r##"<use xlink:href="#a"/>"##, r##"<textPath href="#a">x</textPath>"##] {
        assert_eq!(inside(body), body);
    }
}

#[test]
fn css_keeps_what_loads_and_runs_nothing() {
    for (style, kept) in [
        ("fill:red;stroke:#000", "fill:red;stroke:#000"),
        ("fill:rgb(1,2,3);transform:rotate(45deg)", "fill:rgb(1,2,3);transform:rotate(45deg)"),
        ("background:url(javascript:alert(1));fill:red", "fill:red"),
        ("fill:red;background:url('https://evil.example/?a;b');stroke:red", "fill:red;stroke:red"),
        ("background:URL (x);fill:red", "background:URL (x);fill:red"),
        ("background:u\\72l(https://evil.example)", ""),
        ("background:\\75\\72\\6c(x);fill:red", "fill:red"),
        ("background:ur/**/l(https://evil.example)", ""),
        ("width:expression(alert(1));fill:red", "fill:red"),
        ("width:EXPRESSION(alert(1))", ""),
        ("width:exp/**/ression(alert(1))", ""),
        ("background:image-set('https://evil.example/x' 1x)", ""),
        ("background:-webkit-image-set(url(x) 1x)", ""),
        ("-moz-binding:url(https://evil.example/x.xml#a)", ""),
        ("behavior:url(x.htc)", ""),
        ("--a:url(x);fill:var(--a)", "fill:var(--a)"),
        ("font-family:'a;b(c)';fill:red", "fill:red"),
        ("font-family:'a;b';fill:red", "font-family:'a;b';fill:red"),
        ("/* it's; */fill:red", "fill:red"),
        ("fill:red;/* open", "fill:red"),
        ("fill:red;stroke:rgb(1;opacity:1", "fill:red"),
        ("fill:red;font-family:'a;opacity:1", "fill:red"),
        ("@import 'https://evil.example/x.css';fill:red", "fill:red"),
    ] {
        let kept = if kept.is_empty() { "<g/>".to_owned() } else { format!("<g style=\"{kept}\"/>") };
        assert_eq!(inside(&format!("<g style=\"{style}\"/>")), kept, "{style}");
    }
}

#[test]
fn an_attribute_read_as_css_names_only_its_own_document() {
    for value in ["url(#a)", "url( '#a' )", "url(&quot;#a&quot;) red", "#fff", "rgba(0,0,0,.5)", "none"] {
        let body = format!("<path fill=\"{value}\" filter=\"{value}\"/>");
        assert_eq!(inside(&body), body);
    }
    for value in [
        "url(https://evil.example/x.svg#a)",
        "url(x.svg#a)",
        "url(&quot;//evil.example#a&quot;)",
        "url(javascript:alert(1))",
        "url(#a) url(https://evil.example)",
        "u\\72l(https://evil.example)",
        "url(\\68ttps://evil.example)",
        "url(/**/#a)",
        "image-set('https://evil.example/x' 1x)",
    ] {
        for name in ["fill", "stroke", "filter", "clip-path", "mask", "marker-end"] {
            assert_eq!(inside(&format!("<path {name}=\"{value}\"/>")), "<path/>", "{name}: {value}");
        }
    }
}

#[test]
fn a_style_sheet_keeps_its_harmless_rules() {
    for (sheet, kept) in [
        (".a{fill:#231f20;}.b,.c>d{opacity:.5}", ".a{fill:#231f20;}.b,.c&gt;d{opacity:.5;}"),
        ("@import 'https://evil.example/x.css';.a{fill:red}", ".a{fill:red;}"),
        ("@import url(https://evil.example/x.css);.a{fill:red}", ".a{fill:red;}"),
        (".a{background:url(https://evil.example);fill:red}", ".a{fill:red;}"),
        ("@font-face{font-family:a;src:url(https://evil.example/a.woff)}.a{fill:red}", ".a{fill:red;}"),
        (
            "@media (min-width:1px) and (max-width:9px){.a{fill:red}.b{fill:url(x)}}.c{fill:red}",
            "@media (min-width:1px) and (max-width:9px){.a{fill:red;}.b{}}.c{fill:red;}",
        ),
        ("@supports (a:b){.a{fill:red}.b{fill:red}}.c{fill:red}", ".c{fill:red;}"),
        ("@keyframes x{from{opacity:0}to{opacity:1}}", "@keyframes x{from{opacity:0;}to{opacity:1;}}"),
        ("g:nth-child(2n):not(.a){fill:red}", "g:nth-child(2n):not(.a){fill:red;}"),
        ("}.a{fill:red", ".a{fill:red;}"),
        (".a{fill:url(#sky);filter:url('#b')}", ".a{fill:url(#sky);filter:url('#b');}"),
        (".a{fill:url(#sky) url(https://evil.example);filter:url(x.svg#b);mask:url(/**/x#c)}", ".a{}"),
        (".a[href=url(#a)]{fill:red}@media url(#a){.a{fill:red}}.b{fill:red}", ".b{fill:red;}"),
        ("<![CDATA[.a{fill:red}]]>", ".a{fill:red;}"),
        (".a{background:ur<!-- -->l(https://evil.example)}.b{fill:red}", ".a{}.b{fill:red;}"),
        (".a{fill:red}<script>alert(1)</script>", ".a{fill:red;}"),
        (".a[href='&lt;/style>&lt;img src=x onerror=alert(1)>']{fill:red}.b{fill:red}", ".b{fill:red;}"),
    ] {
        assert_eq!(inside(&format!("<style>{sheet}</style>")), format!("<style>{kept}</style>"), "{sheet}");
    }
    assert_eq!(inside("<style>@import 'x';</style>"), "");
}

#[test]
fn an_animation_reaches_no_address() {
    assert_eq!(
        inside(r##"<a href="#"><animateTransform attributeName="href" to="javascript:alert(1)"/></a>"##),
        r##"<a href="#"><animateTransform to="javascript:alert(1)"/></a>"##
    );
    let spinner = r#"<animateTransform attributeName="transform" type="rotate" from="0 1 1" to="360 1 1" dur="1s"/>"#;
    assert_eq!(inside(spinner), spinner);
}

#[test]
fn a_dtd_is_refused_before_any_entity_grows() {
    for input in [
        r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><svg/>"#,
        r#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg><text>&x;</text></svg>"#,
        r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY % x SYSTEM "https://evil.example/x.dtd"> %x;]><svg/>"#,
        r#"<!DOCTYPE svg [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">]><svg>&b;</svg>"#,
    ] {
        assert_eq!(refusal(input), Some(Refusal::Dtd), "{input}");
    }
}

#[test]
fn text_that_is_no_xml_is_refused() {
    for input in [
        "",
        "not xml",
        "<svg>",
        "<svg></g></svg>",
        "<svg><path d=M0></svg>",
        "<svg onload=alert(1)>",
        "<svg>&x;</svg>",
        "<svg>&nbsp;</svg>",
        "<svg xlink:href='#a'/>",
        "<svg/><svg/>",
        "<svg/><script>alert(1)</script>",
        "<svg id='a' id='b'/>",
        "<svg>\u{1}</svg>",
    ] {
        assert!(matches!(refusal(input), Some(Refusal::Xml(problem)) if !problem.is_empty()), "{input}");
    }
    assert_eq!(
        sanitize(b"<svg>\xff</svg>", &Options::default()),
        Err(Refusal::Xml("the byte at offset 5 is no UTF-8".to_owned()))
    );
    assert_eq!(refusal("<svg></g></svg>"), Some(Refusal::Xml("expected 'svg' tag, not 'g' at 1:6".to_owned())));
}

#[test]
fn a_document_that_would_hold_the_parser_is_refused() {
    let attributes = |count: usize| {
        format!("<svg><g {}/></svg>", (0..count).map(|at| format!("a{at} = ''")).collect::<Vec<_>>().join(" "))
    };
    let prefixes = |count: usize| {
        let open = repeated(count, |at| format!("<g xmlns:a{at}=\"u{at}\">"));
        format!("<svg>{open}{}</svg>", "</g>".repeat(count))
    };
    assert_eq!(refusal(&attributes(1000)), None);
    assert_eq!(refusal(&prefixes(100)), None);
    assert_eq!(refusal(&attributes(65_000)), Some(Refusal::Xml("an element has more than 1000 attributes".to_owned())));
    assert_eq!(
        refusal(&prefixes(20_000)),
        Some(Refusal::Xml("the document names more than 100 namespace prefixes".to_owned()))
    );
    // A prefix each part of a sprite names again is one.
    let sprite = r#"<svg xmlns:xlink="http://www.w3.org/1999/xlink"/>"#.repeat(1000);
    assert_eq!(refusal(&format!("<svg>{sprite}</svg>")), None);
}

#[test]
fn a_document_of_another_root_is_refused() {
    for (input, root) in [
        ("<html><svg/></html>", "html"),
        ("<SVG/>", "SVG"),
        (r#"<svg xmlns="http://www.w3.org/1999/xhtml"/>"#, "svg"),
        ("<script>alert(1)</script>", "script"),
    ] {
        assert_eq!(refusal(input), Some(Refusal::Root(root.to_owned())), "{input}");
    }
}

#[test]
fn the_root_names_the_namespaces_whatever_the_input_called_them() {
    let prefixed = r##"<?xml version="1.0" encoding="UTF-7"?><s:svg xmlns:s="http://www.w3.org/2000/svg" xmlns:l="http://www.w3.org/1999/xlink"><s:use l:href="#a"/><g/></s:svg>"##;
    assert_eq!(
        sanitize(prefixed.as_bytes(), &Options::default()),
        Ok(r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><use xlink:href="#a"/></svg>"##
            .to_owned())
    );
    assert_eq!(
        sanitize(b"\xef\xbb\xbf<svg><path d='M0 0'/></svg>", &Options::default()),
        Ok(format!(r#"{ROOT}<path d="M0 0"/></svg>"#))
    );
}

#[test]
fn an_icon_is_written_as_it_was_drawn() {
    let icon = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 24 24" width="24" height="24" fill="none" role="img" aria-label="Sun &amp; sky">"#,
        "\n  <title>Sun</title>\n  <defs>\n",
        r##"    <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1" gradientUnits="userSpaceOnUse" gradientTransform="rotate(90)"><stop offset="0" stop-color="#8cf"/><stop offset="1" stop-color="#fff" stop-opacity=".5"/></linearGradient>"##,
        r#"<radialGradient id="sun" cx=".5" cy=".5" r=".5"><stop stop-color="gold"/></radialGradient>"#,
        r#"<clipPath id="round" clipPathUnits="userSpaceOnUse"><circle cx="12" cy="12" r="10"/></clipPath>"#,
        r#"<mask id="fade"><rect width="24" height="24" fill="url(#sky)"/></mask>"#,
        r#"<filter id="soft"><feGaussianBlur stdDeviation="2" in="SourceGraphic"/></filter>"#,
        r#"<symbol id="ray" viewBox="0 0 2 2"><path d="M1 0v2" stroke="currentColor" stroke-linecap="round"/></symbol>"#,
        "\n  </defs>\n",
        r##"  <g clip-path="url(#round)" mask="url(#fade)"><rect width="24" height="24" fill="url(#sky)"/><use href="#ray" x="1"/><use xlink:href="#ray" transform="rotate(45 12 12)"/></g>"##,
        r#"<path fill-rule="evenodd" d="M12 2a1 1 0 0 1 1 1z" style="fill:red;stroke:none"/>"#,
        r#"<text x="2" y="20" font-family="'Open Sans', sans-serif" xml:space="preserve">a  b<tspan dy="1">é</tspan></text>"#,
        "\n</svg>",
    );

    assert_eq!(sanitize(icon.as_bytes(), &Options::default()), Ok(icon.to_owned()));
}

#[test]
fn what_is_written_reads_back_the_same() {
    for body in [
        "<text>a &amp;lt; b &quot; ' ]]&gt; &#13;\n</text>",
        "<g id=\"a&#9;b&#10;c&#13;d &quot;'&lt;&gt;\"/>",
        "<style>.a>.b{fill:red}</style>",
        "<g style=\"font-family:&quot;A &amp;amp; B&quot;\"/>",
        "<g><script/></g><text></text>",
    ] {
        let once = inside(body);
        assert_eq!(inside(&once), once, "{body}");
    }
    assert_eq!(inside("<g id=\"a&#9;b&#10;c\"/>"), "<g id=\"a&#9;b&#10;c\"/>");
}

#[test]
fn a_caller_forbids_more() {
    let forbidden = Options {
        forbidden_elements: vec![b"image", b"A", b"svg"],
        forbidden_attributes: vec![b"style", b"xlink:href", b"lang"],
        local: false,
    };
    assert_eq!(
        inside_with(
            r##"<image href="/x.png"/><a href="/"><path/></a><svg/><path style="fill:red" d="M0 0" xml:lang="en"/><use href="#a" xlink:href="#a"/>"##,
            &forbidden
        ),
        r##"<path d="M0 0"/><use href="#a"/>"##
    );
    let links = Options { forbidden_attributes: vec![b"href"], ..Options::default() };
    assert_eq!(inside_with(r##"<use href="#a"/><use xlink:href="#a"/>"##, &links), "<use/><use/>");
    // Nothing a caller names is written that the lists leave out.
    let wider = Options { forbidden_elements: vec![b"", b"path"], ..Options::default() };
    assert_eq!(inside_with("<script/><path/><g/>", &wider), "<g/>");
}

#[test]
fn a_caller_keeps_other_hosts_out() {
    let local = Options { local: true, ..Options::default() };
    for address in [
        "https://a.example",
        "http:a.example",
        "//a.example",
        "/\\a.example",
        "\\\\a.example",
        " //a.example",
        "/&#9;/a.example",
    ] {
        assert_eq!(
            inside_with(&format!("<a href=\"{address}\"/><image href=\"{address}\"/>"), &local),
            "<a/><image/>",
            "{address}"
        );
    }
    for body in [
        r#"<a href="/about"/>"#,
        r#"<a href="mailto:a@a.example"/>"#,
        r#"<image href="data:image/png;base64,AAAA"/>"#,
        r##"<use href="#a"/>"##,
    ] {
        assert_eq!(inside_with(body, &local), body);
    }
}

#[test]
fn a_use_that_draws_without_end_loses_its_reference() {
    assert_eq!(inside(r##"<g id="a"><use href="#a"/></g>"##), r#"<g id="a"><use/></g>"#);
    assert_eq!(
        inside(r##"<g id="a"><use href="#b"/></g><g id="b"><use xlink:href="#a"/></g>"##),
        r#"<g id="a"><use/></g><g id="b"><use/></g>"#
    );
    assert_eq!(inside(r##"<g id="a"><use href="#%61"/></g>"##), r#"<g id="a"><use/></g>"#);
    // An id in what is left out names nothing.
    assert_eq!(
        inside(r##"<metadata><g id="a"/></metadata><g id="a"><use href="#a"/></g>"##),
        r#"<g id="a"><use/></g>"#
    );

    let mut bomb = String::from(r#"<path id="l0"/>"#);
    bomb += &repeated(9, |level| {
        let below = format!("<use href=\"#l{level}\"/>").repeat(10);
        format!("<g id=\"l{}\">{below}</g>", level + 1)
    });
    let written = inside(&bomb);
    assert!(written.contains(r##"<use href="#l2"/>"##) && !written.contains(r##"<use href="#l4"/>"##));

    let many = r##"<use href="#pin"/>"##.repeat(5000);
    let map = format!(r#"<path id="pin"/>{many}"#);
    assert_eq!(inside(&map), map);
}

#[test]
fn a_hostile_document_ends_soon_and_on_a_small_stack() {
    let deep = format!("{}{}", "<g>".repeat(200_000), "</g>".repeat(200_000));
    let wide = format!("<g id=\"a\">{}</g>", r##"<use href="#a"/>"##.repeat(50_000));
    let chain = repeated(20_000, |at| format!("<g id=\"n{at}\"><use href=\"#n{}\"/></g>", at + 1));
    let nested = repeated(20_000, |at| format!("<g id=\"n{at}\"><use href=\"#m\"/>"));
    let nested = format!("{nested}{}<g id=\"m\"><use href=\"#k\"/></g>", "</g>".repeat(20_000));
    let sheet = format!("<style>{}</style>", "@a{/*".repeat(50_000));
    let parentheses = format!("<g style=\"{}\"/>", "(".repeat(500_000));
    let run = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        assert_eq!(inside(&deep).len(), deep.len() - "<g></g>".len() + "<g/>".len());
        for body in [wide, chain, nested, sheet, parentheses] {
            inside(&body);
        }
    });
    assert!(run.is_ok_and(|run| run.join().is_ok()));
}
