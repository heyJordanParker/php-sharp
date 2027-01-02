//! PHP's own classes and functions that a program can ask for by a name. The names of a native program hold each of them.
//! A module holds those whose name stands in a text of its program: the compiler writes [`declare`]'s body, which calls
//! `sharp_declare_class_` and the name of each such class, and [`sharp_declare_row`] for each such function.

use std::cell::RefCell;

use crate::library;
use crate::library::Row;
use crate::names;

unsafe extern "C" {
    safe fn sharp_declare_named();
}

thread_local! {
    static ROWS: RefCell<Vec<&'static Row>> = const { RefCell::new(Vec::new()) };
}

/// Declares what the program names.
pub(crate) fn declare() {
    sharp_declare_named();
}

/// The functions of PHP's that the program names.
pub(crate) fn rows() -> Vec<&'static Row> {
    names::declare_library();

    ROWS.with_borrow(Vec::clone)
}

/// Declares a function of PHP's by its name, where a module answers it.
#[unsafe(no_mangle)]
extern "C" fn sharp_declare_row(row: Option<&'static Row>) {
    if let Some(row) = row {
        library::declare(row);
        ROWS.with_borrow_mut(|rows| rows.push(row));
    }
}

macro_rules! classes {
    ($($declares:path: $($class:ident)*;)*) => { $($(
        #[unsafe(no_mangle)]
        extern "C" fn $class() {
            names::declare_classes($declares);
        }
    )*)* };
}

// Each class brings those its methods give, and the others that stand beside it.
classes! {
    names::declare_dates:
        sharp_declare_class_datetime sharp_declare_class_datetimeimmutable sharp_declare_class_datetimezone sharp_declare_class_dateinterval;
    names::declare_reflection:
        sharp_declare_class_reflectionattribute sharp_declare_class_reflectionclass sharp_declare_class_reflectionobject
        sharp_declare_class_reflectionfunction sharp_declare_class_reflectionproperty sharp_declare_class_reflectionmethod;
    names::declare_collections:
        sharp_declare_class_arrayobject sharp_declare_class_arrayiterator sharp_declare_class_recursivearrayiterator
        sharp_declare_class_spldoublylinkedlist sharp_declare_class_splstack sharp_declare_class_splqueue sharp_declare_class_splobjectstorage
        sharp_declare_class_splfixedarray sharp_declare_class_splminheap sharp_declare_class_splmaxheap sharp_declare_class_splpriorityqueue
        sharp_declare_class_iteratoriterator sharp_declare_class_callbackfilteriterator sharp_declare_class_limititerator
        sharp_declare_class_infiniteiterator sharp_declare_class_norewinditerator sharp_declare_class_emptyiterator
        sharp_declare_class_recursivecallbackfilteriterator sharp_declare_class_appenditerator sharp_declare_class_cachingiterator
        sharp_declare_class_recursiveiteratoriterator;
    names::declare_folders:
        sharp_declare_class_splfileinfo sharp_declare_class_directoryiterator sharp_declare_class_filesystemiterator
        sharp_declare_class_recursivedirectoryiterator;
    names::declare_documents:
        sharp_declare_class_domdocument sharp_declare_class_domelement sharp_declare_class_domtext sharp_declare_class_domnodelist;
    names::declare_weak:
        sharp_declare_class_weakmap sharp_declare_class_weakreference sharp_declare_class_sensitiveparametervalue sharp_declare_class_hashcontext;
}
