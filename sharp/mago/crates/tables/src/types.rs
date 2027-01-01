//! Types as numbers: equal types are equal numbers, and each question about two of them is answered once.

use mago_hash::HashMap;

pub type TypeId = u32;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Shape {
    Never,
    Null,
    Void,
    Bool,
    Int,
    Float,
    Text,
    Any,
    Object,
    /// Its key is the class's number.
    Class,
    List,
    Map,
    Set,
    Iterable,
    Tuple,
    /// Its first argument is what it returns, and the rest what it takes.
    Function,
    Union,
    /// Its key is the type parameter's number.
    Parameter,
    /// The value `true` or `false` alone, by its key, where a type that follows an argument asks for it.
    Literal,
    /// The type of the argument a parameter takes. Its key is the member and the parameter's place.
    Variable,
    /// A type that follows an argument: what is tested, against what, and the two types. Its key is 1 when negated.
    Conditional,
    /// A generic enum's case, as a test reads it. Its key is the case's name, and its argument the enum's type.
    Case,
}

pub const NEVER: TypeId = 0;
pub const NULL: TypeId = 1;
pub const VOID: TypeId = 2;
pub const BOOL: TypeId = 3;
pub const INT: TypeId = 4;
pub const FLOAT: TypeId = 5;
pub const TEXT: TypeId = 6;
pub const ANY: TypeId = 7;
pub const OBJECT: TypeId = 8;
pub const TRUE: TypeId = 9;
pub const FALSE: TypeId = 10;
/// `Any` as code writes it, apart from [`ANY`], which also stands for what nothing types.
pub const MIXED: TypeId = 11;
/// The key of an [`Shape::Any`] that is an `A & B`, whose arguments are its members.
pub const INTERSECTION: u32 = 3;
/// The key of an [`Shape::Any`] that is a plain `resource`, which only another of them is.
const RESOURCE: u32 = 4;
/// The key of a string that reads as a number.
const NUMERIC: u32 = 5;
/// The key of what a name nothing declares gives.
const LOST: u32 = 6;
/// The key of what a method nothing declares gives, which today's check takes to be no string.
const UNCALLED: u32 = 7;

#[derive(Clone)]
pub struct Type {
    pub shape: Shape,
    pub key: u32,
    pub arguments: Box<[TypeId]>,
    /// Whether it holds a readonly object.
    pub readonly: bool,
}

pub struct Types {
    pub all: Vec<Type>,
    numbers: HashMap<(Shape, u32, Box<[TypeId]>), TypeId>,
    /// The readonly type of each type that has one.
    frozen: HashMap<TypeId, TypeId>,
}

impl Default for Types {
    fn default() -> Self {
        let mut types = Types { all: Vec::new(), numbers: HashMap::default(), frozen: HashMap::default() };
        for shape in [
            Shape::Never,
            Shape::Null,
            Shape::Void,
            Shape::Bool,
            Shape::Int,
            Shape::Float,
            Shape::Text,
            Shape::Any,
            Shape::Object,
        ] {
            types.make(shape, 0, &[]);
        }
        types.make(Shape::Literal, 1, &[]);
        types.make(Shape::Literal, 0, &[]);
        types.make(Shape::Any, 2, &[]);

        types
    }
}

impl Types {
    pub fn make(&mut self, shape: Shape, key: u32, arguments: &[TypeId]) -> TypeId {
        let wanted = (shape, key, Box::from(arguments));
        if let Some(&number) = self.numbers.get(&wanted) {
            return number;
        }

        let number = self.all.len() as TypeId;
        let held =
            matches!(shape, Shape::Union | Shape::List | Shape::Set | Shape::Map | Shape::Iterable | Shape::Tuple);
        let readonly = held && arguments.iter().any(|&one| self.all[one as usize].readonly);
        self.all.push(Type { shape, key, arguments: wanted.2.clone(), readonly });
        self.numbers.insert(wanted, number);

        number
    }

    /// The readonly type of `of`, a type of an object.
    pub fn frozen(&mut self, of: TypeId) -> TypeId {
        if let Some(&number) = self.frozen.get(&of) {
            return number;
        }

        let number = self.all.len() as TypeId;
        let mut made = self.all[of as usize].clone();
        made.readonly = true;
        self.all.push(made);
        self.frozen.insert(of, number);

        number
    }

    #[must_use]
    pub fn shape(&self, of: TypeId) -> Shape {
        self.all[of as usize].shape
    }

    #[must_use]
    pub fn argument(&self, of: TypeId, at: usize) -> TypeId {
        self.all[of as usize].arguments.get(at).copied().unwrap_or(ANY)
    }

    /// Whether nothing types `of`. A plain type PHP# can't write, as `scalar`, is one, with its own number.
    #[must_use]
    pub fn is_any(&self, of: TypeId) -> bool {
        self.shape(of) == Shape::Any
    }

    /// What a name nothing declares gives, which goes anywhere and fixes no type argument.
    pub fn lost(&mut self) -> TypeId {
        self.make(Shape::Any, LOST, &[])
    }

    /// What a method nothing declares gives, which is lost as well.
    pub fn uncalled(&mut self) -> TypeId {
        self.make(Shape::Any, UNCALLED, &[])
    }

    #[must_use]
    pub fn is_uncalled(&self, of: TypeId) -> bool {
        let held = &self.all[of as usize];

        held.shape == Shape::Any && held.key == UNCALLED
    }

    #[must_use]
    pub fn is_lost(&self, of: TypeId) -> bool {
        let held = &self.all[of as usize];

        held.shape == Shape::Any && matches!(held.key, LOST | UNCALLED)
    }

    /// The type that stands for a plain one PHP# can't write.
    pub fn unwritable(&mut self) -> TypeId {
        self.make(Shape::Any, 1, &[])
    }

    pub fn resource(&mut self) -> TypeId {
        self.make(Shape::Any, RESOURCE, &[])
    }

    #[must_use]
    pub fn is_resource(&self, of: TypeId) -> bool {
        let held = &self.all[of as usize];

        held.shape == Shape::Any && held.key == RESOURCE
    }

    /// A string that reads as a number, which is a string everywhere a string is asked.
    pub fn numeric(&mut self) -> TypeId {
        self.make(Shape::Text, NUMERIC, &[])
    }

    #[must_use]
    pub fn is_numeric(&self, of: TypeId) -> bool {
        let held = &self.all[of as usize];

        held.shape == Shape::Text && held.key == NUMERIC
    }

    /// The type `A & B`. Checking takes it as it takes what nothing types, and compiling writes its members.
    pub fn intersection(&mut self, members: &[TypeId]) -> TypeId {
        self.make(Shape::Any, INTERSECTION, members)
    }

    /// Whether `of` is a type PHP# can't write, or holds one.
    #[must_use]
    pub fn holds_unwritable(&self, of: TypeId) -> bool {
        let held = &self.all[of as usize];

        held.shape == Shape::Any && matches!(held.key, 1 | RESOURCE)
            || held.arguments.iter().any(|&one| self.holds_unwritable(one))
    }

    pub fn unite(&mut self, left: TypeId, right: TypeId) -> TypeId {
        if left == right || right == NEVER {
            return left;
        }
        if left == NEVER {
            return right;
        }

        let mut members = Vec::new();
        for side in [left, right] {
            match self.shape(side) {
                Shape::Union => members.extend_from_slice(&self.all[side as usize].arguments),
                _ => members.push(side),
            }
        }
        members.sort_unstable();
        members.dedup();
        // Every list is a `List<Any?>`, which a union with one is.
        let mixed = |one: TypeId| self.shape(one) == Shape::List && self.all[one as usize].arguments[..] == [MIXED];
        if let Some(every) = members.iter().copied().find(|&one| mixed(one)) {
            members.retain(|&one| one == every || self.shape(one) != Shape::List);
        }
        // A type PHP# can't write stays one in a union with a type nothing types.
        if let Some(any) = members
            .iter()
            .copied()
            .filter(|&one| self.is_any(one) && !(self.is_resource(one) && members.contains(&INT)))
            .max()
        {
            if !members.contains(&NULL) {
                return any;
            }
            members = vec![NULL, any];
        }

        match members.as_slice() {
            [one] => *one,
            _ => self.make(Shape::Union, 0, &members),
        }
    }

    #[must_use]
    pub fn holds(&self, of: TypeId, member: TypeId) -> bool {
        of == member || (self.shape(of) == Shape::Union && self.all[of as usize].arguments.contains(&member))
    }

    pub fn without(&mut self, of: TypeId, member: TypeId) -> TypeId {
        // `bool` covers the values `true` and `false`.
        if member == BOOL {
            let of = self.without(of, TRUE);
            let of = self.without(of, FALSE);
            if of == BOOL {
                return NEVER;
            }
            return self.one_without(of, BOOL);
        }

        self.one_without(of, member)
    }

    fn one_without(&mut self, of: TypeId, member: TypeId) -> TypeId {
        if of == member {
            return NEVER;
        }
        if self.shape(of) != Shape::Union || !self.holds(of, member) {
            return of;
        }

        let rest: Vec<TypeId> = self.all[of as usize].arguments.iter().copied().filter(|&one| one != member).collect();

        match rest.as_slice() {
            [one] => *one,
            _ => self.make(Shape::Union, 0, &rest),
        }
    }
}
