//! The types a check reads: a method's parameters and return, each as a tree of numbered nodes that `TypeSymbol` of
//! the library takes its variant from, so no type falls to `any` for being a union, a literal, a tuple or a function.

use std::cell::RefCell;

use mago_codex::ttype::TType;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::mixed::TMixed;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::atomic::scalar::int::TInteger;
use mago_codex::ttype::atomic::scalar::string::TStringLiteral;
use mago_codex::ttype::union::TUnion;

/// The variants of `TypeSymbol`, in the order the library declares them.
pub(super) const NAMED: i64 = 0;
pub(super) const UNION: i64 = 1;
pub(super) const LITERAL: i64 = 2;
pub(super) const NULLABLE: i64 = 3;
pub(super) const TUPLE: i64 = 4;
pub(super) const FUNCTION: i64 = 5;
pub(super) const PHP_ARRAY: i64 = 6;
pub(super) const PRIMITIVE: i64 = 7;
pub(super) const NO_VALUE: i64 = 8;
pub(super) const ANY_VALUE: i64 = 9;

/// One type of the tree a check reads.
pub(super) struct Node {
    pub(super) kind: i64,
    /// The name of a named type, the text of a literal, or the name of a primitive.
    pub(super) text: String,
    /// The members of a union, the inner type of a nullable, the elements of a tuple, the parameters of a function, or
    /// the key and the value of a PHP array.
    pub(super) children: Vec<i64>,
    /// The type a function gives back, or -1.
    pub(super) returns: i64,
}

/// The type nodes a check has asked for, each numbered from 0 in the order it was made.
#[derive(Default)]
pub(super) struct Types {
    nodes: RefCell<Vec<Node>>,
}

impl Types {
    pub(super) fn node<T>(&self, handle: i64, read: impl FnOnce(&Node) -> T) -> Option<T> {
        let nodes = self.nodes.borrow();

        nodes.get(usize::try_from(handle).ok()?).map(read)
    }

    /// The node of `union`.
    pub(super) fn of(&self, union: &TUnion) -> i64 {
        let atoms = union.types.as_ref();
        if let [only] = atoms {
            return self.atomic(only);
        }
        if let [first, second] = atoms {
            let other = match (first, second) {
                (TAtomic::Null, other) | (other, TAtomic::Null) if !matches!(other, TAtomic::Null) => Some(other),
                _ => None,
            };
            if let Some(other) = other {
                let inner = self.atomic(other);

                return self.push(NULLABLE, String::new(), vec![inner], -1);
            }
        }
        let members = atoms.iter().map(|atom| self.atomic(atom)).collect();

        self.push(UNION, String::new(), members, -1)
    }

    fn push(&self, kind: i64, text: String, children: Vec<i64>, returns: i64) -> i64 {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(Node { kind, text, children, returns });

        nodes.len() as i64 - 1
    }

    fn primitive(&self, name: &str) -> i64 {
        self.push(PRIMITIVE, name.to_owned(), Vec::new(), -1)
    }

    fn atomic(&self, atomic: &TAtomic) -> i64 {
        match atomic {
            TAtomic::Scalar(scalar) => self.scalar(scalar, atomic),
            TAtomic::Object(TObject::Named(named)) => self.named(&named.name.as_str_lossy()),
            TAtomic::Object(TObject::Enum(case)) => self.named(&case.name.as_str_lossy()),
            TAtomic::Object(TObject::Any) => self.primitive("object"),
            TAtomic::Array(array) => self.array(array, atomic),
            TAtomic::Callable(TCallable::Signature(signature)) => {
                let parameters = signature
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get_type_signature().map_or_else(|| self.any(), |union| self.of(union)))
                    .collect();
                let returns = signature.get_return_type().map_or_else(|| self.any(), |union| self.of(union));

                self.push(FUNCTION, String::new(), parameters, returns)
            }
            TAtomic::Mixed(TMixed { .. }) | TAtomic::Error | TAtomic::Placeholder => self.any(),
            TAtomic::Never => self.push(NO_VALUE, String::new(), Vec::new(), -1),
            TAtomic::Null => self.primitive("null"),
            TAtomic::Void => self.primitive("void"),
            other => self.named(&other.get_id().as_str_lossy()),
        }
    }

    fn any(&self) -> i64 {
        self.push(ANY_VALUE, String::new(), Vec::new(), -1)
    }

    fn named(&self, name: &str) -> i64 {
        self.push(NAMED, name.replace('\\', "."), Vec::new(), -1)
    }

    fn scalar(&self, scalar: &TScalar, atomic: &TAtomic) -> i64 {
        match scalar {
            TScalar::Integer(TInteger::Literal(value)) => self.push(LITERAL, value.to_string(), Vec::new(), -1),
            TScalar::Integer(_) => self.primitive("int"),
            TScalar::Float(_) => self.primitive("float"),
            TScalar::Bool(bool) => match bool.value {
                Some(value) => self.push(LITERAL, value.to_string(), Vec::new(), -1),
                None => self.primitive("bool"),
            },
            TScalar::String(string) => match &string.literal {
                Some(TStringLiteral::Value(value)) => {
                    self.push(LITERAL, format!("\"{}\"", value.as_str_lossy()), Vec::new(), -1)
                }
                _ => self.primitive("string"),
            },
            _ => self.primitive(&atomic.get_id().as_str_lossy()),
        }
    }

    fn array(&self, array: &TArray, atomic: &TAtomic) -> i64 {
        match array {
            TArray::List(list) if list.tuple_names.is_some() => {
                let elements = list.known_elements.iter().flatten().map(|(_, (_, element))| self.of(element)).collect();

                self.push(TUPLE, String::new(), elements, -1)
            }
            TArray::List(list) => {
                let key = self.primitive("int");
                let value = self.of(&list.element_type);

                self.push(PHP_ARRAY, String::new(), vec![key, value], -1)
            }
            TArray::Keyed(keyed) => match &keyed.parameters {
                Some((key, value)) => {
                    let key = self.of(key);
                    let value = self.of(value);

                    self.push(PHP_ARRAY, String::new(), vec![key, value], -1)
                }
                None => self.named(&atomic.get_id().as_str_lossy()),
            },
            _ => self.named(&atomic.get_id().as_str_lossy()),
        }
    }
}
