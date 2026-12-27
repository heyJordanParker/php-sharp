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
            closure @ Mixed::Object(_) => return closure,
            Mixed::String(name) if !name.windows(2).any(|pair| pair == b"::") => match function(&name) {
                Some(found) => found,
                None => return Mixed::Null,
            },
            other => other,
        },
    };

    Mixed::Object(Reference::keeping(declared(), Box::new(Named(callable, Mixed::String(Text::new(from.to_vec()))))))
}

/// PHP's `Closure::fromCallable` of the value, asked by code of the class `from`, where `static` means `called`. A value
/// that code can't call throws PHP's `TypeError`.
pub(crate) fn from_callable(value: Mixed, from: &[u8], called: &[u8]) -> Mixed {
    names::deprecate_callable(&value);
    if let Some(why) = names::refused_callable(&value, from, called) {
        let message = format!("Failed to create closure from callable: {why}");
        assert!(names::raise(b"TypeError", &message), "{message}");

        return Mixed::Null;
    }
    // What `self`, `static` and `parent` name is bound now, not where the closure is called.
    let bound = |name: &[u8]| {
        let (word, rest) = name.split_at(name.windows(2).position(|pair| pair == b"::").unwrap_or(name.len()));
        let class = match word.to_ascii_lowercase().as_slice() {
            b"self" => from.to_vec(),
            b"static" => called.to_vec(),
            b"parent" => names::parent_of(from),
            _ => word.to_vec(),
        };

        Mixed::String(Text::new([class.as_slice(), rest].concat()))
    };
    let named = match &value {
        Mixed::Object(_) if names::class_of(&value, b"Closure").starts_with(b"Closure") => return value,
        Mixed::Object(_) => vec![value.clone(), Mixed::String(Text::new(b"__invoke".to_vec()))],
        Mixed::String(name) if name.windows(2).any(|pair| pair == b"::") => vec![bound(name)],
        _ => vec![value.clone()],
    };

    made(named, from)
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
