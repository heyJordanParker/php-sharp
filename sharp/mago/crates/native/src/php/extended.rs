//! The classes a program writes when one of its own extends a built-in class that sharp/runtime writes: PHP code that
//! keeps the built-in object and passes each call on to it.

use mago_syntax::cst::Access;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Variable;

use super::Body;
use super::Declared;
use super::Front;
use super::boxed;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

const ARRAY_OBJECT: &[u8] = include_bytes!("extended/array_object.php");
const OBJECT_STORAGE: &[u8] = include_bytes!("extended/object_storage.php");
const LISTS: &[u8] = include_bytes!("extended/lists.php");
const FILTER: &[u8] = include_bytes!("extended/filter.php");
const ARRAY_ITERATOR: &[u8] = include_bytes!("extended/array_iterator.php");
const FIXED_ARRAY: &[u8] = include_bytes!("extended/fixed_array.php");
const HEAPS: &[u8] = include_bytes!("extended/heap.php");
const PRIORITY_QUEUE: &[u8] = include_bytes!("extended/priority_queue.php");
const DATE_TIME: &[u8] = include_bytes!("extended/date_time.php");
const DATE_ZONE: &[u8] = include_bytes!("extended/date_zone.php");
const DATE_INTERVAL: &[u8] = include_bytes!("extended/date_interval.php");
const DATE_PERIOD: &[u8] = include_bytes!("extended/date_period.php");
const FILE_INFO: &[u8] = include_bytes!("extended/file_info.php");
const FILE_OBJECT: &[u8] = include_bytes!("extended/file_object.php");
const MULTIPLE_ITERATOR: &[u8] = include_bytes!("extended/multiple_iterator.php");
const PROPERTY_HOOK_TYPE: &[u8] = include_bytes!("extended/property_hook_type.php");
const RANDOMIZER: &[u8] = include_bytes!("extended/randomizer.php");
const REFLECTION: &[u8] = include_bytes!("extended/reflection.php");
const REGEX_ITERATOR: &[u8] = include_bytes!("extended/regex_iterator.php");
const ROUNDING_MODE: &[u8] = include_bytes!("extended/rounding_mode.php");

/// The traits that write PHP's methods of an enum, where the program has one.
const CASES: &[u8] = include_bytes!("extended/cases.php");
const CASES_OF: &[u8] = b"SharpCases";
const BACKED_CASES: &[u8] = b"SharpBackedCases";

type Names = &'static [&'static [u8]];

/// The classes that are PHP code whole, by the last part of each name, and the files that write them. A file comes
/// where a word of the program is one of its names.
const WHOLE: [(Names, &[&[u8]]); 8] = [
    (&[b"DatePeriod"], &[DATE_PERIOD]),
    (&[b"SplFileObject", b"SplTempFileObject"], &[FILE_INFO, FILE_OBJECT]),
    (&[b"MultipleIterator"], &[MULTIPLE_ITERATOR]),
    (&[b"PropertyHookType"], &[PROPERTY_HOOK_TYPE]),
    (&[b"Randomizer", b"IntervalBoundary"], &[RANDOMIZER]),
    (&[b"Reflection"], &[REFLECTION]),
    (&[b"RegexIterator"], &[REGEX_ITERATOR]),
    (&[b"RoundingMode"], &[ROUNDING_MODE]),
];

/// The full name of each class those files write.
const WHOLLY: [&[u8]; 13] = [
    b"DatePeriod",
    b"SharpDatePeriodIterator",
    b"SplFileObject",
    b"SplTempFileObject",
    b"MultipleIterator",
    b"PropertyHookType",
    b"Random\\IntervalBoundary",
    b"Random\\Engine",
    b"Random\\Engine\\Secure",
    b"Random\\Randomizer",
    b"Reflection",
    b"RegexIterator",
    b"RoundingMode",
];

/// The name of each class written, in the order `WRITTEN` names the built-ins.
const NAMED: [&[u8]; 18] = [
    b"SharpArrayObject",
    b"SharpSplObjectStorage",
    b"SharpSplDoublyLinkedList",
    b"SharpSplStack",
    b"SharpSplQueue",
    b"SharpFilterIterator",
    b"SharpSplHeap",
    b"SharpSplMinHeap",
    b"SharpSplMaxHeap",
    b"SharpSplPriorityQueue",
    b"SharpArrayIterator",
    b"SharpRecursiveArrayIterator",
    b"SharpSplFixedArray",
    b"SharpDateTime",
    b"SharpDateTimeImmutable",
    b"SharpDateTimeZone",
    b"SharpDateInterval",
    b"SharpSplFileInfo",
];

const WRITTEN: [(&[&[u8]], &[u8]); 12] = [
    (&[b"ArrayObject"], ARRAY_OBJECT),
    (&[b"SplObjectStorage"], OBJECT_STORAGE),
    (&[b"SplDoublyLinkedList", b"SplStack", b"SplQueue"], LISTS),
    (&[b"FilterIterator"], FILTER),
    (&[b"SplHeap", b"SplMinHeap", b"SplMaxHeap"], HEAPS),
    (&[b"SplPriorityQueue"], PRIORITY_QUEUE),
    (&[b"ArrayIterator", b"RecursiveArrayIterator"], ARRAY_ITERATOR),
    (&[b"SplFixedArray"], FIXED_ARRAY),
    (&[b"DateTime", b"DateTimeImmutable"], DATE_TIME),
    (&[b"DateTimeZone"], DATE_ZONE),
    (&[b"DateInterval"], DATE_INTERVAL),
    (&[b"SplFileInfo"], FILE_INFO),
];

fn is(name: &[u8], wanted: &[u8]) -> bool {
    name.strip_prefix(b"\\").unwrap_or(name).eq_ignore_ascii_case(wanted)
}

/// The file of each built-in class that one of these classes extends, and of each that is PHP code whole, where one of
/// the program's files names it.
pub(super) fn sources(classes: &[Declared<'_>], written: &[(&str, &[u8])]) -> Vec<&'static [u8]> {
    let extended = |names: &[&[u8]]| {
        names.iter().any(|name| classes.iter().any(|class| class.parent.is_some_and(|parent| is(parent, name))))
    };
    let mut named = [false; WHOLE.len()];
    for (_, source) in written {
        for word in source.split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_') {
            let wanted = |names: &[&[u8]]| names.iter().any(|name| word.eq_ignore_ascii_case(name));
            if let Some(at) = WHOLE.iter().position(|(names, _)| wanted(names)) {
                named[at] = true;
            }
        }
    }
    let enums = classes.iter().any(|class| class.enumeration.is_some()) || named.iter().any(|named| *named);
    let extended = WRITTEN.iter().filter(|(names, _)| extended(names)).map(|(_, source)| *source);
    let extended = extended.chain(enums.then_some(CASES));
    let whole = WHOLE.iter().zip(named).filter(|(_, named)| *named).flat_map(|((_, sources), _)| *sources);
    let mut files: Vec<&'static [u8]> = Vec::new();
    for source in extended.chain(whole.copied()) {
        if !files.contains(&source) {
            files.push(source);
        }
    }

    files
}

/// Has each enum use the trait that writes PHP's methods of it.
pub(super) fn give_cases(classes: &mut [Declared<'_>]) {
    for class in classes {
        let Some(node) = class.enumeration else {
            continue;
        };
        class.traits.push(if node.backing_type_hint.is_some() { BACKED_CASES } else { CASES_OF });
    }
}

/// Whether the trait is one of those, which no program names.
pub(super) fn gives_cases(name: &[u8]) -> bool {
    [CASES_OF, BACKED_CASES].contains(&super::guarded::shown(name))
}

/// Has each class that extends a built-in class extend the one written in its place, which is named `Sharp` before
/// the built-in's name, so the built-in keeps its own.
pub(super) fn adopt(classes: &mut [Declared<'_>]) {
    for class in classes {
        let Some(parent) = class.parent else {
            continue;
        };
        let written = WRITTEN.iter().flat_map(|(names, _)| names.iter());
        if let Some((_, named)) = written.zip(NAMED).find(|(name, _)| is(parent, name)) {
            class.parent = Some(named);
        }
    }
}

/// The built-in's name, where the class is the one written in its place.
pub(super) fn built_in_of(class: &[u8]) -> Option<&'static [u8]> {
    let written = WRITTEN.iter().flat_map(|(names, _)| names.iter().copied());

    written.zip(NAMED).find(|(_, named)| class == *named).map(|(name, _)| name)
}

/// Whether the class is a built-in that is PHP code whole.
pub(super) fn is_whole(class: &[u8]) -> bool {
    WHOLLY.contains(&class)
}

/// Whether the class is PHP code that stands for a built-in class, which a text declares where no program compiled it.
pub(super) fn stands_for_built_in(class: &[u8]) -> bool {
    built_in_of(class).is_some() || is_whole(class)
}

impl Front<'_> {
    /// `sharp_write_property($object, $name, $value, $class)`, which a class written for a built-in one restores a
    /// private property of a class below it with: a write as code of that class makes it.
    pub(super) fn private_written(
        &mut self,
        body: &mut Body,
        arguments: &[&Expression<'_>; 4],
    ) -> Result<(mir::Expression, mir::Type), Unsupported> {
        let [object, name, value, class] = *arguments;
        let object = self.value_of(body, object, Type::Mixed)?;
        let name = self.cast(body, name, Type::Text)?.0;
        let value = self.value_of(body, value, Type::Mixed)?;
        let mut passed = vec![object, name, value];
        // A text's writes name no class.
        let symbol = if self.script {
            "sharp_property_set"
        } else {
            self.raises = true;
            passed.push(self.cast(body, class, Type::Text)?.0);

            "sharp_property_write"
        };

        Ok((mir::Expression::Runtime(symbol, Type::Mixed, passed), Type::Mixed))
    }

    /// Whether the expression is a variable or a property that holds an object, or a call, whose array no write reaches.
    pub(super) fn gives_object(&mut self, body: &mut Body, held: &Expression<'_>) -> Result<bool, Unsupported> {
        Ok(match held {
            Expression::Variable(Variable::Direct(variable)) => {
                let local = body.names.get(variable.name).and_then(|local| body.locals.get(local.0));

                local == Some(&Type::Object)
            }
            Expression::Access(Access::Property(access)) if self.found_by_name(body, access) => false,
            Expression::Access(access @ (Access::Property(_) | Access::StaticProperty(_))) => {
                self.property(body, access)?.3.kind.0 == Type::Object
            }
            Expression::Call(_) => true,
            _ => false,
        })
    }

    /// `$object[$key] = $value` and `$object[] = $value` on what holds an object, whose `offsetSet` takes them, or none
    /// for any other target.
    pub(super) fn object_written(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        value: &mir::Expression,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let (array, index) = match target {
            Expression::ArrayAccess(access) => (access.array, Some(access.index)),
            Expression::ArrayAppend(append) => (append.array, None),
            _ => return Ok(None),
        };
        if !self.asks_entries() || !self.gives_object(body, array)? {
            return Ok(None);
        }
        let (object, kind) = self.value(body, array)?;
        let key = match index {
            Some(index) => self.value_of(body, index, Type::Mixed)?,
            None => mir::Expression::Null(Type::Mixed),
        };
        self.offsets(&[b"offsetset"]);
        let passed = vec![boxed(kind, object), key, value.clone()];
        let written = mir::Expression::Runtime("sharp_object_offset_set", Type::Mixed, passed);

        Ok(Some(mir::Statement::Evaluate(written)))
    }

    /// Whether a `foreach` runs over an object whose class is PHP's `Iterator` or `IteratorAggregate`.
    pub(super) fn iterated(&mut self, body: &Body, object: &mir::Expression) -> bool {
        self.asks_entries()
            && self.class_of(body, object).is_some_and(|class| {
                let above = self.above(class);

                above.iter().any(|name| {
                    name.eq_ignore_ascii_case(b"Iterator") || name.eq_ignore_ascii_case(b"IteratorAggregate")
                })
            })
    }

    /// What the loop walks in place of the object.
    pub(super) fn iterator_of(&mut self, object: mir::Expression) -> mir::Expression {
        let methods: [&[u8]; 6] = [b"getiterator", b"rewind", b"valid", b"current", b"key", b"next"];
        self.named.extend(methods.iter().map(|method| method.to_vec()));
        self.raises = true;

        mir::Expression::Runtime("sharp_iterator", Type::Mixed, vec![object])
    }
}
