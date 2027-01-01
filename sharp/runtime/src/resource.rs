//! PHP's resources. One holds a stream or a process until it is closed, and keeps its number after.

use std::any::Any;
use std::cell::Cell;
use std::cell::RefCell;

use crate::child::Process;
use crate::context::Context;
use crate::mixed::Mixed;
use crate::stream;
use crate::stream::Stream;
use crate::value::Body;
use crate::value::Reference;

thread_local! {
    /// The number of the next resource. PHP's command line has given 1 to 4 away before a script runs.
    static NEXT: Cell<i64> = const { Cell::new(5) };
}

/// A `resource`, one pointer to a counted stream or process.
#[derive(Debug, Clone)]
pub struct Resource(Reference);

struct Held {
    id: i64,
    holding: RefCell<Option<Holding>>,
}

enum Holding {
    Stream(Stream),
    /// The program, and the pipes `proc_close` closes before it waits.
    Process(Process, Vec<Resource>),
    Context(Context),
    /// What the library's own code keeps for as long as a value holds it, which no program sees.
    Kept(Box<dyn Any + Send>),
}

impl Body for Held {}

impl Resource {
    #[must_use]
    pub fn new(stream: Stream) -> Self {
        Self::holding(Holding::Stream(stream))
    }

    /// The resource `proc_open` gives.
    #[must_use]
    pub fn process(process: Process, pipes: Vec<Self>) -> Self {
        Self::holding(Holding::Process(process, pipes))
    }

    /// The resource `stream_context_create` gives.
    #[must_use]
    pub fn context(context: Context) -> Self {
        Self::holding(Holding::Context(context))
    }

    /// The value that keeps `kept`, with no number of a program's resources.
    pub(crate) fn keeping(kept: Box<dyn Any + Send>) -> Self {
        Self(Reference::new(Held { id: 0, holding: RefCell::new(Some(Holding::Kept(kept))) }))
    }

    /// Runs `used` on what the value keeps, and gives `None` where it keeps no `T`.
    pub(crate) fn with_kept<T, R>(&self, used: impl FnOnce(&T) -> R) -> Option<R>
    where
        T: 'static,
    {
        match self.held().holding.borrow().as_ref() {
            Some(Holding::Kept(kept)) => kept.downcast_ref().map(used),
            _ => None,
        }
    }

    /// Runs `used` on the context, and gives `None` where it holds none.
    pub fn with_context<R>(&self, used: impl FnOnce(&mut Context) -> R) -> Option<R> {
        match self.held().holding.borrow_mut().as_mut() {
            Some(Holding::Context(context)) => Some(used(context)),
            _ => None,
        }
    }

    fn holding(holding: Holding) -> Self {
        let id = NEXT.replace(NEXT.get() + 1);

        Self(Reference::new(Held { id, holding: RefCell::new(Some(holding)) }))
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
                let mode: &[u8] = if at == 0 { b"rb" } else { b"wb" };
                let stream = stream::fopen(path, mode, &mut |_| {})?;
                let holding = RefCell::new(Some(Holding::Stream(stream)));
                *place = Some(Self(Reference::new(Held { id, holding })));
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
        self.held().holding.borrow().is_some()
    }

    /// PHP's `get_resource_type` of it.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match *self.held().holding.borrow() {
            Some(Holding::Stream(_)) => "stream",
            Some(Holding::Process(..)) => "process",
            Some(Holding::Context(_)) => "stream-context",
            Some(Holding::Kept(_)) | None => "Unknown",
        }
    }

    /// Runs `used` on the stream, and gives `None` once it is closed, or where it holds none.
    pub fn with<R>(&self, used: impl FnOnce(&mut Stream) -> R) -> Option<R> {
        match self.held().holding.borrow_mut().as_mut() {
            Some(Holding::Stream(stream)) => Some(used(stream)),
            _ => None,
        }
    }

    /// Runs `used` on the process, and gives `None` once it is closed, or where it holds none.
    pub fn with_process<R>(&self, used: impl FnOnce(&mut Process) -> R) -> Option<R> {
        match self.held().holding.borrow_mut().as_mut() {
            Some(Holding::Process(process, _)) => Some(used(process)),
            _ => None,
        }
    }

    /// PHP's `proc_close`: closes the pipes, waits for the program, and gives its exit code.
    #[must_use]
    pub fn close_process(&self) -> Option<i64> {
        let mut holding = self.held().holding.borrow_mut();
        if !matches!(*holding, Some(Holding::Process(..))) {
            return None;
        }
        let Some(Holding::Process(process, pipes)) = holding.take() else {
            return None;
        };
        for pipe in pipes {
            pipe.close();
        }

        Some(process.proc_close())
    }

    /// PHP's `fclose`: whether the stream was open.
    #[expect(clippy::must_use_candidate, reason = "a program closes a stream without asking whether it was open")]
    pub fn close(&self) -> bool {
        self.held().holding.take().is_some()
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
