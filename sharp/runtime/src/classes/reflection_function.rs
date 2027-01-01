//! ext/reflection's `ReflectionFunction`, and what it shares with `ReflectionMethod`: a routine, which is how its file
//! declares a function, a method or a closure, or how the table of names holds one no file of the program does.

use std::ffi::c_void;
use std::sync::Arc;

use super::described;
use super::described::Called;
use super::described::Declaration;
use super::described::PUBLIC;
use super::described::Parameter;
use super::described::STATIC;
use super::reflection::answers;
use super::reflection::flag;
use super::reflection::number;
use super::reflection::parts;
use super::reflection::passed;
use super::reflection::refuse;
use super::reflection::taken;
use super::reflection::text;
use super::reflection::text_or_false;
use super::reflection_attribute;
use super::reflection_class;
use super::reflection_method;
use super::reflection_parameter;
use super::reflection_type;
use crate::library;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

/// What a mirror of a function, a method or a closure describes.
#[derive(Clone)]
pub(super) struct Routine {
    pub(super) name: Vec<u8>,
    /// The class that declares the method, and nothing for a function.
    pub(super) class: Vec<u8>,
    pub(super) modifiers: i64,
    /// Where a file of the program declares it, and its place there.
    pub(super) declared: Option<(Arc<Declaration>, usize)>,
    /// The closure it was made of.
    pub(super) closure: Option<Mixed>,
    /// Its parameters, where no file says them.
    signed: Arc<[Parameter]>,
}

static TABLE: Table = Table::built_in::<Routine>();
static ABSTRACT_TABLE: Table = Table::built_in::<Routine>();

/// What `ReflectionFunction` and `ReflectionMethod` extend, which has no objects of its own.
pub(crate) static ABSTRACT_CLASS: BuiltIn = BuiltIn {
    name: b"ReflectionFunctionAbstract",
    table: &ABSTRACT_TABLE,
    make: construct,
    methods: SHARED_METHODS,
    statics: &[],
};

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionFunction", table: &TABLE, make: construct, methods: METHODS, statics: &[] };

impl Routine {
    /// The routine the declaration holds at the place.
    pub(super) fn declared(declaration: Arc<Declaration>, at: usize) -> Option<Self> {
        let called = declaration.called.get(at)?;
        let (name, modifiers) = (called.name.clone(), called.modifiers);
        let class = if declaration.kind == b'f' { Vec::new() } else { declaration.name.clone() };

        Some(Self { name, class, modifiers, declared: Some((declaration, at)), closure: None, signed: Arc::from([]) })
    }

    /// The routine no file declares, whose parameters its signature names.
    pub(super) fn signed(name: Vec<u8>, class: Vec<u8>, modifiers: i64, signature: Option<Vec<u8>>) -> Self {
        let lines = signature.iter().flat_map(|signature| signature.split(|byte| *byte == b'\n').skip(1));
        let parameters = lines.map(|line| {
            let fields: Vec<&[u8]> = line.split(|byte| *byte == b'\t').collect();
            let written = fields[0];
            let (variadic, referenced) = (written.starts_with(b"..."), written.starts_with(b"&"));
            let name = written.strip_prefix(b"...").or_else(|| written.strip_prefix(b"&")).unwrap_or(written);
            let optional = fields.last().is_some_and(|last| *last == b"1");
            let marks = [(b'o', optional || variadic), (b'r', referenced), (b'v', variadic)];

            Parameter {
                name: name.strip_prefix(b"$").unwrap_or(name).to_vec(),
                kind: fields.get(1).filter(|_| fields.len() > 2).map_or_else(Vec::new, |kind| kind.to_vec()),
                marks: marks.iter().filter(|(_, holds)| *holds).map(|(mark, _)| *mark).collect(),
                value: Vec::new(),
                attributes: Arc::from([]),
            }
        });

        Self { name, class, modifiers, declared: None, closure: None, signed: parameters.collect() }
    }

    pub(super) fn called(&self) -> Option<&Called> {
        self.declared.as_ref().and_then(|(declaration, at)| declaration.called.get(*at))
    }

    pub(super) fn parameters(&self) -> &[Parameter] {
        self.called().map_or(&self.signed, |called| &called.parameters)
    }

    /// The class the routine's code is in, where it is in one.
    pub(super) fn scope(&self) -> Option<Vec<u8>> {
        if !self.class.is_empty() {
            return Some(self.class.clone());
        }
        let (declaration, _) = self.declared.as_ref()?;

        (!declaration.parent.is_empty()).then(|| declaration.parent.clone())
    }

    /// The place its attributes are declared by.
    fn place(&self) -> (&[u8], &[u8], &[u8], i64) {
        (&self.class, if self.class.is_empty() { b"function" } else { b"method" }, &self.name, 0)
    }

    /// The part of the name after its namespace, and the namespace. A closure's name holds its place, and no namespace.
    fn named(&self) -> (&[u8], &[u8]) {
        if self.name.starts_with(b"{") { (&self.name, b"") } else { parts(&self.name) }
    }
}

/// The object that describes the function.
pub(super) fn mirror(routine: Routine) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, routine))
}

/// The `name` of the object, where it is a function or a method, and a method's `class`.
pub(super) fn named(object: &Reference) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    if let Some(held) = object.held_by::<Routine>(&TABLE) {
        return Some((held.name.clone(), None));
    }
    let held = object.held_by::<Routine>(reflection_method::table())?;

    Some((held.name.clone(), Some(held.class.clone())))
}

/// The routine the value names or is, where it is a function's name or a closure.
pub(super) fn find(value: &Mixed) -> Option<Routine> {
    let Mixed::Object(_) = value else {
        let written = text_of(value, &mut |_| {}).to_vec();
        let written = written.strip_prefix(b"\\").unwrap_or(&written);
        if let Some(declaration) = described::function(written) {
            let mut routine = Routine::declared(Arc::clone(&declaration), 0)?;
            routine.name = declaration.name.strip_suffix(b"()").unwrap_or(&declaration.name).to_vec();

            return Some(routine);
        }
        let signature = names::signature(b"", written).or_else(|| library::signature(written))?;
        let name = signature.split(|byte| *byte == b'\n').next().unwrap_or(written).to_vec();

        return Some(Routine::signed(name, Vec::new(), PUBLIC, Some(signature)));
    };
    let closure = Some(value.clone());
    let (class, method) = names::named_by(value)?;
    if class.is_empty() {
        return Some(Routine { closure, ..find(&Mixed::text(&method))? });
    }
    if let Some(routine) = described::of(&class).filter(|held| held.kind == b'f') {
        return Some(Routine { closure, ..Routine::declared(routine, 0)? });
    }
    let found = reflection_method::find(&class, &method)?;
    // An interpreted closure's class has no name to show.
    let name = if method == b"__invoke" { b"{closure}".to_vec() } else { found.name.clone() };

    Some(Routine { name, closure, ..found })
}

/// The routine of the mirror, and the values the call passes after it.
pub(super) fn method(words: &[Words], answer: impl FnOnce(&Routine, Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let object = values.next();
    let Some(Mixed::Object(object)) = &object else {
        panic!("a method of a reflected function runs on its object");
    };
    let held = object.held_by::<Routine>(&TABLE);
    let Some(held) = held.or_else(|| object.held_by::<Routine>(reflection_method::table())) else {
        panic!("a method of a reflected function runs on its object");
    };

    answer(held, values.collect())
}

fn run(held: &Routine, arguments: Vec<Mixed>) -> Words {
    Words::new(match &held.closure {
        Some(closure) => names::call_value(closure, arguments).unwrap_or(Mixed::Null),
        None => names::invoke_function(&held.name, arguments),
    })
}

/// The entries of the array a call passes, each under its key.
pub(super) fn listed(value: Option<Mixed>) -> Array {
    match value {
        Some(Mixed::Array(listed)) => listed,
        _ => Array::new(),
    }
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let value = taken(unsafe { passed(arguments, count) }).into_iter().next().unwrap_or(Mixed::Null);
    let Some(routine) = find(&value) else {
        let name = match &value {
            Mixed::Object(_) => "{closure}".to_owned(),
            name => {
                let name = text_of(name, &mut |_| {});

                String::from_utf8_lossy(name.strip_prefix(b"\\").unwrap_or(&name)).into_owned()
            }
        };

        return refuse(&format!("Function {name}() does not exist"), 0);
    };

    Words::new(mirror(routine))
}

fn marked(held: &Routine, mark: u8) -> bool {
    held.called().is_some_and(|called| called.marks.contains(&mark))
}

fn count(number_of: usize) -> Words {
    number(i64::try_from(number_of).unwrap_or(i64::MAX))
}

answers! { SHARED_METHODS:
    b"getName" get_name |held, _| text(&held.name);
    b"getShortName" get_short_name |held, _| text(held.named().0);
    b"getNamespaceName" get_namespace_name |held, _| text(held.named().1);
    b"inNamespace" in_namespace |held, _| flag(!held.named().1.is_empty());
    b"getNumberOfParameters" get_number_of_parameters |held, _| count(held.parameters().len());
    b"getNumberOfRequiredParameters" get_number_of_required_parameters |held, _| {
        let required = held.parameters().iter().rposition(|one| !one.marks.contains(&b'o'));

        count(required.map_or(0, |last| last + 1))
    };
    b"getParameters" get_parameters |held, _| {
        Words::new(Mixed::Array(Array::list(reflection_parameter::mirrors(held))))
    };
    b"getReturnType" get_return_type |held, _| {
        Words::new(reflection_type::mirror(held.called().map_or(&[], |called| &called.returns)))
    };
    b"hasReturnType" has_return_type |held, _| {
        flag(held.called().is_some_and(|called| !called.returns.is_empty()))
    };
    b"getTentativeReturnType" get_tentative_return_type |_, _| Words::new(Mixed::Null);
    b"hasTentativeReturnType" has_tentative_return_type |_, _| flag(false);
    b"returnsReference" returns_reference |held, _| flag(marked(held, b'r'));
    b"isVariadic" is_variadic |held, _| {
        flag(held.parameters().last().is_some_and(|last| last.marks.contains(&b'v')))
    };
    b"isGenerator" is_generator |held, _| flag(marked(held, b'g'));
    b"isClosure" is_closure |held, _| flag(held.closure.is_some());
    b"isStatic" is_static |held, _| flag(held.modifiers & STATIC > 0);
    b"isDeprecated" is_deprecated |held, _| {
        flag(held.called().is_some_and(|called| reflection_attribute::deprecates(&called.attributes)))
    };
    b"isInternal" is_internal |held, _| flag(held.declared.is_none());
    b"isUserDefined" is_user_defined |held, _| flag(held.declared.is_some());
    b"getDocComment" get_doc_comment |held, _| text_or_false(held.called().map_or(&[], |called| &called.doc));
    b"getFileName" get_file_name |held, _| {
        text_or_false(held.declared.as_ref().map_or(&[], |(declaration, _)| &declaration.file))
    };
    b"getStartLine" get_start_line |held, _| {
        held.called().map_or_else(|| flag(false), |called| number(called.lines.0))
    };
    b"getEndLine" get_end_line |held, _| {
        held.called().map_or_else(|| flag(false), |called| number(called.lines.1))
    };
    b"getClosureScopeClass" get_closure_scope_class |held, _| {
        let scope = held.closure.as_ref().and_then(|_| held.scope());

        Words::new(scope.map_or(Mixed::Null, reflection_class::mirror))
    };
    b"getAttributes" get_attributes |held, values| {
        reflection_attribute::listed(held.place(), held.called().map_or(&[], |called| &called.attributes), &values)
    };
}

answers! { METHODS:
    b"invoke" invoke |held, values| run(held, values);
    b"invokeArgs" invoke_args |held, values| {
        let arguments = listed(values.into_iter().next());
        let callee = held.closure.clone().unwrap_or_else(|| Mixed::text(&held.name));

        Words::new(names::call_value_with(&callee, &arguments).unwrap_or(Mixed::Null))
    };
    b"isDisabled" is_disabled |_, _| flag(false);
}
