//! The `Closure` of a function or a method named by `(...)`, whose `__invoke` calls it with what it is given.

use std::ffi::c_void;
use std::sync::Once;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::names::Visibility;
use sharp_runtime::names::Words;
use sharp_runtime::value::Kept;
use sharp_runtime::value::Reference;
use sharp_runtime::value::Text;

use crate::eval::ended;
use crate::eval::guarded;
use crate::eval::taken;

/// What the table of names knows such a closure's class by.
fn declared() -> u32 {
    static DECLARE: Once = Once::new();
    static DECLARED: AtomicU32 = AtomicU32::new(0);
    DECLARE.call_once(|| {
        let name = b"Closure@callable";
        let declared = names::declare_interpreted(name, b"", &[b"Closure".to_vec()]);
        DECLARED.store(declared, Ordering::Release);
        names::declare_method(name, b"__invoke", run, std::ptr::null(), Visibility::Public, name, true);
    });

    DECLARED.load(Ordering::Acquire)
}

/// What a closure of a name calls.
struct Named(Mixed, Mixed);

impl Kept for Named {
    fn values(&mut self, seen: &mut dyn FnMut(&mut Mixed)) {
        seen(&mut self.0);
        seen(&mut self.1);
    }

    fn closes(&self) -> bool {
        false
    }

    fn close(&mut self) {}
}

/// The closure of what `named` names: a function, a `Class::method` or a callable value, or an object and a method. A
/// closure is its own. A function no code declares throws PHP's `Error`. The call is one of code of the class `from`,
/// or of no class.
pub(crate) fn made(named: Vec<Mixed>, from: &[u8]) -> Mixed {
    let callable = match <[Mixed; 2]>::try_from(named) {
        Ok([object, method]) => Mixed::Array(Array::list([object, method])),
        Err(mut named) => match named.pop().unwrap_or(Mixed::Null) {
            closure @ Mixed::Object(_) if names::is_a(&closure, b"Closure") => return closure,
            Mixed::String(name) if !name.windows(2).any(|pair| pair == b"::") => match function(&name) {
                Some(found) => found,
                None => return Mixed::Null,
            },
            other => other,
        },
    };

    Mixed::Object(Reference::keeping(declared(), Box::new(Named(callable, Mixed::String(Text::new(from.to_vec()))))))
}

/// The name of the function, which in a namespace may be the global one of the same name.
fn function(name: &[u8]) -> Option<Mixed> {
    let global = name.rsplit(|byte| *byte == b'\\').next().unwrap_or(name);
    let found = [name, global].into_iter().find(|name| names::has_function(name));
    let Some(found) = found else {
        let message = format!("Call to undefined function {}()", String::from_utf8_lossy(name));
        assert!(names::raise(b"Error", &message), "{message}");
        return None;
    };

    Some(Mixed::String(Text::new(found.to_vec())))
}

unsafe extern "C" fn run(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the caller gives `count` values, and one holder of each.
    let mut arguments = unsafe { taken(arguments, count) }.into_iter();
    let object = arguments.next();
    let returned = guarded(|| {
        let Some(Mixed::Object(object)) = object else {
            return Err("A call of a closure with no object".into());
        };
        let mut held = Vec::with_capacity(2);
        if let Some(kept) = object.kept()
            && let Some(mut named) = kept.take()
        {
            named.values(&mut |value| held.push(value.clone()));
            kept.set(Some(named));
        }
        let [callable, Mixed::String(from)] = held.as_slice() else {
            return Err("A closure that names nothing".into());
        };

        Ok(Words::new(names::call_from(callable, arguments.collect(), from, from).unwrap_or(Mixed::Null)))
    });

    ended(returned)
}
