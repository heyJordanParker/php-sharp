//! What `Sharp\Net\Routes` records of the route it matched, which the request runs once `main` returns.
//!
//! As `ext/sharp/sharp.c` keeps it: the groups open around the route, its handler, and the value the handler takes, or
//! with no handler, the response the match answered.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use crate::mixed::Mixed;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Slot;

/// The routing state of one request.
#[derive(Default)]
pub struct Routed {
    /// The filters of the groups open now, the outermost first.
    open: Vec<Reference>,
    matched: Option<Endpoint>,
    pub(crate) page: crate::page::Served,
}

struct Endpoint {
    filters: Vec<Reference>,
    handler: Option<Reference>,
    argument: Mixed,
}

thread_local! {
    static ROUTED: RefCell<Routed> = RefCell::default();
}

/// What the page the running request draws asks for and shares.
pub(crate) fn served<T>(read: impl FnOnce(&mut crate::page::Served) -> T) -> T {
    ROUTED.with_borrow_mut(|routed| read(&mut routed.page))
}

/// Keeps the object for the request, with the filters of the groups open now.
pub(crate) fn share(held: Reference) {
    ROUTED.with_borrow_mut(|routed| {
        let filters = routed.open.clone();
        routed.page.shared.push((filters, held));
    });
}

/// The object at the place among those the matched route may use. A page calls an object itself only where its request
/// passed each filter a call from the browser passes.
pub(crate) fn shared(at: i64) -> Option<Reference> {
    ROUTED.with_borrow(|routed| {
        let passed = routed.matched.as_ref().map_or(&[][..], |matched| &matched.filters);
        let passes = |filters: &[Reference]| {
            filters.iter().all(|filter| passed.iter().any(|held| held.object() == filter.object()))
        };
        let mut usable = routed.page.shared.iter().filter(|(filters, _)| passes(filters));

        usable.nth(usize::try_from(at).ok()?).map(|(_, held)| held.clone())
    })
}

/// Takes the running request's state, for a request that waits.
#[must_use]
pub fn take() -> Routed {
    ROUTED.take()
}

pub fn put(routed: Routed) {
    ROUTED.set(routed);
}

/// Drops what the request recorded.
pub fn end() {
    drop(ROUTED.take());
}

/// Records the matched route: its handler, or none for a response, with the value the handler takes or the response.
///
/// # Safety
///
/// `argument` points at a value of any type compiled code holds during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_route_endpoint(handler: ManuallyDrop<Option<Reference>>, argument: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    let argument = Mixed::of_slot(unsafe { &*argument });
    let handler = Option::clone(&handler);
    // The route recorded before goes once the state is no longer borrowed, since its free may run code.
    let before = ROUTED.with_borrow_mut(|routed| {
        let filters = routed.open.clone();

        routed.matched.replace(Endpoint { filters, handler, argument })
    });
    drop(before);

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_route_open(filter: ManuallyDrop<Reference>) -> bool {
    ROUTED.with_borrow_mut(|routed| routed.open.push(Reference::clone(&filter)));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_route_close() -> bool {
    let closed = ROUTED.with_borrow_mut(|routed| routed.open.pop());
    drop(closed);

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_route_matched() -> bool {
    ROUTED.with_borrow(|routed| routed.matched.is_some())
}

/// The filter of the matched route's group `depth`, or null past its groups.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_route_filter(depth: i64) -> Option<Reference> {
    ROUTED.with_borrow(|routed| {
        let filters = &routed.matched.as_ref()?.filters;

        usize::try_from(depth).ok().and_then(|depth| filters.get(depth)).cloned()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_route_handler() -> Option<Reference> {
    ROUTED.with_borrow(|routed| routed.matched.as_ref()?.handler.clone())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_route_argument() -> Words {
    let argument = ROUTED.with_borrow(|routed| routed.matched.as_ref().map(|matched| matched.argument.clone()));

    Words::new(argument.unwrap_or(Mixed::Null))
}
