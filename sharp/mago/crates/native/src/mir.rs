//! The middle form: what each function does, with every type the checker found written out, so the code generator
//! asks the checker nothing.

/// A program: its functions, and the one `main` calls.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Program {
    /// The classes whose objects the program makes, by their ids.
    pub classes: Vec<Class>,
    pub functions: Vec<Function>,
    pub main: FunctionId,
    /// What the declaration of each class states, in the order of the class values.
    pub facts: Vec<Facts>,
    /// What each thread of a web app that answers requests runs around them.
    pub worker: Option<Worker>,
    /// What the host of a module calls.
    pub exported: Vec<FunctionId>,
    /// Whether no objects can ever lead back to themselves, so none is kept for the cycle collector.
    pub acyclic: bool,
}

impl Program {
    /// The functions that start the program's code from outside it, with arguments the program doesn't write.
    pub fn entries(&self) -> impl Iterator<Item = FunctionId> + '_ {
        let worker = self.worker.iter().flat_map(|worker| [worker.start, worker.stop]);

        std::iter::once(self.main).chain(worker).chain(self.exported.iter().copied())
    }
}

/// A static method that `[Export]` names, as the host of a module calls it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    pub name: Vec<u8>,
    /// The function that calls the method. It takes an `int` for each `string`, the address of one whose
    /// holder comes with it.
    pub function: FunctionId,
    pub parameters: Vec<Passed>,
    pub returns: Option<Passed>,
}

/// A value a module and its host pass each other: an `int`, a `float`, a `bool` or a `string`, or null where it can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Passed {
    pub kind: Type,
    pub nullable: bool,
}

/// The hash of a name, FNV-1a, which sharp/runtime's `class_value` takes too.
#[must_use]
pub fn text_hash(value: &[u8]) -> u64 {
    value.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// What one class's declaration states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The text of the class value.
    pub value: Vec<u8>,
    /// A bit for each of abstract, interface, struct and enum.
    pub flags: u64,
    pub base: Option<Vec<u8>>,
    pub backing: Option<Vec<u8>>,
    /// The family the class is a variant of, and the name it goes by in it.
    pub family: Option<Vec<u8>>,
    pub tag: Option<Vec<u8>>,
    pub interfaces: Vec<Vec<u8>>,
    /// The name and the text of each variant of a family, in the order of their names.
    pub variants: Vec<(Vec<u8>, Vec<u8>)>,
}

/// A web app's thread: what builds its singletons as it starts, what disposes them as it stops, and the class whose
/// one object holds them, which each thread has its own of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worker {
    pub start: FunctionId,
    pub stop: FunctionId,
    pub kept: ClassId,
}

/// A function's place in [`Program::functions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClassId(pub usize);

/// The value a case of an enum holds in a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaseValue {
    Int(i64),
    Text(Vec<u8>),
}

/// How `Json.encode` gets the value of one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonRead {
    /// From its slot, by the shape `sharp_box` reads it by.
    Slot(usize, Vec<u8>),
    /// From the function, which takes the object and gives a value of any type, as a `get` body does.
    Call(FunctionId),
}

/// What `Json.encode` writes for an object of a class, spec section 10, with each field as `F` says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Json<F> {
    /// The value of one field, as a backed struct and a backed enum write.
    Value(F),
    /// A JSON object: the family's key and the variant's name, when it is a variant, then each field under its key,
    /// without one that `[Key(omitNull: true)]` marks and that holds null.
    Object { tag: Option<(Vec<u8>, Vec<u8>)>, fields: Vec<Member<F>> },
    /// A `Secret`, which writes its value's field encrypted.
    Secret(F),
}

/// A field of a JSON object [`Json`] writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member<F> {
    pub key: Vec<u8>,
    pub held: F,
    pub omits_null: bool,
    /// The name a `Secret` it holds is encrypted for, or empty when its type holds none.
    pub sealed: Vec<u8>,
}

impl<F> Json<F> {
    /// The same with each field as `resolve` gives it, or none when it gives one of them none.
    pub fn with<G>(&self, mut resolve: impl FnMut(&F) -> Option<G>) -> Option<Json<G>> {
        Some(match self {
            Json::Value(field) => Json::Value(resolve(field)?),
            Json::Secret(field) => Json::Secret(resolve(field)?),
            Json::Object { tag, fields } => Json::Object {
                tag: tag.clone(),
                fields: fields
                    .iter()
                    .map(|member| {
                        let held = resolve(&member.held)?;
                        let (key, sealed) = (member.key.clone(), member.sealed.clone());

                        Some(Member { key, held, omits_null: member.omits_null, sealed })
                    })
                    .collect::<Option<_>>()?,
            },
        })
    }
}

/// A field a read may find unset: a `late` one, unset while it is null, or a static whose first value threw or has not
/// run, unset while its flag is false.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unset {
    pub field: usize,
    /// The `Bool` field that a write of a static sets.
    pub flag: Option<usize>,
    /// What a read throws, and its message.
    pub exception: Exception,
    pub message: String,
    /// What a write into the value of a static throws, as an element of its `List`, while it is unset.
    pub by_reference: Option<String>,
}

/// A field of a PHP class as the program finds it by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub name: Vec<u8>,
    /// Who reads it, as `sharp/runtime`'s visibility numbers it.
    pub visibility: u8,
    /// The class that declares it.
    pub declared_by: Vec<u8>,
    /// The type it writes, where it may hold nothing, and empty for any other.
    pub written: Vec<u8>,
    /// The function that gives it for the object, where no field holds it, as an enum case's `name` and `value`.
    pub word: Option<FunctionId>,
    /// The function that writes it for the object, as plain PHP's code holds it, where no field holds it as it does.
    pub set: Option<FunctionId>,
    /// The class its place holds an object of, and empty for one that holds no object.
    pub takes: Vec<u8>,
    /// How an object no constructor ran on holds it, as `sharp/runtime`'s state numbers it.
    pub state: u8,
    /// Who may write it, as `sharp/runtime`'s writers number them.
    pub writers: u8,
    /// Whether its type is `T?` for a `T` its field holds as a pointer, so a write of null stays null.
    pub nullable: bool,
    /// Whether a write by name takes a value of its type alone, as every value that crosses into PHP# does.
    pub strict: bool,
}

/// What starts the method name of the function that gives a class constant's value, which a byte of
/// `sharp_declare_constant`'s shape and the constant's name follow. No method's name starts with it.
pub const CONSTANT: u8 = 5;

/// The bit of `sharp_declare_constant`'s shape that says the constant is an enum's case.
pub const CASE: u8 = 0x80;

/// A class as its objects are laid out: one slot for each field.
#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    pub name: Vec<u8>,
    /// The text of the class value of its objects, which `Class.of` reads from their table. None for a class the
    /// compiler adds.
    pub value: Option<Vec<u8>>,
    pub fields: Vec<Type>,
    /// Each field a read may find unset.
    pub late: Vec<Unset>,
    /// The function each interface method's slot runs on its objects, or none where it implements no such method.
    pub methods: Vec<Option<FunctionId>>,
    /// The values of the fields of each case of an enum, whose cases are one object each. No class has a case.
    pub cases: Vec<Vec<CaseValue>>,
    /// The exception type of `Sharp` the class extends, when its objects are thrown.
    pub exception: Option<Exception>,
    /// Whether the class has a `__destruct`, which an object runs before it is freed.
    pub destructs: bool,
    /// Whether an object of the class can reach one of its own, so the cycle collector looks at it.
    pub cyclic: bool,
    /// Whether the object holds a class's statics, which every thread of an app reads and writes.
    pub shared: bool,
    /// What `Json.encode` writes for an object of the class. None for a class it does not write yet.
    pub json: Option<Json<JsonRead>>,
    /// The `jsonSerialize` of a class that implements `JsonSerializable`, which takes the object and gives what
    /// `Json.encode` writes for it.
    pub writes: Option<FunctionId>,
    /// The `==` and the `hash()` of a class whose objects key a `Map` or a `Set` by them, spec section 19.
    pub keyed: Option<(FunctionId, FunctionId)>,
    /// Whether each object takes PHP's number, as every object of a PHP class does.
    pub numbered: bool,
    /// Each field of a PHP class, in the order of the fields.
    pub properties: Vec<Property>,
    /// Each method the class takes from the one it extends that a call by name on its objects runs: its name and its
    /// function.
    pub inherited: Vec<(Vec<u8>, FunctionId)>,
    /// The class it extends, by its full name, or nothing.
    pub parent: Vec<u8>,
    /// The full name of each class above it, whose fields come first in its own.
    pub above: Vec<Vec<u8>>,
    pub interface: bool,
    /// The number of the enum with data whose case the class is, which every other case of it has too.
    pub case_of: Option<usize>,
    /// Each method function of the class and the ones above it that not every code may call, as `sharp/runtime`'s
    /// visibility numbers who may.
    pub restricted: Vec<(FunctionId, u8)>,
    /// What each method function of the class and the ones above it takes of a call by name.
    pub signatures: Vec<(FunctionId, Vec<Taken>)>,
    /// The traits `class_uses` finds for the class, and for each trait it uses: the name and the traits it uses.
    pub uses: Vec<(Vec<u8>, Vec<Vec<u8>>)>,
}

impl Class {
    /// The name its functions start with. A class of a file that does more than declare has that file after a mark,
    /// which no function's name has. The mark of a declaration a statement binds is part of both names.
    #[must_use]
    pub fn spelled(&self) -> &[u8] {
        self.name.split(|byte| *byte == 2).next().unwrap_or_default()
    }

    /// Its name as `above` spells a class, with `\` between its parts, as plain PHP does.
    #[must_use]
    pub fn backslashed(&self) -> Vec<u8> {
        self.spelled().iter().map(|byte| if *byte == b'.' { b'\\' } else { *byte }).collect()
    }

    /// Whether `below` is under it: it extends or implements it, however far up.
    #[must_use]
    pub fn is_above(&self, below: &Self) -> bool {
        let spells = |name: &Vec<u8>| {
            name.len() == self.spelled().len()
                && name.iter().zip(self.spelled()).all(|(one, other)| one == other || (*one, *other) == (b'\\', b'.'))
        };

        below.above.iter().any(spells)
    }
}

/// A parameter a call by name fills.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    /// Its name with its `$`, and the type it declares as PHP writes it.
    pub name: Vec<u8>,
    pub written: Vec<u8>,
    /// The types a value of it may have, as `sharp/runtime`'s check numbers them, or none where any passes.
    pub mask: Option<u64>,
    pub default: Option<Expression>,
    /// The class an object of it must be of, checked while the program runs.
    pub object: Option<ClassCheck>,
    /// The function that reads the PHP array it is given as the collection it declares, which throws `TypeError` for
    /// one that does not fit.
    pub convert: Option<FunctionId>,
}

/// What [`Expression::Instance`] checks a value against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassCheck {
    pub classes: Vec<ClassId>,
    pub name: Vec<u8>,
    pub told: Vec<u8>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FunctionId(pub usize);

/// A local's place in [`Function::locals`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Local(pub usize);

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: Vec<u8>,
    /// How many of the first locals the caller passes.
    pub parameters: usize,
    pub locals: Vec<Type>,
    /// What the function returns, or `None` for a `void` one.
    pub returns: Option<Type>,
    /// Whether a call runs nothing and gives an `Async` of what the body returns.
    pub asynchronous: bool,
    /// The type of the values a method with `yield` gives. A call of one runs nothing, and gives an `Async` of its
    /// paused body, which [`Statement::Start`] and [`Statement::Resume`] run from one `yield` to the next.
    pub yields: Option<Type>,
    pub body: Vec<Statement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Type {
    Int,
    Float,
    Bool,
    /// A counted reference to an object of one of the program's classes.
    Object,
    /// A counted reference to a `string`, as sharp/runtime holds it.
    Text,
    /// A counted reference to a `List`, as sharp/runtime holds it.
    List(Element),
    /// A counted reference to a `Map` or a `Set`, as sharp/runtime holds it, whose keys are `string`s when `text` is set,
    /// and whose values are held as `values` says.
    Table {
        text: bool,
        values: Element,
    },
    /// A counted reference to a function value, whose parameters and result the number names to the front end. It is an
    /// object whose one slot runs it, on the object itself and then the arguments.
    Function(u32),
    /// A counted reference to a tuple, whose elements' types the number names to the front end. It is an object with a
    /// field for each element, which no code changes, so it copies as a value does.
    Tuple(u32),
    /// A counted reference to an `Async`, a call that has not run yet or that ran once.
    Async,
    /// A PHP value of any type: its word, then what the word is.
    Mixed,
    /// An `int?`, held with whether it is there. A counted `T?` is its own type, and null is no object.
    MaybeInt,
    MaybeFloat,
    MaybeBool,
    /// PHP's array, whose values and keys are of any type.
    Array,
    /// A counted reference to a `Map` or a `Set` whose entries take the bytes their types need, which [`crate::flat`]
    /// puts in the place of [`Type::Table`] where only the program's own code reads the table.
    Packed(Pack),
    /// The fields of an object of a class, held as they are and by no reference, which [`crate::flat`] puts in the place
    /// of [`Type::Object`] where nothing tells the two apart.
    Struct(Flat),
    /// An `int` that a field or a `List` holds in fewer bytes, which [`crate::narrow`] puts in the place of [`Type::Int`]
    /// where each number that gets there fits. It is one of [`Type::Int`] again wherever code reads it.
    Small(Width),
}

/// The bytes that hold an `int` which is always small.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Width {
    /// One byte, for a number from 0 to 255.
    Byte,
    /// Four bytes, with a sign.
    Half,
}

impl Width {
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Byte => 1,
            Self::Half => 4,
        }
    }
}

/// What the entries of a [`Type::Packed`] are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pack {
    /// An `int`, a `string` or the fields of an object.
    pub key: &'static Type,
    /// How a value is held, or none for a `Set`.
    pub value: Option<Element>,
    /// The `==` and the `hash()` of a key that is the fields of an object, which throw nothing.
    pub keyed: Option<(usize, usize)>,
    /// Whether an entry can lead to an object that is in a cycle.
    pub leads: bool,
}

/// A class whose objects are held as their fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Flat {
    pub class: usize,
    /// The type of each field, none of any type.
    pub fields: &'static [Type],
    /// Whether the last field says that there is an object at all, which has no place in the class. A value that is all
    /// zeros is null then.
    pub nullable: bool,
}

impl Flat {
    /// The same fields with one after them that says whether there is an object.
    #[must_use]
    pub fn or_null(self) -> Self {
        let fields = self.fields.iter().copied().chain([Type::Bool]).collect();

        Self { fields: Vec::leak(fields), nullable: true, ..self }
    }

    /// The words of 8 bytes the fields take, one after another and each at a multiple of its own size, with a bit for
    /// each word that is a counted reference.
    #[must_use]
    pub fn words(self) -> (usize, u32) {
        let (mut end, mut counted) = (0usize, 0u32);
        for field in self.fields {
            let start = end.next_multiple_of(8);
            end = match field {
                Type::Bool => end + 1,
                Type::MaybeBool => end + 2,
                Type::Small(width) => end.next_multiple_of(width.bytes()) + width.bytes(),
                Type::MaybeInt | Type::MaybeFloat => start + 16,
                Type::Struct(held) => {
                    let (words, within) = held.words();
                    counted |= within.checked_shl((start / 8) as u32).unwrap_or(0);

                    start + words * 8
                }
                field => {
                    if field.is_counted() {
                        counted |= 1u32.checked_shl((start / 8) as u32).unwrap_or(0);
                    }

                    start + 8
                }
            };
        }

        (end.div_ceil(8), counted)
    }

    /// Whether a field can lead to an object that is in a cycle.
    #[must_use]
    pub fn leads(self) -> bool {
        self.fields.iter().any(|field| match field {
            Type::Struct(held) => held.leads(),
            Type::List(Element::Word | Element::Byte | Element::Small(_)) => false,
            Type::List(Element::Flat(held)) => held.leads(),
            field => field.may_hold_objects(),
        })
    }

    const fn is_counted(self) -> bool {
        let mut index = 0;
        while index < self.fields.len() {
            if self.fields[index].is_counted() {
                return true;
            }
            index += 1;
        }

        false
    }
}

/// How a `List` holds each element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Element {
    /// An `int`, or the bits of a `float`, in 8 bytes.
    Word,
    /// A `bool`, in one byte.
    Byte,
    /// A counted reference.
    Counted,
    /// A value of any type, in its two words.
    Mixed,
    /// An `int?` or a `float?`, in two words. A `Map` alone holds one.
    Maybe,
    /// The fields of a [`Type::Struct`].
    Flat(Flat),
    /// An `int`, in as many bytes.
    Small(Width),
}

impl Element {
    /// The runtime's function that adds the elements of one list to another.
    pub(crate) const fn extending(self) -> &'static str {
        match self {
            Element::Word | Element::Maybe => "sharp_list_extend_words",
            Element::Byte => "sharp_list_extend_bytes",
            Element::Counted | Element::Flat(_) => "sharp_list_extend_references",
            Element::Mixed => "sharp_list_extend_mixed",
            Element::Small(Width::Byte) => "sharp_list_extend_small",
            Element::Small(Width::Half) => "sharp_list_extend_halves",
        }
    }
}

impl Type {
    /// Whether a value of the type is counted, as its holders come and go, or holds one that is.
    #[must_use]
    pub const fn is_counted(self) -> bool {
        if let Type::Struct(flat) = self {
            return flat.is_counted();
        }

        matches!(
            self,
            Type::Object
                | Type::Text
                | Type::List(_)
                | Type::Table { .. }
                | Type::Packed(_)
                | Type::Function(_)
                | Type::Tuple(_)
                | Type::Async
                | Type::Array
                | Type::Mixed
        )
    }

    /// Whether a value of the type can lead back to an object that holds it: a `string` is counted and holds nothing.
    #[must_use]
    pub const fn may_hold_objects(self) -> bool {
        self.is_counted() && !matches!(self, Type::Text | Type::Packed(Pack { leads: false, .. }))
    }

    /// The type of a `T?` of the type.
    #[must_use]
    pub const fn maybe(self) -> Type {
        match self {
            Type::Int => Type::MaybeInt,
            Type::Float => Type::MaybeFloat,
            Type::Bool => Type::MaybeBool,
            other => other,
        }
    }

    /// Whether a value of the type holds another value or null, which only a `T?` of a value that is not counted does.
    #[must_use]
    pub const fn is_maybe(self) -> bool {
        matches!(self, Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool)
    }

    /// How a `List` of the type holds each element. No `List` holds a `T?`.
    #[must_use]
    pub const fn element(self) -> Element {
        match self {
            Type::Int | Type::Float => Element::Word,
            Type::MaybeInt | Type::MaybeFloat => Element::Maybe,
            Type::Bool | Type::MaybeBool => Element::Byte,
            Type::Object
            | Type::Text
            | Type::List(_)
            | Type::Table { .. }
            | Type::Packed(_)
            | Type::Function(_)
            | Type::Tuple(_)
            | Type::Async
            | Type::Array => Element::Counted,
            Type::Mixed => Element::Mixed,
            Type::Struct(flat) => Element::Flat(flat),
            Type::Small(width) => Element::Small(width),
        }
    }
}

/// What one element of a PHP array literal adds.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A value at the next key.
    Next(Expression),
    /// A value at a key, the key first.
    At(Expression, Expression),
    /// `...$values`: each value under an `int` key at the next key, and each under a `string` key at its own.
    Spread(Expression),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    /// Gives the value to the loop that reads this body, and stops the body until the loop asks for the next one.
    Yield(Expression),
    /// Brings the paused body the local holds to its first value, and throws where it can't be read from the start.
    Start(Local),
    /// Runs the paused body the local holds to its next value, or to its end.
    Resume(Local),
    /// Where a text's `goto` of the name goes on.
    Label(Vec<u8>),
    /// Goes on at the label of the name, in the same function of a text.
    Goto(Vec<u8>),
    /// Where the statement after it is written, which what that statement throws says.
    Line(Site),
    /// The function is a method of an object, as a trace writes it with `->`.
    Instance,
    /// The name a trace lists the function by, where it is not the function's own, as a closure's.
    Shown(Vec<u8>),
    /// Which function's code follows, where a pass wrote the body of one into another.
    Inline(Inline),
    /// Keeps what the function was called with, its object and its arguments, for the traces the program reads.
    Frame(Expression, Expression),
    /// Keeps the arguments again, after a parameter was written to.
    Reframe(Expression),
    Set(Local, Expression),
    /// The locals of a PHP function or script that are the globals of these names, until it returns.
    Global(Vec<(Vec<u8>, Local)>),
    /// Runs an expression for what it does, such as a call, and drops its value.
    Evaluate(Expression),
    /// Writes the parts to standard output.
    Write(Vec<Part>),
    /// Writes the parts to standard output, then a newline.
    WriteLine(Vec<Part>),
    /// Adds the parts to the response of the request a web program answers.
    Respond(Vec<Part>),
    If {
        condition: Expression,
        then: Vec<Statement>,
        otherwise: Vec<Statement>,
    },
    /// Runs `body`, then `step`, while `condition` holds. A `do` loop tests it only after the first turn.
    Loop {
        condition: Expression,
        body: Vec<Statement>,
        step: Vec<Statement>,
        test_first: bool,
    },
    /// Leaves the innermost loop.
    /// Leaves the loop this many loops out from the innermost.
    Break(usize),
    /// Goes on with the innermost loop's `step`.
    /// Goes to the next pass of the loop this many loops out from the innermost.
    Continue(usize),
    Return(Option<Expression>),
    /// Throws the exception the expression gives.
    Throw(Expression),
    /// Gives the exception, an object of a class that extends one, its message.
    Message(Expression, Expression),
    /// Writes the value an example claims at the line, which the shape describes, as sharp/runtime's `record` reads it.
    Record {
        line: Expression,
        value: Expression,
        shape: Vec<u8>,
    },
    /// Removes every entry of the `Set` the place holds.
    Clear(Place, Option<Pack>),
    /// Adds the value at the end of the list the place holds.
    Append(Place, Expression),
    /// `$array[$key] = $value`, the key and the value of any type.
    ArraySet(Place, Expression, Expression),
    /// `$array[] = $value`.
    ArrayPush(Place, Expression),
    /// `$array[$key]++`.
    ArrayIncrement(Place, Expression),
    /// PHP's `foreach` over an array as it stood when the loop began.
    ForEach {
        /// A local that holds the array while the loop runs.
        array: Local,
        /// Where the local holds a value of any type, whose entries are read as the loop reaches them: the file and
        /// line a warning names.
        site: Option<(Vec<u8>, u32)>,
        key: Option<Local>,
        value: Local,
        body: Vec<Statement>,
    },
    /// Runs `body`. A throw in it runs the first of `catches` that takes the exception. `finally` runs however the
    /// statement is left.
    Try {
        body: Vec<Statement>,
        catches: Vec<Catch>,
        finally: Vec<Statement>,
    },
}

/// Where the code of a function starts and stops inside the code of the one that calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inline {
    /// The code of the function follows, called from the line before it.
    Enter(FunctionId),
    /// The caller's code goes on.
    Leave,
    /// The code of the function that was left last goes on.
    Return,
}

/// Where a `List` that grows is held.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Local(Local),
    /// The field of an object of the class, by its index.
    Field(Expression, ClassId, usize),
    /// The slot of the `List` at the index of the `List` of `List`s at the place, which the index is inside.
    Element(Box<Place>, Box<Expression>),
}

/// One `catch` of a `try`.
#[derive(Debug, Clone, PartialEq)]
pub struct Catch {
    /// The tags of the types it takes, subtypes written out. None of them takes every exception, as `Throwable` does.
    pub types: Vec<u64>,
    /// The lowercase names of the classes of plain PHP it takes too, whose tags and every subtype's `types` gets once
    /// the program holds its plain PHP.
    pub plain: Vec<Vec<u8>>,
    /// The local that holds the exception, when the `catch` names one.
    pub local: Option<Local>,
    pub body: Vec<Statement>,
}

/// An exception type of `Sharp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exception {
    Argument,
    ArgumentOutOfRange,
    InvalidOperation,
    Format,
    DivideByZero,
    Overflow,
    Io,
    /// PHP's `Exception`, which a program's own exception class extends to be none of the others.
    Base,
    /// PHP's `Error`.
    Error,
    /// PHP's `TypeError`.
    Type,
    /// PHP's `ArgumentCountError`.
    ArgumentCount,
    /// PHP's `PDOException`, which a database's driver throws.
    Database,
    /// `DeadlockError`, which a wait that would never end throws, spec section 34.
    Deadlock,
}

impl Exception {
    /// The tag an exception object of the type holds. A program's own exception classes take the tags after these.
    #[must_use]
    pub const fn tag(self) -> u64 {
        self as u64
    }

    /// The tag of the program's exception class.
    #[must_use]
    pub const fn tag_of(class: ClassId) -> u64 {
        Self::ALL.len() as u64 + class.0 as u64
    }

    pub const ALL: [Exception; 13] = [
        Exception::Argument,
        Exception::ArgumentOutOfRange,
        Exception::InvalidOperation,
        Exception::Format,
        Exception::DivideByZero,
        Exception::Overflow,
        Exception::Io,
        Exception::Base,
        Exception::Error,
        Exception::Type,
        Exception::ArgumentCount,
        Exception::Database,
        Exception::Deadlock,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Exception::Argument => "ArgumentException",
            Exception::ArgumentOutOfRange => "ArgumentOutOfRangeException",
            Exception::InvalidOperation => "InvalidOperationException",
            Exception::Format => "FormatException",
            Exception::DivideByZero => "DivideByZeroException",
            Exception::Overflow => "OverflowException",
            Exception::Io => "IOException",
            Exception::Base => "Exception",
            Exception::Error => "Error",
            Exception::Type => "TypeError",
            Exception::ArgumentCount => "ArgumentCountError",
            Exception::Database => "PDOException",
            Exception::Deadlock => "DeadlockError",
        }
    }
}

/// The source line an expression comes from, which an exception it makes reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub file: String,
    pub line: u32,
}

/// One part of a line written to standard output.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(Vec<u8>),
    Int(Expression),
    /// A `string` the program worked out.
    Value(Expression),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    Int(i64),
    Float(f64),
    Bool(bool),
    /// A `string` the source writes.
    Text(Vec<u8>),
    /// The `string` that holds each of these `string`s one after another.
    Join(Vec<Expression>),
    /// The `int` as a `string`, in decimal.
    IntToText(Box<Expression>),
    Local(Local),
    /// Sets the local, and gives the new value.
    Assign(Local, Box<Expression>),
    /// Works out the first expression and drops its value, then gives the second's.
    Then(Box<Expression>, Box<Expression>),
    /// Sets the local, and gives the value it held.
    Replace(Local, Box<Expression>),
    Unary(Unary, Box<Expression>),
    /// A new object of the class, which its constructor, the function, takes as its first argument.
    New(ClassId, FunctionId, Vec<Expression>),
    /// A new object of the class, whose fields are zero or null until they are set.
    Allocate(ClassId),
    /// The fields of a new object of the class, once its constructor, the function, ran on it.
    Value(Flat, FunctionId, Vec<Expression>),
    /// The fields of an object of the class, each given by its index, or else as the first value has it, or zero.
    Fields(Flat, Option<Box<Expression>>, Vec<(usize, Expression)>),
    /// The field of a [`Type::Struct`], by its index.
    Part(Box<Expression>, usize),
    /// The `int`, which fits, as a [`Type::Small`].
    Small(Width, Box<Expression>),
    /// The [`Type::Small`] as the `int` it is.
    Whole(Width, Box<Expression>),
    /// The one object of an enum's case, by its index.
    Case(ClassId, usize),
    /// A new object of the class whose fields hold what the object's fields hold.
    Copy(ClassId, Box<Expression>),
    /// The object, once the values are written to its fields, in order.
    Initialize(Box<Expression>, ClassId, Vec<(usize, Expression)>),
    /// The field of an object of the class, by its index.
    Field(Box<Expression>, ClassId, usize),
    /// Whether the `late` field of the object holds a value.
    IsWritten(Box<Expression>, ClassId, usize),
    /// The table of [`Program::facts`].
    Facts,
    /// The class value of the object, which its table holds.
    ClassOf(Box<Expression>),
    /// Sets the field, and gives the new value.
    SetField(Box<Expression>, ClassId, usize, Box<Expression>),
    /// The expression, which reads a slot of the statics of the class and writes it, while no other thread changes one.
    /// The object is the one the first expression gives.
    Locked(Box<Expression>, ClassId, Box<Expression>),
    /// Calls the function the slot holds for the class of the object, the first argument, which gives a value of the
    /// type, or none.
    Invoke(usize, Option<Type>, Vec<Expression>),
    /// An operator on two values of the type it names.
    Binary(Binary, Type, Box<Expression>, Box<Expression>),
    /// `&&`, which reads its right side only when its left one is true.
    And(Box<Expression>, Box<Expression>),
    /// `||`, which reads its right side only when its left one is false.
    Or(Box<Expression>, Box<Expression>),
    Conditional(Box<Expression>, Box<Expression>, Box<Expression>),
    /// The index in a whole list of the element that a part of it has at an index, which throws where the part has none:
    /// the index in the part, where the part starts, and how many elements it has.
    Within(Box<Expression>, Box<Expression>, Box<Expression>),
    Call(FunctionId, Vec<Expression>),
    /// Calls the function with the values and each index below the count, on every core, and gives the `List` of the
    /// `List`s the calls gave, in the indexes' order.
    Parallel(FunctionId, Vec<Expression>, Box<Expression>),
    /// Calls sharp/runtime's function of the symbol, which gives a value of the type.
    Runtime(&'static str, Type, Vec<Expression>),
    /// sharp/runtime's function that changes the `List` at the place, with the values it takes, and what it gives.
    Mutate(&'static str, Box<Place>, Vec<Expression>, Option<Type>),
    /// Calls the method of the name on the first argument, an object of no known class, which the table of names finds
    /// while the program runs. Each argument is a value of any type, which the method takes the holder of.
    Named(Box<Expression>, Vec<Expression>),
    /// Where the local holds its value, which the runtime reads and replaces.
    Address(Local),
    /// Runs the statements, then gives the value, once the statements after it ran.
    Around(Vec<Statement>, Box<Expression>, Vec<Statement>),
    /// As `Runtime`, for a function that takes the holder of each argument, where `Runtime`'s only reads them.
    Given(&'static str, Type, Vec<Expression>),
    /// Throws the exception where a value of the type is written.
    Throw(Box<Expression>, Type),
    /// Runs the `return`, `break` or `continue` where a value of the type is written.
    Leave(Box<Statement>, Type),
    /// Runs the `Async` to its end and gives its value of the type, or none. Throws what it threw, and
    /// `InvalidOperationException` for one that has run.
    Await(Box<Expression>, Option<Type>),
    /// Pauses the running call until the time sharp/runtime's clock reads has come.
    Wait(Box<Expression>),
    /// Pauses the running call until some call can go on. Gives `true`.
    Pause,
    /// Marks the `Async` as running, and throws `InvalidOperationException` for one that has run. Gives `true`.
    Begin(Box<Expression>),
    /// Runs a begun `Async` to its next pause, and gives whether it is at its end.
    Poll(Box<Expression>),
    /// Whether an `Async` at its end threw.
    Failed(Box<Expression>),
    /// The value of the type an `Async` at its end gave, or none. Throws what it threw.
    Taken(Box<Expression>, Option<Type>),
    /// Stops a paused `Async` where it stands, which runs its `finally` blocks. Gives `true`.
    Cancel(Box<Expression>),
    /// The `Async` of the first operand, once it keeps the object of the second, which [`Expression::Origin`] reads.
    Kept(Box<Expression>, Box<Expression>),
    /// The object [`Expression::Kept`] stored in an `Async`, or null where it stored none.
    Origin(Box<Expression>),
    /// Whether the paused body the local holds stands at a value.
    Valid(Local),
    /// The value of the type the paused body the local holds stands at.
    Current(Local, Type),
    /// A new exception of the type, with its message.
    Exception(Exception, Box<Expression>),
    /// The message of the exception, a `string`.
    ExceptionMessage(Box<Expression>),
    /// The exception, once it holds the second as the one that caused it.
    Caused(Box<Expression>, Box<Expression>),
    /// The exception that caused it, or null.
    ExceptionPrevious(Box<Expression>),
    /// The name of the exception's class, as PHP# writes it, a `string`.
    ExceptionClass(Box<Expression>),
    /// The one object that holds the statics of a class, whose fields are zero or null until they are set.
    Statics(ClassId),
    /// A new `List` of the values, each held as the element says.
    List(Element, Vec<Expression>),
    /// A value of the type as a value of any type.
    Boxed(Type, Box<Expression>),
    /// The value of any type as an object of one of the classes, which the name says, as PHP checks a class type. Any
    /// other value throws PHP's `TypeError`, whose message is the last part.
    Instance(Box<Expression>, Vec<ClassId>, Vec<u8>, Vec<u8>),
    InstanceOf(Box<Expression>, Box<Expression>),
    /// A new `List` of the elements of the first list, then of the second.
    ListJoin(Element, Box<Expression>, Box<Expression>),
    /// The `List` with its values of the type in the order the function gives, which takes the last expression's value and
    /// then two of the list's. It gives more than 0 where the second belongs before the first.
    Sorted(FunctionId, Type, Box<Expression>, Box<Expression>),
    /// The element of the list at the index, a value of the type. Throws for an index the list does not have.
    Index(Box<Expression>, Box<Expression>, Type),
    /// Replaces the element of the list the place holds at the index, and gives the new value. Throws for an index the
    /// list does not have.
    SetElement(Box<Place>, Box<Expression>, Box<Expression>),
    /// The element of the list at the index as a `T?` of the type, null for an index the list does not have.
    Find(Box<Expression>, Box<Expression>, Type),
    /// Null, as a value of the type.
    Null(Type),
    /// The value, which is not null, as a `T?` that is not counted.
    Some(Box<Expression>),
    /// The value a `T?` that is not counted holds, where the checker proved it is not null.
    Unwrap(Box<Expression>),
    /// Whether a `T?` is null.
    IsNull(Box<Expression>),
    /// A `List`, `Map` or `Set` as a value of any type: the PHP array of the shape, as sharp/runtime's `sharp_box`
    /// reads it.
    Collected(Vec<u8>, Box<Expression>),
    /// Reads a value of any type into the collection of the shape, as sharp/runtime's `sharp_parse` does, and gives
    /// whether every part fit. The first local then holds the collection, and the second else the problems of each part.
    Parsed(Vec<u8>, Box<Expression>, Local, Local),
    /// Whether a value of any type is a value of the type: a `bool`, an `int`, a `float` or a `string`.
    IsKind(Type, Box<Expression>),
    /// Whether a value of any type is an object of one of the classes.
    IsOf(Vec<ClassId>, Box<Expression>),
    /// Whether the exception is there and holds one of the tags.
    ThrownIs(Vec<u64>, Box<Expression>),
    /// A value of any type as the type it is, which a test or the checker proved.
    Unboxed(Type, Box<Expression>),
    /// A new `Map` or `Set` of the keys of the type, each with its value for a `Map`, which `counted` says is counted.
    /// Here, and in each operation on one, the type of a key in a table of [`Type::Packed`] is that type of the table.
    Table {
        key: Type,
        values: Element,
        entries: Vec<(Expression, Option<Expression>)>,
    },
    /// The value of the key, of the first type, in the `Map`, as a `T?` of the second type.
    Lookup(Box<Expression>, Box<Expression>, Type, Type),
    /// Whether the `Map` or the `Set` has the key, of the type.
    Has(Box<Expression>, Box<Expression>, Type),
    /// Adds or replaces a key, of the type, of the `Map` or the `Set` the place holds. Gives the value for a `Map`, and
    /// whether the key is new for a `Set`, which has none.
    Put(Box<Place>, Box<Expression>, Option<Box<Expression>>, Type),
    /// Removes the key, of the type, from the `Map` or the `Set` the place holds, and gives whether it had it.
    Remove(Box<Place>, Box<Expression>, Type),
    /// The value of the key, of the type, in the `Map` the place holds, or of the index of the `List`, which leaves null
    /// there where nobody else holds that one. It is a `T?` of the last type, whose values are counted.
    Take(Box<Place>, Box<Expression>, Option<Type>, Type),
    /// How many entries the `Map` or the `Set` has.
    Size(Box<Expression>),
    /// How many places a `Map` or a `Set` keeps entries at, those of removed ones among them.
    Places(Box<Expression>),
    /// Whether the entry at the place was removed.
    IsGone(Box<Expression>, Box<Expression>, Option<Pack>),
    /// The key at the place, of the type, and the value, of a table that has an entry there.
    EntryKey(Box<Expression>, Box<Expression>, Type, Option<Pack>),
    EntryValue(Box<Expression>, Box<Expression>, Type, Option<Pack>),
    /// The `List` of the keys, of the type, of the `Map` or the `Set`.
    Keys(Box<Expression>, Type, Option<Pack>),
    /// The `List` of the values, of the type, of the `Map`.
    Values(Box<Expression>, Type, Option<Pack>),
    /// How many elements the list has.
    Count(Box<Expression>),
    /// The expression, which the source writes at the site.
    At(Site, Box<Expression>),
    /// The expression, which calls by name from PHP's code at the site. What it throws with no line of its own, as
    /// an `Error` the runtime raises has none, gets the site's.
    Called(Site, Box<Expression>),
    /// A text's call of its own function that leaves defaults to it, with how many arguments the source gives, which
    /// is what a trace lists.
    Gave(usize, Box<Expression>),
    IntToFloat(Box<Expression>),
    /// A PHP array of the values, each of any type.
    ArrayOf(Vec<Item>),
    /// The value of the key, or null.
    ArrayGet(Box<Expression>, Box<Expression>),
    ArrayIsset(Box<Expression>, Box<Expression>),
    ArrayCount(Box<Expression>),
    TextLength(Box<Expression>),
    /// PHP's cast of a value of any type to a type: the value `Checked` gave is the type's already.
    Cast(Type, Box<Expression>),
    /// An operator on two values of any type, which gives one.
    Mixed(MixedOperator, Box<Expression>, Box<Expression>),
    /// PHP's check of a value of any type against the declared types the mask names, as sharp/runtime's
    /// `sharp_mixed_check` reads it, with the message of its `TypeError`. A script's check also names the classes an
    /// object may be of, joined by `|`, where the type takes no other object.
    Checked(u64, Box<Expression>, Vec<u8>, Vec<u8>),
    FloatToInt(Box<Expression>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unary {
    /// Throws `OverflowException` for the smallest `int`.
    NegateInt,
    NegateFloat,
    Not,
    BitwiseNot,
    /// The square root of a `float`.
    SquareRoot,
}

/// The `int` forms of `Add`, `Subtract`, `Multiply`, `Divide` and `Remainder` throw on a result no `int` holds, and on
/// a division by zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    /// `<=>` of two `int`s: -1, 0 or 1.
    Compare,
    /// `**` of two `int`s.
    Power,
    BitwiseAnd,
    BitwiseOr,
    BitwiseXor,
    ShiftLeft,
    ShiftRight,
}

/// PHP's operators on values of any type, in the order sharp/runtime's `sharp_mixed_operator` numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixedOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Identical,
    NotIdentical,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    BitwiseAnd,
    BitwiseOr,
    BitwiseXor,
    ShiftLeft,
    ShiftRight,
    /// `~` of the first value. The second is not read.
    BitwiseNot,
    Compare,
    Power,
}
