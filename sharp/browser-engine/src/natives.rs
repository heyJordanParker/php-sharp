//! What a page's scripts ask of the browser: the tree, its styles and boxes, and the world around the page. The scripts in
//! `js/` call these by name, and name a node by its number.

use blitz_dom::CopyStyleGetters;
use blitz_dom::node::NodeFlags;
use blitz_dom::{BaseDocument, BoundingRect, Effect, LocalName, Namespace, Node, NodeData, NodeId, QualName, ScrollBehavior};
use blitz_traits::events::DomEventData;
use markup5ever::{local_name, ns};
use sha1::Digest;
use style_dom::ElementState;
use url::{Url, quirks};
use v8::MapFnTo;

use crate::page::{Open, Page, Turn, current, from_base64, to_base64};
use crate::visitor::Entry;
use crate::{canvas, inner_text, parse, scripts};

type Scope<'a, 's, 'i> = &'a mut v8::PinScope<'s, 'i>;
type Args<'s> = v8::FunctionCallbackArguments<'s>;
type Give<'s> = v8::ReturnValue<'s>;

macro_rules! natives {
    ($($name:literal => $function:ident),* $(,)?) => {
        /// Each function by the name the scripts call it.
        pub fn all() -> Vec<(&'static str, v8::FunctionCallback)> {
            vec![$(($name, {
                fn called(scope: Scope, args: Args, give: Give) {
                    let isolate = scope.thread_safe_handle();
                    let _turn = Turn::called_by(scope);
                    crate::broken::called(isolate, || $function(scope, args, give));
                }
                called.map_fn_to()
            })),*]
        }
    };
}

natives! {
    "kind" => kind, "name" => name, "space" => space, "parent" => parent, "first" => first, "last" => last, "next" => next,
    "previous" => previous, "children" => children, "connected" => connected, "contains" => contains, "position" => position,
    "text" => text_of, "setText" => set_text, "attribute" => attribute, "attributes" => attributes, "setAttribute" => set_attribute,
    "removeAttribute" => remove_attribute, "element" => element, "textNode" => text_node, "comment" => comment,
    "fragment" => fragment, "content" => content, "clone" => clone, "still" => still, "insert" => insert, "remove" => remove, "html" => html,
    "setHtml" => set_html, "setDocument" => set_document, "query" => query, "matches" => matches, "closest" => closest,
    "byId" => by_id, "root" => root, "handlers" => handlers, "innerText" => inner, "box" => one_box, "boxes" => boxes,
    "contentBox" => content_box, "textBoxes" => text_boxes, "placeAt" => place_at, "caret" => caret, "lineEnd" => line_end, "shape" => shape, "shapeMatrix" => shape_matrix, "shapeLength" => shape_length, "size" => size, "offsetParent" => offset_parent, "scroll" => scroll, "scrollBy" => scroll_by,
    "scrollIntoView" => scroll_into_view, "scrolled" => scrolled, "hit" => hit, "visible" => visible, "shown" => shown,
    "focusable" => focusable, "focus" => focus, "hover" => hover, "active" => active, "target" => target, "top" => top,
    "state" => state, "setValue" => set_value, "setChecked" => set_checked, "image" => image, "loading" => loading,
    "loaded" => loaded, "computed" => computed, "styleNames" => style_names, "styleName" => style_name, "styleImportant" => style_important, "ruleStyleNames" => rule_style_names, "ruleStyle" => rule_style, "ruleStyleSet" => rule_style_set, "ruleStyleGet" => rule_style_get, "ruleSelector" => rule_selector, "sheetMark" => sheet_mark, "styleShorthands" => style_shorthands, "styleText" => style_text, "styleList" => style_list, "styleGet" => style_get,
    "styleSet" => style_set, "styleRemove" => style_remove, "supports" => supports, "media" => media, "mediaText" => media_text, "sheets" => sheets,
    "hasSheet" => has_sheet, "sheetOff" => sheet_off, "ruleCount" => rule_count, "rule" => rule, "insertRule" => insert_rule,
    "deleteRule" => delete_rule, "url" => url, "urlSet" => url_set, "encode" => encode, "decode" => decode, "digest" => digest,
    "request" => request, "cookies" => cookies, "setCookie" => set_cookie, "storage" => storage, "records" => records, "microtask" => microtask, "history" => history,
    "historyLength" => history_length, "travel" => travel, "cameBackTo" => came_back_to, "leave" => leave, "popup" => popup, "download" => download,
    "referrer" => referrer, "clipboard" => clipboard, "dialog" => dialog, "view" => view, "quirks" => quirky, "line" => line,
    "write" => write, "run" => run, "module" => module, "importMap" => import_map, "log" => log, "report" => report,
    "note" => note, "lack" => lack, "gap" => gap, "microtasks" => microtasks, "version" => version, "draw" => draw, "moving" => moving, "effect" => effect, "asksStates" => asks_states, "formed" => formed, "customStates" => custom_states, "tell" => tell, "ease" => ease, "animations" => animations, "endAnimation" => end_animation,
    "now" => now, "touch" => touch, "nextScript" => next_script, "frame" => frame, "closeFrame" => close_frame,
    "frameBox" => frame_box, "worker" => worker, "adopt" => adopt, "attachShadow" => attach_shadow, "shadowed" => shadowed, "shadowRoot" => shadow_root, "host" => host,
    "isClosed" => is_closed, "slotOf" => slot_of, "assigned" => assigned, "changedSlots" => changed_slots,
    "canvasSize" => canvas_size, "canvasDraw" => canvas_draw, "canvasRead" => canvas_read, "canvasWrite" => canvas_write, "canvasFile" => canvas_file,
    "canvasText" => canvas_text, "canvasHits" => canvas_hits, "canvasPath" => canvas_path, "canvasShow" => canvas_show, "canvasImage" => canvas_image,
    "base64" => base64, "canvasDecode" => canvas_decode, "canvasCopy" => canvas_copy, "canvasForget" => canvas_forget, "color" => color,
    "adoptSheets" => adopt_sheets, "makeSheet" => make_sheet, "customs" => customs, "pierce" => pierce,
}

// ---- Values in and out

fn page<'a>() -> &'a mut Page {
    current().expect("a script runs only in an open page")
}

fn number(scope: &v8::PinScope, args: &Args, at: i32) -> f64 {
    args.get(at).number_value(scope).unwrap_or_default()
}

fn whole(scope: &v8::PinScope, args: &Args, at: i32) -> i32 {
    args.get(at).int32_value(scope).unwrap_or(-1)
}

fn string(scope: &v8::PinScope, args: &Args, at: i32) -> String {
    args.get(at).to_rust_string_lossy(scope)
}

fn maybe(scope: &v8::PinScope, args: &Args, at: i32) -> Option<String> {
    let value = args.get(at);
    (!value.is_null_or_undefined()).then(|| value.to_rust_string_lossy(scope))
}

fn flag(scope: &v8::PinScope, args: &Args, at: i32) -> bool {
    args.get(at).boolean_value(scope)
}

/// The node a script names, or its document for one that is gone.
fn node(scope: &v8::PinScope, args: &Args, at: i32) -> NodeId {
    let page = page();
    page.node(whole(scope, args, at)).unwrap_or_else(|| page.document.root_node().id)
}

fn give_text(scope: &v8::PinScope, give: &mut Give, text: &str) {
    give.set(scripts::text(scope, text).into());
}

fn give_maybe(scope: &v8::PinScope, give: &mut Give, text: Option<&str>) {
    match text {
        Some(text) => give_text(scope, give, text),
        None => give.set_null(),
    }
}

fn give_node(give: &mut Give, id: Option<NodeId>) {
    give.set_int32(id.map_or(-1, |id| page().number(id)));
}

fn array<'s>(
    scope: &v8::PinScope<'s, '_>,
    values: impl IntoIterator<Item = v8::Local<'s, v8::Value>>,
) -> v8::Local<'s, v8::Array> {
    v8::Array::new_with_elements(scope, &values.into_iter().collect::<Vec<_>>())
}

fn give_nodes(scope: &v8::PinScope, give: &mut Give, ids: impl IntoIterator<Item = NodeId>) {
    let page = page();
    let all: Vec<_> = ids.into_iter().map(|id| v8::Integer::new(scope, page.number(id)).into()).collect();
    give.set(array(scope, all).into());
}

fn give_numbers(scope: &v8::PinScope, give: &mut Give, numbers: &[f64]) {
    give.set(array(scope, numbers.iter().map(|one| v8::Number::new(scope, *one).into())).into());
}

fn give_texts<T: AsRef<str>>(scope: &v8::PinScope, give: &mut Give, texts: impl IntoIterator<Item = T>) {
    give.set(array(scope, texts.into_iter().map(|one| scripts::text(scope, one.as_ref()).into())).into());
}

fn bytes(args: &Args, at: i32) -> Option<Vec<u8>> {
    let buffer = v8::Local::<v8::ArrayBuffer>::try_from(args.get(at)).ok()?;
    let size = buffer.byte_length();
    let Some(data) = buffer.data() else { return Some(Vec::new()) };
    // SAFETY: the buffer is alive, and no script runs while its bytes are copied.
    Some(unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), size) }.to_vec())
}

fn buffer<'s>(scope: &v8::PinScope<'s, '_>, bytes: Vec<u8>) -> v8::Local<'s, v8::ArrayBuffer> {
    let store = v8::ArrayBuffer::new_backing_store_from_vec(bytes).make_shared();
    v8::ArrayBuffer::with_backing_store(scope, &store)
}

/// Throws the error a browser throws, with its name.
fn wrong(scope: &v8::PinScope, args: &Args, message: &str, name: &str) {
    let key = scripts::text(scope, "wrong");
    let (message, name) = (scripts::text(scope, message), scripts::text(scope, name));
    if let Some(thrower) = args.this().get(scope, key.into()).and_then(|one| v8::Local::<v8::Function>::try_from(one).ok()) {
        thrower.call(scope, args.this().into(), &[message.into(), name.into()]);
    }
}

// ---- The tree

const FRAGMENT: &str = "#document-fragment";

fn document<'a>() -> &'a mut BaseDocument {
    &mut page().document
}

fn read<'a>(scope: &v8::PinScope, args: &Args) -> &'a Node {
    let id = node(scope, args, 0);
    document().get_node(id).expect("a numbered node is in the tree")
}

fn kind(scope: Scope, args: Args, mut give: Give) {
    give.set_int32(match &read(scope, &args).data {
        NodeData::Document(_) => 9,
        NodeData::Text(_) => 3,
        NodeData::Comment { .. } => 8,
        NodeData::Element(element) if &*element.name.local == FRAGMENT => 11,
        _ => 1,
    });
}

fn name(scope: Scope, args: Args, mut give: Give) {
    let name = read(scope, &args).element_data().map_or("", |element| &element.name.local);
    let made = v8::String::new_from_utf8(scope, name.as_bytes(), v8::NewStringType::Internalized);
    give.set(made.unwrap_or_else(|| v8::String::empty(scope)).into());
}

fn space(scope: Scope, args: Args, mut give: Give) {
    give.set_int32(read(scope, &args).element_data().map_or(3, |element| match element.name.ns {
        ns!(html) => 0,
        ns!(svg) => 1,
        ns!(mathml) => 2,
        _ => 3,
    }));
}

fn parent(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, read(scope, &args).dom_parent());
}

fn first(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, read(scope, &args).dom_kids().first().copied());
}

fn last(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, read(scope, &args).dom_kids().last().copied());
}

fn beside(scope: &v8::PinScope, args: &Args, by: isize) -> Option<NodeId> {
    let node = read(scope, args);
    let siblings = document().get_node(node.dom_parent()?)?.dom_kids();
    let at = siblings.iter().position(|one| *one == node.id)?;
    siblings.get(at.checked_add_signed(by)?).copied()
}

fn next(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, beside(scope, &args, 1));
}

fn previous(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, beside(scope, &args, -1));
}

fn children(scope: Scope, args: Args, mut give: Give) {
    give_nodes(scope, &mut give, read(scope, &args).dom_kids().iter().copied());
}

fn connected(scope: Scope, args: Args, mut give: Give) {
    let node = read(scope, &args);
    let flagged = node.flags.contains(NodeFlags::IS_IN_DOCUMENT) || matches!(node.data, NodeData::Document(_));
    give.set_bool(flagged || blitz_dom::has_shadows() && node.is_dom_connected());
}

fn path(id: NodeId) -> Vec<NodeId> {
    let document = document();
    let mut path = vec![id];
    while let Some(up) = path.last().and_then(|last| document.get_node(*last)).and_then(Node::dom_parent) {
        path.push(up);
    }
    path.reverse();
    path
}

fn contains(scope: Scope, args: Args, mut give: Give) {
    let (holder, one) = (node(scope, &args, 0), node(scope, &args, 1));
    let document = document();
    let mut at = Some(one);
    while let Some(id) = at {
        if id == holder {
            return give.set_bool(true);
        }
        at = document.get_node(id).and_then(Node::dom_parent);
    }
    give.set_bool(false);
}

fn position(scope: Scope, args: Args, mut give: Give) {
    let (one, other) = (path(node(scope, &args, 0)), path(node(scope, &args, 1)));
    if one[0] != other[0] {
        return give.set_int32(1 | 32 | if one[0] < other[0] { 4 } else { 2 });
    }
    let same = one.iter().zip(&other).take_while(|(a, b)| a == b).count();
    give.set_int32(match (one.get(same), other.get(same)) {
        (None, None) => 0,
        (None, Some(_)) => 16 | 4,
        (Some(_), None) => 8 | 2,
        (Some(a), Some(b)) => {
            let siblings = &document().get_node(one[same - 1]).expect("a parent is in the tree").dom_kids();
            let place = |id: &NodeId| siblings.iter().position(|one| one == id);
            if place(a) < place(b) { 4 } else { 2 }
        }
    });
}

fn text_of(scope: Scope, args: Args, mut give: Give) {
    let node = read(scope, &args);
    match &node.data {
        NodeData::Text(text) => give_text(scope, &mut give, &text.content),
        NodeData::Comment { contents } => give_text(scope, &mut give, contents),
        _ => give_text(scope, &mut give, &node.text_content()),
    }
}

/// Counts a change of a node that a person could see.
fn changed(id: NodeId) {
    let page = page();
    if page.document.get_node(id).is_some_and(|node| node.flags.contains(NodeFlags::IS_IN_DOCUMENT)) {
        page.version += 1;
    }
}

fn set_text(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    let text = string(scope, &args, 1);
    if let Some(NodeData::Comment { contents }) = document().get_node_mut(id).map(|node| &mut node.data) {
        *contents = text;
        return;
    }
    document().mutate().set_node_text(id, &text);
    document().moves_inside(id);
    changed(id);
}

fn named(name: &str) -> QualName {
    match name.split_once(':') {
        Some(("xlink", local)) => QualName::new(Some("xlink".into()), ns!(xlink), LocalName::from(local)),
        _ => QualName::new(None, ns!(), LocalName::from(name)),
    }
}

/// An element's attribute as scripts name it: small letters in HTML, and with its prefix.
fn held<'a>(node: &'a Node, name: &str) -> Option<&'a blitz_dom::Attribute> {
    let element = node.element_data()?;
    let small = element.name.ns == ns!(html) && name.bytes().any(|letter| letter.is_ascii_uppercase());
    let lower;
    let name = if small {
        lower = name.to_ascii_lowercase();
        lower.as_str()
    } else {
        name
    };
    element.attrs().iter().find(|one| match &one.name.prefix {
        Some(prefix) => name.split_once(':').is_some_and(|(before, local)| before == &**prefix && local == &*one.name.local),
        None => &*one.name.local == name,
    })
}

fn attribute(scope: Scope, args: Args, mut give: Give) {
    let name = string(scope, &args, 1);
    give_maybe(scope, &mut give, held(read(scope, &args), &name).map(|one| &*one.value));
}

fn attributes(scope: Scope, args: Args, mut give: Give) {
    let all = read(scope, &args).element_data().map(|element| element.attrs()).unwrap_or_default();
    give_texts(scope, &mut give, all.iter().map(|one| match &one.name.prefix {
        Some(prefix) => format!("{prefix}:{}", one.name.local),
        None => one.name.local.to_string(),
    }));
}

const MARKING: [&str; 8] = ["type", "placeholder", "readonly", "disabled", "contenteditable", "src", "srcdoc", "href"];

fn set_attribute(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    let name = string(scope, &args, 1);
    let value = string(scope, &args, 2);
    let before = document().looked_for(id);
    document().mutate().set_attribute(id, named(&name), &value);
    after_attribute(id, &name, &before);
}

fn remove_attribute(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    let name = string(scope, &args, 1);
    let before = document().looked_for(id);
    document().mutate().clear_attribute(id, named(&name));
    after_attribute(id, &name, &before);
}

fn after_attribute(id: NodeId, name: &str, before: &[String]) {
    if document().looked_for(id) != before {
        document().changes_inside(id);
    }
    if name == "value" && page().values.contains_key(&id) {
        // The attribute is the value only until a person or a script gave the field its own.
        show_value(id);
    }
    let is_fieldset = name == "disabled"
        && document().get_node(id).and_then(Node::element_data).is_some_and(|element| &*element.name.local == "fieldset");
    if is_fieldset {
        document().hold_restyle(id);
    }
    if blitz_dom::has_shadows() {
        if matches!(name, "slot" | "name") {
            document().slot_changed(id);
        }
        document().shadow_around_changed(id);
    }
    if MARKING.contains(&name) {
        mark(page(), id);
    }
    changed(id);
}

/// Sets what a field's own attributes say of it, and waits for what it loads.
pub fn mark(page: &mut Page, id: NodeId) {
    let Some(element) = page.document.get_node(id).and_then(Node::element_data) else { return };
    let has = |name: &str| element.attrs().iter().any(|one| &*one.name.local == name);
    let value = |name: &str| element.attrs().iter().find(|one| &*one.name.local == name).map(|one| &*one.value);
    let is_field = match &*element.name.local {
        "iframe" => {
            page.awaited.push(id);
            return;
        }
        "img" | "link" | "style" => {
            let apart = !page.document.get_node(id).is_some_and(|node| node.flags.contains(NodeFlags::IS_IN_DOCUMENT));
            if apart && page.document.is_still(id) {
                return;
            }
            if &*element.name.local == "img" && apart && value("src").is_some_and(|src| !src.is_empty()) {
                page.document.mutate().load_image(id);
            }
            page.awaited.push(id);
            return;
        }
        "input" if element.is_picture_button() => {
            page.awaited.push(id);
            return;
        }
        "textarea" => true,
        "input" => !matches!(
            value("type"),
            Some("checkbox" | "radio" | "button" | "submit" | "reset" | "hidden" | "file" | "range" | "color")
        ),
        _ => false,
    };
    let writes = is_field && !has("readonly") && !has("disabled") || value("contenteditable").is_some_and(|one| one != "false");
    let empty = match page.values.get(&id) {
        Some(text) => text.is_empty(),
        None => value("value").is_none_or(str::is_empty),
    };
    let hints = is_field && has("placeholder") && empty;
    page.document.hold_state(id, ElementState::READWRITE, writes);
    page.document.hold_state(id, ElementState::PLACEHOLDER_SHOWN, hints);
}

fn give_new(give: &mut Give, id: NodeId) {
    give.set_int32(page().number(id));
}

fn element(scope: Scope, args: Args, mut give: Give) {
    let space: Namespace = match whole(scope, &args, 0) {
        0 => ns!(html),
        1 => ns!(svg),
        2 => ns!(mathml),
        _ => ns!(),
    };
    let name = QualName::new(None, space, LocalName::from(string(scope, &args, 1)));
    give_new(&mut give, document().mutate().create_element(name, Vec::new()));
}

fn text_node(scope: Scope, args: Args, mut give: Give) {
    let text = string(scope, &args, 0);
    give_new(&mut give, document().mutate().create_text_node(&text));
}

fn comment(scope: Scope, args: Args, mut give: Give) {
    let text = string(scope, &args, 0);
    give_new(&mut give, document().mutate().create_comment_node(&text));
}

fn fragment(_: Scope, _: Args, mut give: Give) {
    give_new(&mut give, parse::fragment(&mut document().mutate()));
}

fn content(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    give_new(&mut give, document().mutate().template_contents(id));
}

/// Copies a node, and the content of each template in it.
fn copy(document: &mut BaseDocument, id: NodeId, deep: bool) -> NodeId {
    let node = document.get_node(id).expect("a numbered node is in the tree");
    let children: Vec<NodeId> = if deep { node.dom_kids().to_vec() } else { Vec::new() };
    let mut inside = None;
    let made = match &node.data {
        NodeData::Text(text) => {
            let text = text.content.clone();
            document.mutate().create_text_node(&text)
        }
        NodeData::Comment { contents } => {
            let text = contents.clone();
            document.mutate().create_comment_node(&text)
        }
        NodeData::Element(element) => {
            let (name, attributes) = (element.name.clone(), element.attrs().to_vec());
            inside = element.template_contents.filter(|_| deep);
            document.mutate().create_element(name, attributes)
        }
        NodeData::Document(_) | NodeData::AnonymousBlock(_) => parse::fragment(&mut document.mutate()),
    };
    let copies: Vec<NodeId> = children.into_iter().map(|child| copy(document, child, true)).collect();
    document.mutate().append_children(made, &copies);
    if let Some(inside) = inside {
        let to = document.mutate().template_contents(made);
        let children: Vec<NodeId> = document.get_node(inside).map(|node| node.children.to_vec()).unwrap_or_default();
        let copies: Vec<NodeId> = children.into_iter().map(|child| copy(document, child, true)).collect();
        document.mutate().append_children(to, &copies);
    }
    made
}

fn clone(scope: Scope, args: Args, mut give: Give) {
    let (id, deep) = (node(scope, &args, 0), flag(scope, &args, 1));
    let made = copy(document(), id, deep);
    if document().is_still(id) {
        document().hold_still(made, true);
    }
    give_new(&mut give, made);
}

/// Keeps what stands in a tree outside of the page from loading, or starts it.
fn still(scope: Scope, args: Args, _: Give) {
    let (top, is_still) = (node(scope, &args, 0), flag(scope, &args, 1));
    document().hold_still(top, is_still);
    if !is_still {
        holds(top);
    }
}

const SCRIPT: i32 = 1;
const CUSTOM: i32 = 2;
const LOADS: i32 = 4;

/// What stands in a subtree that the page's scripts have to start.
fn holds(root: NodeId) -> i32 {
    let page = page();
    let mut found = 0;
    let mut rest = vec![root];
    while let Some(id) = rest.pop() {
        let Some(node) = page.document.get_node(id) else { continue };
        rest.extend(node.dom_kids().iter().copied());
        rest.extend(node.shadow_root_id());
        let Some(element) = node.element_data() else { continue };
        match element.name.local {
            local_name!("script") => found |= SCRIPT,
            local_name!("img") | local_name!("link") | local_name!("style") | local_name!("iframe") => {
                found |= LOADS;
                mark(page, id);
            }
            local_name!("input") if element.is_picture_button() => {
                found |= LOADS;
                mark(page, id);
            }
            local_name!("input") | local_name!("textarea") => mark(page, id),
            _ => {
                let custom = element.name.local.contains('-') && &*element.name.local != FRAGMENT;
                if custom || element.attrs().iter().any(|one| &*one.name.local == "is") {
                    found |= CUSTOM;
                }
            }
        }
    }
    found
}

fn insert(scope: Scope, args: Args, mut give: Give) {
    let (parent, child) = (node(scope, &args, 0), node(scope, &args, 1));
    let before = page().node(whole(scope, &args, 2));
    changed(child);
    document().dom_insert(parent, child, before);
    changed(child);
    document().moves_inside(child);
    give.set_int32(holds(child));
}

fn remove(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    changed(id);
    document().moves_inside(id);
    document().dom_remove(id);
}

const EMPTY: [&str; 14] =
    ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr", "param"];

fn escaped(out: &mut String, text: &str, in_attribute: bool) {
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if in_attribute => out.push_str("&quot;"),
            _ => out.push(letter),
        }
    }
}

/// Writes a node as HTML, or only what it holds.
pub fn write_html(document: &BaseDocument, id: NodeId, outer: bool, out: &mut String) {
    let Some(node) = document.get_node(id) else { return };
    match &node.data {
        NodeData::Text(text) => {
            let parent = node.parent.and_then(|parent| document.get_node(parent)).and_then(Node::element_data);
            let raw = ["script", "style", "xmp", "iframe", "noembed", "noframes", "noscript"];
            if parent.is_some_and(|parent| raw.contains(&&*parent.name.local)) {
                out.push_str(&text.content);
            } else {
                escaped(out, &text.content, false);
            }
        }
        NodeData::Comment { contents } => {
            out.push_str("<!--");
            out.push_str(contents);
            out.push_str("-->");
        }
        NodeData::Element(element) => {
            let name = &*element.name.local;
            let tagged = outer && name != FRAGMENT;
            if tagged {
                out.push('<');
                out.push_str(name);
                for one in element.attrs() {
                    out.push(' ');
                    if let Some(prefix) = &one.name.prefix {
                        out.push_str(prefix);
                        out.push(':');
                    }
                    out.push_str(&one.name.local);
                    out.push_str("=\"");
                    escaped(out, &one.value, true);
                    out.push('"');
                }
                out.push('>');
                if EMPTY.contains(&name) {
                    return;
                }
            }
            let from = element.template_contents.and_then(|inside| document.get_node(inside)).unwrap_or(node);
            for child in from.dom_kids() {
                write_html(document, *child, true, out);
            }
            if tagged {
                out.push_str("</");
                out.push_str(name);
                out.push('>');
            }
        }
        NodeData::Document(_) | NodeData::AnonymousBlock(_) => {
            for child in node.dom_kids() {
                write_html(document, *child, true, out);
            }
        }
    }
}

fn html(scope: Scope, args: Args, mut give: Give) {
    let mut out = String::new();
    write_html(document(), node(scope, &args, 0), flag(scope, &args, 1), &mut out);
    give_text(scope, &mut give, &out);
}

fn set_html(scope: Scope, args: Args, mut give: Give) {
    let (target, context) = (node(scope, &args, 0), node(scope, &args, 1));
    let html = string(scope, &args, 2);
    let old: Vec<NodeId> = read(scope, &args).dom_kids().to_vec();
    for child in old {
        // A script may hold the old children, so they only leave the tree.
        document().moves_inside(child);
        document().dom_remove(child);
    }
    parse::into_fragment(document(), target, Some(context), &html, flag(scope, &args, 3));
    document().moves_inside(target);
    changed(target);
    give.set_int32(holds(target));
}

fn set_document(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    let html = string(scope, &args, 1);
    parse::into_fragment(document(), id, None, &html, false);
}

// ---- Finding

fn bad_selector(scope: &v8::PinScope, args: &Args, selector: &str) {
    wrong(scope, args, &format!("'{selector}' is not a valid selector."), "SyntaxError");
}

fn query(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    let selector = string(scope, &args, 1);
    if selector == "*" {
        return give_nodes(scope, &mut give, elements(id));
    }
    match document().query_selector_all_in(id, &selector) {
        Ok(found) if flag(scope, &args, 2) => give_nodes(scope, &mut give, found),
        Ok(found) => give_nodes(scope, &mut give, found.into_iter().take(1)),
        Err(_) => bad_selector(scope, &args, &selector),
    }
}

fn elements(root: NodeId) -> Vec<NodeId> {
    let document = document();
    let mut found = Vec::new();
    let mut rest: Vec<NodeId> = document.get_node(root).map(|node| node.dom_kids().iter().rev().copied().collect()).unwrap_or_default();
    while let Some(id) = rest.pop() {
        let Some(node) = document.get_node(id).filter(|node| node.is_element()) else { continue };
        found.push(id);
        rest.extend(node.dom_kids().iter().rev().copied());
    }
    found
}

fn matches(scope: Scope, args: Args, mut give: Give) {
    let selector = string(scope, &args, 1);
    match document().matches_selector(node(scope, &args, 0), &selector) {
        Ok(fits) => give.set_bool(fits),
        Err(_) => bad_selector(scope, &args, &selector),
    }
}

fn closest(scope: Scope, args: Args, mut give: Give) {
    let selector = string(scope, &args, 1);
    match document().closest(node(scope, &args, 0), &selector) {
        Ok(found) => give_node(&mut give, found),
        Err(_) => bad_selector(scope, &args, &selector),
    }
}

fn by_id(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, document().get_element_by_id(&string(scope, &args, 0)));
}

fn root(_: Scope, _: Args, mut give: Give) {
    give_node(&mut give, document().try_root_element().map(|root| root.id));
}

fn handlers(scope: Scope, args: Args, mut give: Give) {
    let name = string(scope, &args, 1);
    let document = document();
    let mut found = Vec::new();
    let mut at = Some(node(scope, &args, 0));
    while let Some(one) = at.and_then(|id| document.get_node(id)) {
        if one.element_data().is_some_and(|element| element.attrs().iter().any(|each| *each.name.local == *name)) {
            found.push(one.id);
        }
        at = one.assigned_slot_id().or_else(|| one.dom_parent()).or_else(|| one.shadow_host_id());
    }
    give_nodes(scope, &mut give, found);
}

// ---- Boxes

fn inner(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    give_text(scope, &mut give, &inner_text::inner_text(read(scope, &args)));
}

fn one_box(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let id = node(scope, &args, 0);
    let rect = Some(()).filter(|()| has_box(id)).and_then(|()| document().get_client_bounding_rect(id));
    let numbers = rect.map_or([0.0; 4], |rect| [rect.x, rect.y, rect.width, rect.height]);
    give_numbers(scope, &mut give, &numbers);
}

fn has_box(id: NodeId) -> bool {
    document().get_node(id).is_some_and(|node| node.flags.contains(NodeFlags::IS_IN_DOCUMENT) && node.has_boxes())
        && path(id).into_iter().all(|one| {
            document().get_node(one).and_then(Node::primary_styles).is_none_or(|styles| styles.clone_display() != style::values::specified::box_::Display::None)
        })
}

fn boxes(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let id = node(scope, &args, 0);
    let all = if has_box(id) { document().node_client_rects(id) } else { Vec::new() };
    let all = all.into_iter().map(|rect| {
        let numbers = [rect.x, rect.y, rect.width, rect.height];
        array(scope, numbers.iter().map(|one| v8::Number::new(scope, *one).into())).into()
    });
    give.set(array(scope, all).into());
}

/// Where a part of a text lies, one box for each line.
fn text_boxes(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let id = node(scope, &args, 0);
    let all = if document().get_node(id).and_then(|text| text.parent).is_some_and(has_box) {
        document().text_rects(id, whole(scope, &args, 1).max(0) as usize, whole(scope, &args, 2).max(0) as usize)
    } else {
        Vec::new()
    };
    let all = all.into_iter().map(|rect| {
        let numbers = [rect.x, rect.y, rect.width, rect.height];
        array(scope, numbers.iter().map(|one| v8::Number::new(scope, *one).into())).into()
    });
    give.set(array(scope, all).into());
}

/// The place nearest to a point, in the text that an element lays out or in that of a field.
fn place_at(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let (x, y, id) = (number(scope, &args, 0), number(scope, &args, 1), node(scope, &args, 2));
    if flag(scope, &args, 3) {
        if let Some((at, ends_row)) = document().field_at(id, x, y) {
            give_numbers(scope, &mut give, &[0.0, at as f64, f64::from(u8::from(ends_row))]);
        }
        return;
    }
    give_place(scope, &mut give, document().place_at(x, y, id));
}

fn give_place(scope: Scope, give: &mut Give, place: Option<(NodeId, usize, bool)>) {
    if let Some((id, offset, ends_row)) = place {
        let number = f64::from(page().number(id));
        give_numbers(scope, give, &[number, offset as f64, f64::from(u8::from(ends_row))]);
    }
}

/// Where a place is in the text that it is laid out in, and the caret's box there.
fn caret(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let (id, offset) = (node(scope, &args, 0), whole(scope, &args, 1).max(0) as usize);
    let ends_row = flag(scope, &args, 3);
    let found = if flag(scope, &args, 2) { document().field_caret(id, offset, ends_row).map(|rect| (id, offset, rect)) } else { document().caret(id, offset, ends_row) };
    if let Some((root, at, rect)) = found {
        give_numbers(scope, &mut give, &[root.as_u64() as f64, at as f64, rect.x, rect.y, rect.width, rect.height]);
    }
}

fn line_end(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let (id, offset, to_end) = (node(scope, &args, 0), whole(scope, &args, 1).max(0) as usize, flag(scope, &args, 2));
    let ends_row = flag(scope, &args, 4);
    if !flag(scope, &args, 3) {
        return give_place(scope, &mut give, document().line_end(id, offset, ends_row, to_end).map(|(id, offset)| (id, offset, to_end)));
    }
    if let Some(at) = document().field_line_end(id, offset, ends_row, to_end) {
        give.set_double(at as f64);
    }
}

fn content_box(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let id = node(scope, &args, 0);
    let document = document();
    // A box is as large as it was laid out, however it is turned. An element in a line has none.
    let has_own = has_box(id) && !document.get_node(id).is_some_and(Node::is_non_atomic_inline);
    let Some(rect) = document.shape_box(id).map(shape_numbers).or_else(|| document.offset_rect(id).filter(|_| has_own)) else {
        return give_numbers(scope, &mut give, &[0.0; 6]);
    };
    let layout = document.get_node(id).expect("a numbered node is in the tree").unrounded_layout();
    let (border, padding) = (layout.border, layout.padding);
    let sides = |one: f32, other: f32| f64::from(one) + f64::from(other);
    let width = rect.width - sides(border.left, border.right) - sides(padding.left, padding.right);
    let height = rect.height - sides(border.top, border.bottom) - sides(padding.top, padding.bottom);
    let (left, top) = (f64::from(padding.left), f64::from(padding.top));
    give_numbers(scope, &mut give, &[rect.width, rect.height, width.max(0.0), height.max(0.0), left, top]);
}

fn shape_numbers(rect: kurbo::Rect) -> BoundingRect {
    BoundingRect { x: rect.x0, y: rect.y0, width: rect.width(), height: rect.height() }
}

/// What an SVG's element covers in its own units.
fn shape(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    let rect = document().shape_box(id).map_or(BoundingRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }, shape_numbers);
    give_numbers(scope, &mut give, &[rect.x, rect.y, rect.width, rect.height]);
}

/// The matrix that takes an SVG element's units to its SVG, and where that one starts in the window.
fn shape_matrix(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let id = node(scope, &args, 0);
    if let Some((from, matrix)) = document().shape_matrix(id) {
        let [a, b, c, d, e, f] = matrix.as_coeffs();
        give_numbers(scope, &mut give, &[a, b, c, d, e, f, from.x, from.y]);
    }
}

/// The length of a shape's outline, and the point so far along it.
fn shape_length(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    let (length, point) = document().shape_length(id, number(scope, &args, 1)).unwrap_or_default();
    give_numbers(scope, &mut give, &[length, point.x, point.y]);
}

fn window(document: &BaseDocument) -> (f32, f32) {
    let (width, height) = document.viewport().window_size;
    (width as f32, height as f32)
}

fn size(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let id = node(scope, &args, 0);
    let document = document();
    let Some(node) = document.get_node(id).filter(|_| has_box(id)) else { return give.set_int32(0) };
    let is_root = document.try_root_element().is_some_and(|root| root.id == id);
    let (width, height) = window(document);
    let border = node.final_layout().border;
    let what = whole(scope, &args, 1);
    let scroll = if is_root { document.viewport_scroll() } else { *node.scroll_offset() };
    let value = match what {
        0 if is_root => f64::from(width),
        1 if is_root => f64::from(height),
        0 => f64::from(node.client_width()),
        1 => f64::from(node.client_height()),
        2 => f64::from(border.left),
        3 => f64::from(border.top),
        4 if is_root => f64::from(node.scroll_width().max(width)),
        5 if is_root => f64::from(node.scroll_height().max(height)),
        4 => f64::from(node.scroll_width()),
        5 => f64::from(node.scroll_height()),
        6 => return give.set_double(scroll.x),
        7 => return give.set_double(scroll.y),
        _ => document.offset_rect(id).map_or(0.0, |rect| match what {
            8 => rect.x,
            9 => rect.y,
            10 => rect.width,
            _ => rect.height,
        }),
    };
    give.set_double(value.round());
}

fn offset_parent(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let id = node(scope, &args, 0);
    let found = document().get_node(id).filter(|_| has_box(id)).and_then(|node| node.offset_parent()).map(|node| node.id);
    give_node(&mut give, found);
}

/// Scrolls with `run`, and keeps what moved for its `scroll` event.
fn scrolling(id: NodeId, run: impl FnOnce(&mut BaseDocument)) {
    let page = page();
    let root = page.document.root_node().id;
    let of = |document: &BaseDocument| {
        let node = document.get_node(id).filter(|node| !node.is_root_element() && node.id != root);
        node.map_or_else(|| document.viewport_scroll(), |node| *node.scroll_offset())
    };
    let before = of(&page.document);
    run(&mut page.document);
    if of(&page.document) != before {
        page.version += 1;
        let is_page = page.document.get_node(id).is_none_or(|node| node.is_root_element() || id == root);
        page.scrolled.push(if is_page { root } else { id });
    }
}

fn scroller(number: i32) -> Option<NodeId> {
    let page = page();
    let root = page.document.try_root_element()?.id;
    Some(page.node(number).filter(|id| *id != page.document.root_node().id).unwrap_or(root))
}

fn scroll(scope: Scope, args: Args, _: Give) {
    page().fresh();
    let Some(id) = scroller(whole(scope, &args, 0)) else { return };
    let (x, y) = (number(scope, &args, 1), number(scope, &args, 2));
    scrolling(id, |document| document.scroll_to(id, x, y, ScrollBehavior::Instant));
}

/// How far each direction of an element still scrolls.
fn room(node: &Node) -> (f64, f64) {
    let (x, y) = (node.scroll_width() - node.client_width(), node.scroll_height() - node.client_height());
    (f64::from(x.max(0.0)), f64::from(y.max(0.0)))
}

fn scroll_by(scope: Scope, args: Args, _: Give) {
    page().fresh();
    let (dx, dy) = (number(scope, &args, 1), number(scope, &args, 2));
    let mut at = Some(node(scope, &args, 0));
    while let Some(one) = at.and_then(|id| document().get_node(id)) {
        let (x, y) = room(one);
        let now = *one.scroll_offset();
        let moves = |by: f64, now: f64, room: f64| by > 0.0 && now < room || by < 0.0 && now > 0.0;
        if one.is_element() && !one.is_root_element() && one.is_scroll_container() && (moves(dx, now.x, x) || moves(dy, now.y, y)) {
            let id = one.id;
            return scrolling(id, |document| document.scroll_by(id, dx, dy, ScrollBehavior::Instant));
        }
        at = one.parent;
    }
    if let Some(root) = scroller(-1) {
        scrolling(root, |document| document.scroll_by(root, dx, dy, ScrollBehavior::Instant));
    }
}

fn aligned(how: &str, from: f64, size: f64, room: f64) -> f64 {
    let end = from + size - room;
    match how {
        "start" => from,
        "center" => from - (room - size) / 2.0,
        "end" => end,
        _ if from >= 0.0 && end <= 0.0 || from <= 0.0 && end >= 0.0 => 0.0,
        _ if from.abs() < end.abs() => from,
        _ => end,
    }
}

/// Brings an element into view, in each element that scrolls and then in the window. Its `scroll-margin` comes with it,
/// and the `scroll-padding` of what scrolls stays free.
pub fn bring_into_view(id: NodeId, block: &str, inline: &str) {
    page().fresh();
    let Some(margin) = document().get_node(id).map(|node| node.scroll_margin()) else { return };
    let moves = |port: &Node, at: (f64, f64), width: f64, height: f64| {
        let rect = document().get_client_bounding_rect(id)?;
        let padding = port.scroll_padding(width, height);
        let x = aligned(inline, rect.x - margin.left - at.0 - padding.left, rect.width + margin.left + margin.right, width - padding.left - padding.right);
        let y = aligned(block, rect.y - margin.top - at.1 - padding.top, rect.height + margin.top + margin.bottom, height - padding.top - padding.bottom);
        Some((x, y))
    };
    let mut at = document().get_node(id).and_then(Node::holder);
    while let Some(one) = at.and_then(|up| document().get_node(up)) {
        let up = one.id;
        at = one.holder();
        if !one.is_element() || one.is_root_element() || !one.is_scroll_container() || room(one) == (0.0, 0.0) {
            continue;
        }
        let Some(frame) = document().get_client_bounding_rect(up) else { continue };
        let border = one.final_layout().border;
        let corner = (frame.x + f64::from(border.left), frame.y + f64::from(border.top));
        let Some((x, y)) = moves(one, corner, f64::from(one.client_width()), f64::from(one.client_height())) else { continue };
        scrolling(up, |document| document.scroll_by(up, x, y, ScrollBehavior::Instant));
        page().fresh();
    }
    let Some(root) = scroller(-1) else { return };
    let (width, height) = window(document());
    let Some((x, y)) = document().get_node(root).and_then(|node| moves(node, (0.0, 0.0), f64::from(width), f64::from(height))) else { return };
    if x != 0.0 || y != 0.0 {
        scrolling(root, |document| document.scroll_by(root, x, y, ScrollBehavior::Instant));
    }
}

fn scroll_into_view(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    if has_fresh_box(id) {
        bring_into_view(id, &string(scope, &args, 1), &string(scope, &args, 2));
    }
}

fn has_fresh_box(id: NodeId) -> bool {
    page().fresh();
    has_box(id)
}

fn scrolled(scope: Scope, _: Args, mut give: Give) {
    let mut all = std::mem::take(&mut page().scrolled);
    all.dedup();
    give_nodes(scope, &mut give, all);
}

/// The elements at a point of the window, the one on top first. An open modal dialog lets nobody reach what lies under it.
pub fn at_point(x: f64, y: f64) -> Vec<NodeId> {
    let page = page();
    page.fresh();
    let found = page.document.elements_from_point(x as f32, y as f32);
    let tops = page.document.top_layer();
    let is_modal = |id: &NodeId| page.document.get_node(*id).is_some_and(|node| node.element_state().contains(ElementState::MODAL));
    match tops.iter().rposition(is_modal) {
        Some(at) if !tops[at..].iter().any(|one| found.contains(one)) => page.document.try_root_element().map(|root| root.id).into_iter().collect(),
        _ => found,
    }
}

fn hit(scope: Scope, args: Args, mut give: Give) {
    give_nodes(scope, &mut give, at_point(number(scope, &args, 0), number(scope, &args, 1)));
}

fn visible(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    let (by_visibility, by_opacity) = (flag(scope, &args, 1), flag(scope, &args, 2));
    if !has_fresh_box(id) {
        return give.set_bool(false);
    }
    let document = document();
    let clear = || {
        path(id).iter().all(|one| document.resolved_style_value(*one, "opacity") != "0")
    };
    let seen = || document.resolved_style_value(id, "visibility") == "visible";
    give.set_bool((!by_visibility || seen()) && (!by_opacity || clear()));
}

fn shown(scope: Scope, args: Args, mut give: Give) {
    give.set_bool(has_fresh_box(node(scope, &args, 0)));
}

fn focusable(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    give.set_bool(may_focus(id, flag(scope, &args, 1)));
}

pub fn may_focus(id: NodeId, seen: bool) -> bool {
    let Some(node) = document().get_node(id) else { return false };
    let Some(element) = node.element_data() else { return false };
    let value = |name: &str| element.attrs().iter().find(|one| &*one.name.local == name).map(|one| &*one.value);
    let name = &*element.name.local;
    let is_control = matches!(name, "button" | "input" | "select" | "textarea" | "fieldset");
    if is_control && (value("disabled").is_some() || blitz_dom::is_in_disabled_fieldset(node)) {
        return false;
    }
    let by_nature = match name {
        "a" | "area" => value("href").is_some(),
        "input" => value("type") != Some("hidden"),
        "button" | "select" | "textarea" | "iframe" | "summary" => true,
        "audio" | "video" => value("controls").is_some(),
        _ => value("contenteditable").is_some_and(|one| one != "false"),
    };
    if !by_nature && value("tabindex").and_then(|one| one.trim().parse::<i32>().ok()).is_none() {
        return false;
    }
    let up = path(id);
    let inert = up.iter().filter_map(|one| document().get_node(*one)?.element_data()).any(|one| {
        one.attrs().iter().any(|each| &*each.name.local == "inert")
    });
    !inert && (!seen || has_fresh_box(id) && document().resolved_style_value(id, "visibility") == "visible")
}

// ---- States

fn styled(is: bool) {
    page().version += u64::from(is);
}

fn focus(scope: Scope, args: Args, _: Give) {
    let id = page().node(whole(scope, &args, 0));
    styled(document().hold_focus(id, flag(scope, &args, 1)));
}

fn hover(scope: Scope, args: Args, _: Give) {
    page().fresh();
    let (x, y) = (number(scope, &args, 0) as f32, number(scope, &args, 1) as f32);
    styled(document().set_hover_to(x, y) && document().style_depends_on_state(ElementState::HOVER));
}

fn active(scope: Scope, args: Args, _: Give) {
    let id = page().node(whole(scope, &args, 0));
    styled(document().hold_active(id));
}

fn target(scope: Scope, args: Args, _: Give) {
    let id = page().node(whole(scope, &args, 0));
    let old = page().target.take();
    if let Some(old) = old {
        styled(document().hold_state(old, ElementState::URLTARGET, false));
    }
    page().target = id;
    if let Some(id) = id {
        styled(document().hold_state(id, ElementState::URLTARGET, true));
    }
}

fn top(scope: Scope, args: Args, _: Give) {
    document().set_on_top(node(scope, &args, 0), flag(scope, &args, 1));
    styled(true);
}

fn state(scope: Scope, args: Args, _: Give) {
    let state = match string(scope, &args, 1).as_str() {
        "indeterminate" => ElementState::INDETERMINATE,
        "checked" => ElementState::CHECKED,
        "valid" => ElementState::VALID,
        "invalid" => ElementState::INVALID,
        "user-valid" => ElementState::USER_VALID,
        "user-invalid" => ElementState::USER_INVALID,
        "modal" => ElementState::MODAL,
        "defined" => ElementState::DEFINED,
        "disabled" => ElementState::DISABLED,
        "enabled" => ElementState::ENABLED,
        "in-range" => ElementState::INRANGE,
        "out-of-range" => ElementState::OUTOFRANGE,
        "default" => ElementState::DEFAULT,
        "popover-open" => ElementState::POPOVER_OPEN,
        _ => return,
    };
    styled(document().hold_state(node(scope, &args, 0), state, flag(scope, &args, 2)));
}

/// Whether a style asks what only the page's side knows of a field.
fn asks_states(_: Scope, _: Args, mut give: Give) {
    page().fresh();
    give.set_bool(document().asks_for_validity());
}

/// A custom element that is a control of its form.
fn formed(scope: Scope, args: Args, _: Give) {
    if let Some(element) = document().get_node_mut(node(scope, &args, 0)).and_then(Node::element_data_mut) {
        element.is_formed = true;
    }
}

/// The states a custom element says it is in, which `:state()` asks for.
fn custom_states(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    let states = string(scope, &args, 1).split_whitespace().map(ToOwned::to_owned).collect();
    if let Some(element) = document().get_node_mut(id).and_then(Node::element_data_mut) {
        element.custom_states = states;
    }
    document().hold_restyle(id);
    changed(id);
}

/// What an element says it is when no attribute does.
fn tell(scope: Scope, args: Args, _: Give) {
    let (name, value) = (string(scope, &args, 1), maybe(scope, &args, 2));
    if let Some(element) = document().get_node_mut(node(scope, &args, 0)).and_then(Node::element_data_mut) {
        element.told.retain(|(known, _)| *known != name);
        element.told.extend(value.map(|value| (name, value)));
    }
}

/// Shows the value a field holds.
fn show_value(id: NodeId) {
    let text = page().values.get(&id).cloned().unwrap_or_default();
    document().hold_text(id, &text);
}

fn set_value(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    let text = string(scope, &args, 1);
    if page().values.get(&id) == Some(&text) {
        return;
    }
    page().values.insert(id, text);
    show_value(id);
    mark(page(), id);
    changed(id);
}

fn set_checked(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    let on = flag(scope, &args, 1);
    let document = document();
    let held = document.get_node(id).and_then(Node::element_data).and_then(|element| element.checkbox_input_checked());
    if held == Some(on) {
        return;
    }
    document.changes_inside(id);
    document.snapshot_node_and(id, ElementState::CHECKED, |node| {
        if let Some(element) = node.element_data_mut() {
            element.set_checkbox_input_checked(on);
        }
        node.mark_ancestors_dirty();
    });
    changed(id);
}

// ---- What a canvas draws

fn key(scope: &v8::PinScope, args: &Args, at: i32) -> u32 {
    args.get(at).uint32_value(scope).unwrap_or_default()
}

/// The numbers in an array of scripts.
fn floats(scope: &v8::PinScope, args: &Args, at: i32) -> Vec<f64> {
    let Ok(all) = v8::Local::<v8::Float64Array>::try_from(args.get(at)) else { return Vec::new() };
    let mut out = vec![0.0; all.length()];
    let _ = scope;
    all.copy_contents(bytemuck::cast_slice_mut(&mut out));
    out
}

fn canvas_size(scope: Scope, args: Args, _: Give) {
    page().app().canvases.size(key(scope, &args, 0), key(scope, &args, 1), key(scope, &args, 2));
}

fn canvas_copy(scope: Scope, args: Args, _: Give) {
    page().app().canvases.copy(key(scope, &args, 0), key(scope, &args, 1));
}

fn canvas_forget(scope: Scope, args: Args, _: Give) {
    page().app().canvases.forget(key(scope, &args, 0));
}

fn canvas_draw(scope: Scope, args: Args, _: Give) {
    let (key, numbers) = (key(scope, &args, 0), floats(scope, &args, 1));
    let texts = match v8::Local::<v8::Array>::try_from(args.get(2)) {
        Ok(all) => (0..all.length()).filter_map(|at| all.get_index(scope, at)).map(|one| one.to_rust_string_lossy(scope)).collect::<Vec<_>>(),
        Err(_) => Vec::new(),
    };
    page().app().canvases.draw(document(), key, &numbers, &texts);
}

fn canvas_read(scope: Scope, args: Args, mut give: Give) {
    let (x, y, width, height) = (number(scope, &args, 1), number(scope, &args, 2), key(scope, &args, 3) as usize, key(scope, &args, 4) as usize);
    let bytes = match page().app().canvases.get(key(scope, &args, 0)) {
        Some(canvas) => canvas.read(x as i64, y as i64, width, height),
        None => vec![0; width * height * 4],
    };
    give.set(buffer(scope, bytes).into());
}

fn canvas_write(scope: Scope, args: Args, _: Give) {
    let Some(bytes) = bytes(&args, 4) else { return };
    let place: Vec<f64> = (5..9).map(|at| number(scope, &args, at)).collect();
    let part = kurbo::Rect::new(place[0], place[1], place[0] + place[2], place[1] + place[3]);
    let (x, y, width) = (number(scope, &args, 1) as i64, number(scope, &args, 2) as i64, key(scope, &args, 3) as usize);
    if let Some(canvas) = page().app().canvases.get_mut(key(scope, &args, 0)) {
        canvas.write(x, y, width, bytes, part);
    }
}

fn canvas_file(scope: Scope, args: Args, mut give: Give) {
    let made = page().app().canvases.get(key(scope, &args, 0)).map(|canvas| canvas.encode(&string(scope, &args, 1), (number(scope, &args, 2) * 100.0).round().clamp(1.0, 100.0) as u8));
    if let Some(Ok(bytes)) = made {
        give.set(buffer(scope, bytes).into());
    }
}

fn canvas_text(scope: Scope, args: Args, mut give: Give) {
    let (font, text) = (string(scope, &args, 0), string(scope, &args, 1));
    give_numbers(scope, &mut give, &canvas::measure(document(), &font, &text));
}

fn canvas_hits(scope: Scope, args: Args, mut give: Give) {
    give.set_bool(canvas::hits(&floats(scope, &args, 0)));
}

fn canvas_path(scope: Scope, args: Args, mut give: Give) {
    give_numbers(scope, &mut give, &canvas::path_of(&string(scope, &args, 0)));
}

fn canvas_show(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    if let Some(canvas) = page().app().canvases.get(key(scope, &args, 1)) {
        document().hold_picture(id, canvas.shown());
    }
}

/// Keeps the picture of an `<img>` or of a file as a canvas does, and gives its size.
fn canvas_image(scope: Scope, args: Args, mut give: Give) {
    if let Some((width, height)) = page().app().canvases.take_image(document(), node(scope, &args, 0), key(scope, &args, 1)) {
        give_numbers(scope, &mut give, &[width.into(), height.into()]);
    }
}

fn canvas_decode(scope: Scope, args: Args, mut give: Give) {
    let Some(bytes) = bytes(&args, 0) else { return };
    if let Some((width, height)) = page().app().canvases.take_file(&bytes, key(scope, &args, 1)) {
        give_numbers(scope, &mut give, &[width.into(), height.into()]);
    }
}

fn base64(scope: Scope, args: Args, mut give: Give) {
    give_text(scope, &mut give, &to_base64(&bytes(&args, 0).unwrap_or_default()));
}

/// The red, green, blue and alpha of a color as a style writes it, or nothing.
fn color(scope: Scope, args: Args, mut give: Give) {
    let Some(color) = document().read_color(&string(scope, &args, 0)) else { return };
    give_numbers(scope, &mut give, &color);
}

// ---- What loads

fn image(scope: Scope, args: Args, mut give: Give) {
    document().handle_messages();
    match document().picture_size(node(scope, &args, 0)) {
        Some((width, height)) => give_numbers(scope, &mut give, &[width.into(), height.into()]),
        None => give.set_null(),
    }
}

fn loading(_: Scope, _: Args, mut give: Give) {
    give.set_bool(!page().awaited.is_empty());
}

fn event<'s>(
    scope: &v8::PinScope<'s, '_>,
    id: NodeId,
    kind: &str,
    name: &str,
    init: &[(&str, v8::Local<'s, v8::Value>)],
) -> v8::Local<'s, v8::Value> {
    let members = v8::Object::new(scope);
    for (key, value) in init {
        members.set(scope, scripts::text(scope, key).into(), *value);
    }
    let id = v8::Integer::new(scope, page().number(id));
    let (kind, name) = (scripts::text(scope, kind), scripts::text(scope, name));
    array(scope, [id.into(), kind.into(), name.into(), members.into()]).into()
}

fn loaded(scope: Scope, _: Args, mut give: Give) {
    let page = page();
    page.document.handle_messages();
    let mut told = Vec::new();
    let mut awaited = std::mem::take(&mut page.awaited);
    awaited.dedup();
    for id in awaited {
        let Some(node) = page.document.get_node(id) else { continue };
        let Some(element) = node.element_data() else { continue };
        // A picture loads wherever it stands, and a sheet only in the page.
        if !node.flags.contains(NodeFlags::IS_IN_DOCUMENT) && &*element.name.local != "img" {
            continue;
        }
        let value = |name: &str| element.attrs().iter().find(|one| &*one.name.local == name).map(|one| &*one.value);
        let came = match &*element.name.local {
            "iframe" => {
                told.push(event(scope, id, "Event", "frame", &[]));
                continue;
            }
            "img" | "input" if value("src").is_none_or(str::is_empty) => continue,
            "img" | "input" => page.document.picture_size(id).is_some(),
            "style" => true,
            _ if value("href").is_none_or(str::is_empty) => continue,
            _ => match value("rel").unwrap_or_default().to_ascii_lowercase().as_str() {
                "stylesheet" => page.document.node_has_stylesheet(id),
                "preload" | "modulepreload" | "prefetch" => true,
                _ => continue,
            },
        };
        told.push(event(scope, id, "Event", if came { "load" } else { "error" }, &[]));
    }
    page.version += 1;
    give.set(array(scope, told).into());
}

// ---- Styles

fn computed(scope: Scope, args: Args, mut give: Give) {
    page().fresh();
    let id = node(scope, &args, 0);
    let name = string(scope, &args, 1);
    let of = match maybe(scope, &args, 2).as_deref().map(|pseudo| pseudo.trim_start_matches(':')) {
        Some("before") => document().get_node(id).and_then(Node::before),
        Some("after") => document().get_node(id).and_then(Node::after),
        Some("backdrop") => document().backdrop(id),
        _ => Some(id),
    };
    let value = of.map(|of| document().resolved_style_value(of, &name)).unwrap_or_default();
    give_text(scope, &mut give, &value);
}

fn style_names(scope: Scope, _: Args, mut give: Give) {
    give_texts(scope, &mut give, blitz_dom::resolved_style_property_names());
}

/// The property that a member of a style stands for: `marginTop`, `webkitAppearance` or `margin-top`.
fn style_name(scope: Scope, args: Args, mut give: Give) {
    let member = string(scope, &args, 0);
    let mut name = String::with_capacity(member.len() + 2);
    if member.starts_with("webkit") || member.starts_with("moz") {
        name.push('-');
    }
    for letter in member.chars() {
        if letter.is_ascii_uppercase() {
            name.push('-');
        }
        name.push(letter.to_ascii_lowercase());
    }
    if member.contains('-') && member.contains(|letter: char| letter.is_ascii_uppercase()) || !blitz_dom::is_style_property(&name) {
        return give.set_null();
    }
    give_text(scope, &mut give, &name);
}

fn style_shorthands(scope: Scope, _: Args, mut give: Give) {
    give_texts(scope, &mut give, blitz_dom::style_shorthand_names());
}

fn style_text(scope: Scope, args: Args, mut give: Give) {
    give_text(scope, &mut give, &document().style_attr_serialize(&string(scope, &args, 0)));
}

fn style_list(scope: Scope, args: Args, mut give: Give) {
    give_texts(scope, &mut give, document().style_attr_names(&string(scope, &args, 0)));
}

fn style_get(scope: Scope, args: Args, mut give: Give) {
    let value = document().style_attr_get_property(&string(scope, &args, 0), &string(scope, &args, 1));
    give_text(scope, &mut give, &value);
}

fn style_important(scope: Scope, args: Args, mut give: Give) {
    give.set_bool(document().style_attr_is_important(&string(scope, &args, 0), &string(scope, &args, 1)));
}

fn style_set(scope: Scope, args: Args, mut give: Give) {
    let old = string(scope, &args, 0);
    let (name, value) = (string(scope, &args, 1), string(scope, &args, 2));
    let new = document().style_attr_set_property(&old, &name, &value, flag(scope, &args, 3));
    give_text(scope, &mut give, &new.unwrap_or(old));
}

fn style_remove(scope: Scope, args: Args, mut give: Give) {
    let old = string(scope, &args, 0);
    let new = document().style_attr_remove_property(&old, &string(scope, &args, 1)).map(|(new, _)| new);
    give_text(scope, &mut give, &new.unwrap_or(old));
}

fn supports(scope: Scope, args: Args, mut give: Give) {
    give.set_bool(document().css_supports_condition(&string(scope, &args, 0)));
}

fn media(scope: Scope, args: Args, mut give: Give) {
    page().fit();
    give.set_bool(document().matches_media(&string(scope, &args, 0)));
}

/// A media query as Chrome writes it.
fn media_text(scope: Scope, args: Args, mut give: Give) {
    let text = blitz_dom::parse_media_query(&string(scope, &args, 0)).css_text();
    give_text(scope, &mut give, &text);
}

fn sheets(scope: Scope, _: Args, mut give: Give) {
    let mut all: Vec<NodeId> = document().stylesheet_owner_nodes().collect();
    all.sort_by_cached_key(|id| document().tree_place(*id));
    give_nodes(scope, &mut give, all);
}

fn has_sheet(scope: Scope, args: Args, mut give: Give) {
    give.set_bool(document().node_has_stylesheet(node(scope, &args, 0)));
}

fn sheet_off(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    document().set_stylesheet_disabled(id, flag(scope, &args, 1));
    changed(id);
}

fn rule_count(scope: Scope, args: Args, mut give: Give) {
    let count = document().stylesheet_rule_count(node(scope, &args, 0), &way(scope, &args, 1)).unwrap_or_default();
    give.set_int32(i32::try_from(count).unwrap_or(i32::MAX));
}

/// The way to a rule, as `2,0` for the first rule in the sheet's third.
fn way(scope: &v8::PinScope, args: &Args, at: i32) -> Vec<usize> {
    maybe(scope, args, at).unwrap_or_default().split(',').filter_map(|one| one.parse().ok()).collect()
}

/// A rule's type, its text and its interface, and then the name and the text of each thing it tells.
fn rule(scope: Scope, args: Args, mut give: Give) {
    let way = way(scope, &args, 1);
    let Some(rule) = document().stylesheet_rule_info(node(scope, &args, 0), &way) else { return give.set_null() };
    let mut told = vec![
        v8::Integer::new(scope, rule.rule_type.into()).into(),
        scripts::text(scope, &rule.css_text).into(),
        scripts::text(scope, rule.interface).into(),
    ];
    for (name, value) in &rule.attributes {
        told.push(scripts::text(scope, name).into());
        told.push(scripts::text(scope, value).into());
    }
    give.set(array(scope, told).into());
}

fn rule_style(scope: Scope, args: Args, mut give: Give) {
    let text = document().stylesheet_rule_style_css_text(node(scope, &args, 0), &way(scope, &args, 1));
    give_text(scope, &mut give, &text.unwrap_or_default());
}

fn rule_style_get(scope: Scope, args: Args, mut give: Give) {
    let value = document().stylesheet_rule_style_get_property(node(scope, &args, 0), &way(scope, &args, 1), &string(scope, &args, 2));
    give_text(scope, &mut give, &value.unwrap_or_default().0);
}

fn rule_style_names(scope: Scope, args: Args, mut give: Give) {
    let names = document().stylesheet_rule_style_property_names(node(scope, &args, 0), &way(scope, &args, 1));
    give_texts(scope, &mut give, names.unwrap_or_default());
}

fn rule_style_set(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    if document().stylesheet_rule_style_set_css_text(id, &way(scope, &args, 1), &string(scope, &args, 2)).is_ok() {
        document().sheet_changed(id);
        page().version += 1;
    }
}

fn rule_selector(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    if document().stylesheet_rule_set_selector_text(id, &way(scope, &args, 1), &string(scope, &args, 2)).is_ok() {
        document().sheet_changed(id);
        page().version += 1;
    }
}

/// What tells one sheet of an element from the next.
fn sheet_mark(scope: Scope, args: Args, mut give: Give) {
    give.set_double(document().stylesheet_mark(node(scope, &args, 0)) as f64);
}

fn give_rule_error(scope: &v8::PinScope, give: &mut Give, id: NodeId, error: Option<blitz_dom::CssomError>) {
    changed(id);
    let name = error.map(blitz_dom::CssomError::dom_exception_name);
    give_maybe(scope, give, name);
}

fn insert_rule(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    let at = usize::try_from(whole(scope, &args, 2)).unwrap_or_default();
    let error = document().stylesheet_insert_rule(id, &way(scope, &args, 3), &string(scope, &args, 1), at).err();
    document().sheet_changed(id);
    page().version += 1;
    give_rule_error(scope, &mut give, id, error);
}

fn delete_rule(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    let at = usize::try_from(whole(scope, &args, 1)).unwrap_or_default();
    let error = document().stylesheet_delete_rule(id, &way(scope, &args, 2), at).err();
    document().sheet_changed(id);
    page().version += 1;
    give_rule_error(scope, &mut give, id, error);
}

// ---- Addresses and bytes

fn give_url(scope: &v8::PinScope, give: &mut Give, url: &Url) {
    let origin = quirks::origin(url);
    give_texts(scope, give, [
        quirks::href(url), &origin, quirks::protocol(url), quirks::username(url), quirks::password(url), quirks::host(url),
        quirks::hostname(url), quirks::port(url), quirks::pathname(url), quirks::search(url), quirks::hash(url),
    ]);
}

fn url(scope: Scope, args: Args, mut give: Give) {
    let (text, base) = (string(scope, &args, 0), string(scope, &args, 1));
    let found = if base.is_empty() { Url::parse(&text) } else { Url::parse(&base).and_then(|base| base.join(&text)) };
    match found {
        Ok(url) => give_url(scope, &mut give, &url),
        Err(_) => give.set_null(),
    }
}

fn url_set(scope: Scope, args: Args, mut give: Give) {
    let Ok(mut url) = Url::parse(&string(scope, &args, 0)) else { return give.set_null() };
    let value = string(scope, &args, 2);
    let fine = match string(scope, &args, 1).as_str() {
        "href" => quirks::set_href(&mut url, &value).is_ok(),
        "protocol" => quirks::set_protocol(&mut url, &value).is_ok(),
        "username" => quirks::set_username(&mut url, &value).is_ok(),
        "password" => quirks::set_password(&mut url, &value).is_ok(),
        "host" => quirks::set_host(&mut url, &value).is_ok(),
        "hostname" => quirks::set_hostname(&mut url, &value).is_ok(),
        "port" => quirks::set_port(&mut url, &value).is_ok(),
        "pathname" => {
            quirks::set_pathname(&mut url, &value);
            true
        }
        "search" => {
            quirks::set_search(&mut url, &value);
            true
        }
        "hash" => {
            quirks::set_hash(&mut url, &value);
            true
        }
        _ => false,
    };
    if fine { give_url(scope, &mut give, &url) } else { give.set_null() }
}

fn encode(scope: Scope, args: Args, mut give: Give) {
    give.set(buffer(scope, string(scope, &args, 0).into_bytes()).into());
}

fn decode(scope: Scope, args: Args, mut give: Give) {
    let all = bytes(&args, 0).unwrap_or_default();
    let from = usize::try_from(whole(scope, &args, 1)).unwrap_or_default().min(all.len());
    let to = (from + usize::try_from(whole(scope, &args, 2)).unwrap_or_default()).min(all.len());
    let part = &all[from..to];
    if flag(scope, &args, 3) && std::str::from_utf8(part).is_err() {
        return give.set_null();
    }
    give_text(scope, &mut give, &String::from_utf8_lossy(part));
}

fn digest(scope: Scope, args: Args, mut give: Give) {
    let bytes = bytes(&args, 1).unwrap_or_default();
    let made = match string(scope, &args, 0).to_ascii_uppercase().as_str() {
        "SHA-1" => sha1::Sha1::digest(&bytes).to_vec(),
        "SHA-256" => sha2::Sha256::digest(&bytes).to_vec(),
        "SHA-384" => sha2::Sha384::digest(&bytes).to_vec(),
        "SHA-512" => sha2::Sha512::digest(&bytes).to_vec(),
        _ => return give.set_null(),
    };
    give.set(buffer(scope, made).into());
}

fn request(scope: Scope, args: Args, mut give: Give) {
    let (method, url) = (string(scope, &args, 0), string(scope, &args, 1));
    let flat: Vec<String> = v8::Local::<v8::Array>::try_from(args.get(2))
        .map(|all| (0..all.length()).filter_map(|at| all.get_index(scope, at)).map(|one| one.to_rust_string_lossy(scope)).collect())
        .unwrap_or_default();
    let headers: Vec<(String, String)> = flat.chunks_exact(2).map(|pair| (pair[0].clone(), pair[1].clone())).collect();
    let body = bytes(&args, 3).unwrap_or_default();
    let kind = string(scope, &args, 4);
    let page = page();
    let from = page.home.to_string();
    let Some(answer) = page.app().request(&method, &url, &headers, &body, &kind, &from) else { return give.set_null() };
    let now = page.now();
    let headers = array(scope, answer.headers.iter().filter(|(name, _)| !name.eq_ignore_ascii_case("set-cookie")).flat_map(
        |(name, value)| [scripts::text(scope, name).into(), scripts::text(scope, value).into()],
    ));
    let status = v8::Integer::new(scope, answer.status.into());
    let told = scripts::text(scope, reason(answer.status));
    let body = buffer(scope, answer.bytes.to_vec());
    let (url, now) = (scripts::text(scope, &answer.url), v8::Number::new(scope, now));
    give.set(array(scope, [status.into(), told.into(), headers.into(), body.into(), url.into(), now.into()]).into());
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        410 => "Gone",
        419 => "Page Expired",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "",
    }
}

// ---- The visitor

fn cookies(scope: Scope, _: Args, mut give: Give) {
    let page = page();
    let (url, now) = (page.home.clone(), page.now());
    give_text(scope, &mut give, &page.app().visitor.cookies(&url, now, true));
}

fn set_cookie(scope: Scope, args: Args, _: Give) {
    let page = page();
    let (url, now) = (page.home.clone(), page.now());
    page.app().visitor.take_cookie(&string(scope, &args, 0), &url, now, true);
}

fn storage(scope: Scope, args: Args, mut give: Give) {
    let page = page();
    let origin = page.home.origin().ascii_serialization();
    let visitor = &mut page.app().visitor;
    let all = if string(scope, &args, 0) == "local" { &mut visitor.local } else { &mut visitor.session };
    let stored = all.entry(origin).or_default();
    let key = || string(scope, &args, 2);
    match string(scope, &args, 1).as_str() {
        "keys" => give_texts(scope, &mut give, stored.keys()),
        "get" => give_maybe(scope, &mut give, stored.get(&key())),
        "set" => stored.set(&key(), &string(scope, &args, 3)),
        "remove" => stored.remove(&key()),
        _ => stored.clear(),
    }
}

/// Keeps the records of the page's databases.
fn records(scope: Scope, args: Args, mut give: Give) {
    let page = page();
    let origin = page.home.origin().ascii_serialization();
    let all = page.app().visitor.records.entry(origin).or_default();
    let key = string(scope, &args, 1);
    match string(scope, &args, 0).as_str() {
        "keys" => give_texts(scope, &mut give, all.keys()),
        "get" => give_maybe(scope, &mut give, all.get(&key).map(String::as_str)),
        "set" => drop(all.insert(key, string(scope, &args, 2))),
        _ => drop(all.remove(&key)),
    }
}

fn history(scope: Scope, args: Args, _: Give) {
    let page = page();
    let url = string(scope, &args, 1);
    if let Ok(url) = Url::parse(&url) {
        page.url = url.clone();
        page.home = url;
    }
    // The visitor goes back and forth among whole pages.
    if page.holder.is_some() {
        return;
    }
    let scroll = page.document.viewport_scroll();
    let entry = Entry { url, state: maybe(scope, &args, 2), document: page.document_number, scroll: (scroll.x, scroll.y) };
    page.app().visitor.keep_scroll(entry.scroll);
    page.app().visitor.push(entry, string(scope, &args, 0) == "replace");
}

fn history_length(_: Scope, _: Args, mut give: Give) {
    give.set_int32(i32::try_from(page().app().visitor.entries.len()).unwrap_or(i32::MAX));
}

fn travel(scope: Scope, args: Args, mut give: Give) {
    let page = page();
    if page.holder.is_some() {
        return give.set_null();
    }
    let number = page.document_number;
    let scroll = page.document.viewport_scroll();
    let visitor = &mut page.app().visitor;
    let Some(to) = visitor.step(whole(scope, &args, 0)) else { return give.set_null() };
    let entry = visitor.entries[to].clone();
    let same = entry.document == number;
    if same {
        visitor.keep_scroll((scroll.x, scroll.y));
        visitor.at = to;
        if let Ok(url) = Url::parse(&entry.url) {
            page.url = url;
        }
    }
    let url = scripts::text(scope, &entry.url);
    let state = entry.state.map_or_else(|| v8::null(scope).into(), |state| scripts::text(scope, &state).into());
    let (x, y) = entry.scroll;
    give.set(array(scope, [url.into(), state, v8::Boolean::new(scope, same).into(), v8::Number::new(scope, x).into(), v8::Number::new(scope, y).into()]).into());
}

/// How far the page was scrolled when the visitor left it, when they came back to it.
fn came_back_to(scope: Scope, _: Args, mut give: Give) {
    match page().came_back_to.take() {
        Some((x, y)) => give.set(array(scope, [v8::Number::new(scope, x).into(), v8::Number::new(scope, y).into()]).into()),
        None => give.set_null(),
    }
}

fn leave(scope: Scope, args: Args, _: Give) {
    page().leave = serde_json::from_str(&string(scope, &args, 0)).ok();
}

fn popup(scope: Scope, args: Args, _: Give) {
    page().outermost().popups.push(string(scope, &args, 0));
}

fn download(scope: Scope, args: Args, _: Give) {
    page().outermost().downloads.push(string(scope, &args, 0));
}

fn referrer(scope: Scope, _: Args, mut give: Give) {
    give_text(scope, &mut give, &page().referrer);
}

fn clipboard(scope: Scope, args: Args, mut give: Give) {
    let visitor = &mut page().app().visitor;
    match maybe(scope, &args, 0) {
        Some(text) => visitor.clipboard = text,
        None => give_text(scope, &mut give, &visitor.clipboard),
    }
}

fn dialog(scope: Scope, args: Args, mut give: Give) {
    let (kind, text) = (string(scope, &args, 0), string(scope, &args, 1));
    let page = page();
    page.outermost().notes.push(format!("the page's {kind} said {text:?}"));
    page.outermost().dialogs.push(text);
    if !page.app().accepts_dialogs {
        return give.set_null();
    }
    let answer = page.app().dialog_text.clone().or_else(|| maybe(scope, &args, 2)).unwrap_or_default();
    give_text(scope, &mut give, &answer);
}

fn view(scope: Scope, args: Args, mut give: Give) {
    page().fit();
    let document = document();
    let (width, height) = window(document);
    let scroll = document.viewport_scroll();
    give.set_double(match whole(scope, &args, 0) {
        0 => width.into(),
        1 => height.into(),
        2 => scroll.x,
        _ => scroll.y,
    });
}

fn quirky(_: Scope, _: Args, mut give: Give) {
    give.set_bool(page().quirky);
}

// ---- Scripts

fn line(_: Scope, _: Args, mut give: Give) {
    give.set_int32(page().parser.as_ref().map_or(1, parse::Parser::script_line));
}

fn write(scope: Scope, args: Args, mut give: Give) {
    let parser = page().parser.as_ref();
    give.set_bool(parser.is_some());
    if let Some(parser) = parser {
        parser.write(&string(scope, &args, 0));
    }
}

fn run(scope: Scope, args: Args, mut give: Give) {
    let (code, url, line) = (string(scope, &args, 0), string(scope, &args, 1), whole(scope, &args, 2));
    if let Some(value) = scripts::run(scope, &code, &url, line) {
        give.set(value);
    }
}

fn module(scope: Scope, args: Args, mut give: Give) {
    let (url, source) = (string(scope, &args, 0), maybe(scope, &args, 1));
    let promise = scripts::promised(scope, |scope| Some(scripts::run_module(scope, &url, source.as_deref())?.1));
    if let Some(promise) = promise {
        give.set(promise.into());
    }
}

fn import_map(scope: Scope, args: Args, _: Give) {
    if let Err(why) = scripts::read_import_map(&string(scope, &args, 0), &string(scope, &args, 1)) {
        wrong(scope, &args, &why, "SyntaxError");
    }
}

fn microtask(scope: Scope, args: Args, _: Give) {
    if let Ok(run) = v8::Local::<v8::Function>::try_from(args.get(0)) {
        scope.enqueue_microtask(run);
    }
}

fn log(scope: Scope, args: Args, _: Give) {
    page().outermost().printed.push((string(scope, &args, 0), string(scope, &args, 1)));
}

fn report(scope: Scope, args: Args, _: Give) {
    page().outermost().errors.push(scripts::without_own(&string(scope, &args, 0)));
}

fn note(scope: Scope, args: Args, _: Give) {
    page().outermost().notes.push(string(scope, &args, 0));
}

fn lack(scope: Scope, args: Args, _: Give) {
    page().outermost().lacks.push(string(scope, &args, 0));
}

fn gap(scope: Scope, args: Args, _: Give) {
    let gap = string(scope, &args, 0);
    let gaps = &mut page().outermost().gaps;
    if !gaps.contains(&gap) {
        gaps.push(gap);
    }
}

fn microtasks(scope: Scope, args: Args, _: Give) {
    scripts::microtasks(scope, args.this());
}

// ---- Time

fn version(_: Scope, _: Args, mut give: Give) {
    give.set_double(page().version as f64);
}

fn draw(scope: Scope, _: Args, mut give: Give) {
    let page = page();
    page.fresh();
    let mut told = Vec::new();
    while let Some(one) = page.document.pop_pending_event() {
        let (kind, label, value, elapsed, pseudo) = match &one.data {
            DomEventData::TransitionRun(event)
            | DomEventData::TransitionStart(event)
            | DomEventData::TransitionEnd(event)
            | DomEventData::TransitionCancel(event) => {
                ("TransitionEvent", "propertyName", &event.property_name, event.elapsed_time, &event.pseudo_element)
            }
            DomEventData::AnimationStart(event)
            | DomEventData::AnimationEnd(event)
            | DomEventData::AnimationIteration(event)
            | DomEventData::AnimationCancel(event) => {
                ("AnimationEvent", "animationName", &event.animation_name, event.elapsed_time, &event.pseudo_element)
            }
            _ => continue,
        };
        let name = one.data.name();
        let members = [
            (label, scripts::text(scope, value).into()),
            ("elapsedTime", v8::Number::new(scope, elapsed.into()).into()),
            ("pseudoElement", scripts::text(scope, pseudo).into()),
            ("bubbles", v8::Boolean::new(scope, true).into()),
        ];
        told.push(event(scope, one.target, kind, name, &members));
    }
    give.set(array(scope, told).into());
}

fn moving(_: Scope, _: Args, mut give: Give) {
    let page = page();
    let since = (page.now() - page.origin_time) / 1000.0;
    give.set_double(page.document.next_turn(since).map_or(0.0, |at| page.origin_time + at * 1000.0));
}

/// Moves a script's animation to a part of its way. Whether the script itself did that, or time.
fn effect(scope: Scope, args: Args, _: Give) {
    let node = node(scope, &args, 0);
    let (pseudo, keyframes, composite) = (maybe(scope, &args, 1), string(scope, &args, 3), string(scope, &args, 4));
    let effect = Effect { node, pseudo: pseudo.as_deref(), id: number(scope, &args, 2) as u64, keyframes: &keyframes, composite: &composite };
    let progress = (!args.get(5).is_null()).then(|| number(scope, &args, 5));
    document().move_effect(&effect, progress);
    if flag(scope, &args, 6) {
        changed(node);
    } else {
        page().outdate();
    }
}

fn ease(scope: Scope, args: Args, mut give: Give) {
    match document().ease(&string(scope, &args, 0), number(scope, &args, 1), flag(scope, &args, 2)) {
        Some(at) => give.set_double(at),
        None => give.set_null(),
    }
}

/// The transitions and animations of the styles, each with its times in milliseconds of the page's.
fn animations(scope: Scope, _: Args, mut give: Give) {
    let page = page();
    page.fresh();
    let all = page.document.style_animations();
    let told: Vec<_> = all
        .iter()
        .map(|one| {
            let text = |text: &str| scripts::text(scope, text).into();
            let seconds = |time: f64| v8::Number::new(scope, (time * 1e6).round() / 1e3).into();
            let [from, to, easing] = one.between.as_ref().map_or([""; 3], |between| between.each_ref().map(String::as_str));
            let node = page.number(one.node);
            let members = [
                v8::Integer::new(scope, node).into(),
                text(one.pseudo.unwrap_or_default()),
                text(&one.name),
                v8::Boolean::new(scope, one.is_transition).into(),
                seconds(one.starts),
                seconds(one.delay),
                seconds(one.duration),
                v8::Number::new(scope, one.iterations).into(),
                text(one.fill),
                text(one.direction),
                v8::Boolean::new(scope, one.is_paused).into(),
                text(from),
                text(to),
                text(easing),
            ];
            array(scope, members).into()
        })
        .collect();
    give.set(array(scope, told).into());
}

fn end_animation(scope: Scope, args: Args, _: Give) {
    let id = node(scope, &args, 0);
    let (pseudo, name) = (string(scope, &args, 1), string(scope, &args, 2));
    let page = page();
    let now = (page.now() - page.origin_time) / 1000.0;
    let pseudo = (!pseudo.is_empty()).then_some(pseudo.as_str());
    page.document.end_style_animation(id, pseudo, &name, flag(scope, &args, 3), flag(scope, &args, 4), now);
    changed(id);
}

fn now(scope: Scope, args: Args, _: Give) {
    let now = number(scope, &args, 0);
    let app = page().app();
    app.now = app.now.max(now);
}

fn touch(_: Scope, _: Args, _: Give) {
    page().version += 1;
}

// ---- Pages in the page

fn next_script(_: Scope, _: Args, mut give: Give) {
    let script = page().next_script();
    give_node(&mut give, script);
}

/// Gives the page a script made its world of scripts, and the script that page's side of the browser.
fn open<'s>(scope: &mut v8::PinScope<'s, '_>, mut made: Box<Page>) -> v8::Local<'s, v8::Object> {
    let (context, object) = scripts::new_world(scope, &mut made);
    let side = v8::Local::new(scope, &object);
    page().app().frames.push(Open { page: made, context, object });
    side
}

/// Opens an address, or a given text, in an iframe. Gives the page's side of the browser with its address, or null when
/// nothing answered.
fn frame(scope: Scope, args: Args, mut give: Give) {
    let holder = page();
    let id = node(scope, &args, 0);
    let (address, srcdoc) = (string(scope, &args, 1), maybe(scope, &args, 2));
    let form = maybe(scope, &args, 3).map(|kind| (kind, from_base64(string(scope, &args, 4).as_bytes()).unwrap_or_default()));
    let Ok(url) = Url::parse(&address) else { return give.set_null() };
    let from = string(scope, &args, 5);
    let (at, kind, bytes) = if srcdoc.is_some() || url.scheme() == "about" {
        (url, "text/html".to_owned(), srcdoc.unwrap_or_default().into_bytes())
    } else {
        let (method, headers, body) = match form {
            Some((kind, body)) => ("POST", vec![("content-type".to_owned(), kind)], body),
            None => ("GET", Vec::new(), Vec::new()),
        };
        let Some(answer) = holder.app().request(method, &address, &headers, &body, "iframe", &from) else { return give.set_null() };
        if answer.status >= 400 {
            holder.outermost().notes.push(format!("the app answered {} to {}", answer.status, url.path()));
        }
        let mut at = Url::parse(&answer.url).unwrap_or_else(|_| url.clone());
        if at.fragment().is_none() {
            at.set_fragment(url.fragment());
        }
        if answer.header("content-disposition").is_some_and(|how| how.trim_start().starts_with("attachment")) {
            holder.outermost().downloads.push(at.into());
            return give.set_null();
        }
        if let Some(why) = refuses_frames(&answer, &at, &holder.home) {
            holder.outermost().notes.push(format!("the frame stays empty, as {} says {why}", at.path()));
            return give.set_null();
        }
        (at, answer.header("content-type").unwrap_or("text/html").to_ascii_lowercase(), answer.bytes.to_vec())
    };
    // A page with no address of its own belongs to the page it is in.
    let home = if at.scheme() == "about" || at.scheme() == "blob" { holder.home.clone() } else { at.clone() };
    let referrer = match Url::parse(&from) {
        Ok(from) if from.origin() != home.origin() => format!("{}/", from.origin().ascii_serialization()),
        _ => from,
    };
    let mut made = Page::new(holder.app(), at.clone(), home, referrer);
    made.show_in(holder, id);
    made.read(&kind, &bytes);
    let number = v8::Integer::new(scope, made.number);
    let side = open(scope, made);
    let at = scripts::text(scope, at.as_str());
    give.set(array(scope, [side.into(), at.into(), number.into()]).into());
}

/// What keeps an answer out of a frame, as a browser keeps it out.
fn refuses_frames(answer: &crate::page::Fetched, at: &Url, home: &Url) -> Option<String> {
    let own = at.origin() == home.origin();
    if let Some(policy) = answer.header("content-security-policy") {
        let named = policy.split(';').find_map(|part| part.trim().strip_prefix("frame-ancestors"));
        if let Some(named) = named {
            let origin = home.origin().ascii_serialization();
            let allows = |one: &str| one == "*" || one == "'self'" && own || one.trim_end_matches('/') == origin || home.scheme() == one.trim_end_matches(':');
            return (!named.split_whitespace().any(allows)).then(|| format!("`frame-ancestors{named}`"));
        }
    }
    let option = answer.header("x-frame-options")?.trim().to_ascii_lowercase();
    (option == "deny" || option == "sameorigin" && !own).then(|| format!("`x-frame-options: {option}`"))
}

/// Takes a page out of its iframe, or ends a worker. Its scripts may still run, so it goes with the next call.
fn close_frame(scope: Scope, args: Args, _: Give) {
    let number = whole(scope, &args, 0);
    let app = page().app();
    if let Some(at) = app.frames.iter().position(|frame| frame.page.number == number) {
        let mut frame = app.frames.remove(at);
        frame.page.close();
        app.closed.push(frame);
    }
}

fn frame_box(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    give_numbers(scope, &mut give, &page().frame_box(id));
}

/// Starts a world of scripts with no page to see.
fn worker(scope: Scope, args: Args, mut give: Give) {
    let holder = page();
    let Ok(url) = Url::parse(&string(scope, &args, 0)) else { return give.set_null() };
    let home = if matches!(url.scheme(), "http" | "https") { url.clone() } else { holder.home.clone() };
    let mut made = Page::new(holder.app(), url, home, String::new());
    made.work_for(holder);
    let number = v8::Integer::new(scope, made.number);
    let side = open(scope, made);
    give.set(array(scope, [side.into(), number.into()]).into());
}

/// Copies a node of another page into this one, and gives the numbers of all of it in the order of the tree.
fn adopt(scope: Scope, args: Args, mut give: Give) {
    let page = page();
    let (number, id) = (whole(scope, &args, 0), whole(scope, &args, 1));
    let from: *mut Page = match page.app().frames.iter_mut().find(|frame| frame.page.number == number) {
        Some(frame) => &raw mut *frame.page,
        None => page.outermost(),
    };
    // SAFETY: both pages are boxed, and they are two.
    let from = unsafe { &mut *from };
    let Some(root) = from.node(id).filter(|_| !std::ptr::eq(from, page)) else { return give.set_null() };
    let mut made = Vec::new();
    copy_over(&from.document, root, &mut page.document, None, &mut made);
    give_nodes(scope, &mut give, made);
}

fn copy_over(from: &BaseDocument, id: NodeId, to: &mut BaseDocument, parent: Option<NodeId>, made: &mut Vec<NodeId>) {
    let Some(node) = from.get_node(id) else { return };
    let new = match &node.data {
        NodeData::Text(text) => to.mutate().create_text_node(&text.content),
        NodeData::Comment { contents } => to.mutate().create_comment_node(contents),
        _ => match node.element_data() {
            Some(element) => to.mutate().create_element(element.name.clone(), element.attrs().to_vec()),
            None => return,
        },
    };
    made.push(new);
    if let Some(parent) = parent {
        to.mutate().append_children(parent, &[new]);
    }
    for child in &node.children {
        copy_over(from, *child, to, Some(new), made);
    }
}

// ---- Shadow trees

fn attach_shadow(scope: Scope, args: Args, mut give: Give) {
    let id = node(scope, &args, 0);
    changed(id);
    give_new(&mut give, document().attach_shadow(id, flag(scope, &args, 1)));
}

fn shadowed(_: Scope, _: Args, mut give: Give) {
    give.set_bool(blitz_dom::has_shadows());
}

fn shadow_root(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, read(scope, &args).shadow_root_id());
}

fn host(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, read(scope, &args).shadow_host_id());
}

fn is_closed(scope: Scope, args: Args, mut give: Give) {
    give.set_bool(read(scope, &args).is_closed_root());
}

fn slot_of(scope: Scope, args: Args, mut give: Give) {
    give_node(&mut give, read(scope, &args).assigned_slot_id());
}

fn assigned(scope: Scope, args: Args, mut give: Give) {
    give_nodes(scope, &mut give, read(scope, &args).assigned().iter().copied());
}

fn changed_slots(scope: Scope, _: Args, mut give: Give) {
    let slots = document().take_changed_slots();
    give_nodes(scope, &mut give, slots);
}

fn numbers(scope: &v8::PinScope, args: &Args, at: i32) -> Vec<NodeId> {
    let Ok(all) = v8::Local::<v8::Array>::try_from(args.get(at)) else { return Vec::new() };
    let page = page();
    (0..all.length()).filter_map(|one| page.node(all.get_index(scope, one)?.int32_value(scope)?)).collect()
}

/// Gives the document or a shadow root the sheets that scripts made.
fn adopt_sheets(scope: Scope, args: Args, _: Give) {
    let root = node(scope, &args, 0);
    document().adopt_sheets(root, numbers(scope, &args, 1));
    page().version += 1;
}

fn make_sheet(scope: Scope, args: Args, _: Give) {
    document().make_apart(node(scope, &args, 0));
    page().version += 1;
}

/// The custom elements in a subtree, also in its shadow trees, each after the one it stands in.
fn customs(scope: Scope, args: Args, mut give: Give) {
    let document = document();
    let mut found = Vec::new();
    let mut rest = vec![node(scope, &args, 0)];
    while let Some(id) = rest.pop() {
        let Some(node) = document.get_node(id) else { continue };
        if let Some(element) = node.element_data()
            && (element.name.local.contains('-') && &*element.name.local != FRAGMENT || element.attrs().iter().any(|one| &*one.name.local == "is"))
        {
            found.push(id);
        }
        rest.extend(node.dom_kids().iter().rev().copied());
        rest.extend(node.shadow_root_id());
    }
    give_nodes(scope, &mut give, found);
}

/// The elements under a node that fit a selector as a person meets them, also in shadow trees.
fn pierce(scope: Scope, args: Args, mut give: Give) {
    let (id, selector) = (node(scope, &args, 0), string(scope, &args, 1));
    give_nodes(scope, &mut give, document().query_piercing(id, &selector).unwrap_or_default());
}
