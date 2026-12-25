//! PHP's resources. One holds a stream until it is closed, and keeps its number after.

use std::cell::Cell;
use std::cell::RefCell;

use crate::mixed::Mixed;
use crate::stream;
use crate::stream::Stream;
use crate::value::Body;
use crate::value::Reference;

thread_local! {
    /// The number of the next resource. PHP's command line has given 1 to 4 away before a script runs.
    static NEXT: Cell<i64> = const { Cell::new(5) };
}

/// A `resource`, one pointer to a counted stream.
#[derive(Debug, Clone)]
pub struct Resource(Reference);

struct Held {
    id: i64,
    stream: RefCell<Option<Stream>>,
}

impl Body for Held {}

impl Resource {
    #[must_use]
    pub fn new(stream: Stream) -> Self {
        let id = NEXT.replace(NEXT.get() + 1);

        Self(Reference::new(Held { id, stream: RefCell::new(Some(stream)) }))
    }

    /// PHP's `STDIN`, `STDOUT` or `STDERR`, the resource 1, 2 or 3: one resource a program, which stays closed once it is
    /// closed. None where the program was started with no such stream.
    #[must_use]
    pub fn standard(id: i64) -> Option<Self> {
        thread_local! {
            static HELD: RefCell<[Option<Resource>; 3]> = const { RefCell::new([None, None, None]) };
        }
        let at = usize::try_from(id - 1).ok()?;
        let path: &[u8] = [b"php://stdin".as_slice(), b"php://stdout", b"php://stderr"].get(at)?;

        HELD.with_borrow_mut(|held| {
            let place = held.get_mut(at)?;
            if place.is_none() {
                let stream = stream::fopen(path, b"r+", &mut |_| {})?;
                *place = Some(Self(Reference::new(Held { id, stream: RefCell::new(Some(stream)) })));
            }

            place.clone()
        })
    }

    fn held(&self) -> &Held {
        // SAFETY: a `Resource` refers to an object whose body is `Held`.
        unsafe { self.0.body() }
    }

    /// PHP's `(int)` of it.
    #[must_use]
    pub fn id(&self) -> i64 {
        self.held().id
    }

    /// PHP's `(string)` of it.
    #[must_use]
    pub fn text(&self) -> Vec<u8> {
        format!("Resource id #{}", self.id()).into_bytes()
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.held().stream.borrow().is_some()
    }

    /// Runs `used` on the stream, and gives `None` once it is closed.
    pub fn with<R>(&self, used: impl FnOnce(&mut Stream) -> R) -> Option<R> {
        self.held().stream.borrow_mut().as_mut().map(used)
    }

    /// PHP's `fclose`: whether the stream was open.
    #[expect(clippy::must_use_candidate, reason = "a program closes a stream without asking whether it was open")]
    pub fn close(&self) -> bool {
        self.held().stream.take().is_some()
    }

    /// Whether both are holders of one resource.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.0.same(&other.0)
    }
}

/// PHP's `is_resource`, which a closed resource is not.
#[must_use]
pub fn is_resource(value: &Mixed) -> bool {
    matches!(value, Mixed::Resource(resource) if resource.is_open())
}
