//! One class for all cases of an enum with data, whose objects can be held as their fields as any small struct's can.
//!
//! Each case is a class of its own, so no class says what a value of the enum holds. The one made here has a place for
//! the number of the case and one for each field of each case, where two cases share a place that no object can stand
//! in. It is what Rust's and Swift's enums are. No code makes an object of it: `flat.rs` writes it in the place of the
//! cases where a value stays in the program's own code, and leaves the cases as they are anywhere else.
//!
//! A value of an enum with no data is the number of its case there, where nothing reads what the case holds.

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::flat::is_followed;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// How the name of the class of all cases of an enum ends.
pub(crate) const WHOLE: &[u8] = b"::whole";

/// The enums with data, by what one class for each of them needs.
#[derive(Debug, Default)]
pub(crate) struct Sums {
    /// The class of all cases, by the class of each case.
    of: HashMap<usize, usize>,
    /// The place of each field of each case in that class.
    places: HashMap<(usize, usize), usize>,
    /// The enums with no data.
    numbered: HashSet<usize>,
    /// The classes of the numbers of their cases.
    numbers: HashSet<usize>,
    /// The constructor of each case, as one of that class.
    pub(crate) constructors: HashMap<usize, FunctionId>,
}

impl Sums {
    /// The class of the enum whose case the class is, or the class itself.
    pub(crate) fn whole(&self, class: usize) -> usize {
        self.of.get(&class).copied().unwrap_or(class)
    }

    /// Whether both are cases of one enum.
    pub(crate) fn are_of_one(&self, one: usize, other: usize) -> bool {
        self.of.get(&one).is_some_and(|whole| self.of.get(&other) == Some(whole))
    }

    pub(crate) fn is_case(&self, class: usize) -> bool {
        self.of.contains_key(&class)
    }

    /// Whether the class is an enum with no data.
    pub(crate) fn is_numbered(&self, class: usize) -> bool {
        self.numbered.contains(&class)
    }

    /// Whether the class is of the number of an enum's case, which is 1 for the first and never 0.
    pub(crate) fn is_number(&self, class: usize) -> bool {
        self.numbers.contains(&class)
    }

    /// Where the field of the class stands in the class of the enum, or in the class itself.
    pub(crate) fn place(&self, class: usize, field: usize) -> usize {
        self.places.get(&(class, field)).copied().unwrap_or(field)
    }

    /// Each case and field, with the class of the enum and the field's place there.
    pub(crate) fn fields(&self) -> Vec<[usize; 4]> {
        let place = |(&(class, field), &place): (&(usize, usize), &usize)| [class, field, self.whole(class), place];

        self.places.iter().map(place).collect()
    }
}

/// Adds the class of each enum with data whose cases can be held as their fields, and its constructors.
pub(crate) fn sums(program: &mut Program) -> Sums {
    let mut sums = Sums::default();
    let mut enums: HashMap<usize, Vec<usize>> = HashMap::default();
    for (index, class) in program.classes.iter().enumerate() {
        if let Some(of) = class.case_of {
            enums.entry(of).or_default().push(index);
        }
    }
    let mut enums: Vec<_> = enums.into_iter().collect();
    enums.sort_unstable();
    for (_, cases) in enums {
        let is_plain = |class: &Class| {
            class.exception.is_none()
                && class.late.is_empty()
                && class.fields.first() == Some(&Type::Int)
                && !class.fields.contains(&Type::Mixed)
        };
        if cases.iter().all(|&case| is_plain(&program.classes[case])) {
            let whole = program.classes.len();
            let class = whole_of(&program.classes, &cases, &mut sums.places);
            program.classes.push(class);
            sums.of.extend(cases.into_iter().map(|case| (case, whole)));
        }
    }
    for index in 0..program.classes.len() {
        let class = &program.classes[index];
        if !class.cases.is_empty() && class.case_of.is_none() && class.exception.is_none() && class.late.is_empty() {
            let whole =
                Class { fields: vec![Type::Int], ..whole_of(&program.classes, &[index], &mut HashMap::default()) };
            sums.of.insert(index, program.classes.len());
            sums.numbered.insert(index);
            sums.numbers.insert(program.classes.len());
            program.classes.push(whole);
        }
    }
    if sums.of.is_empty() {
        return sums;
    }
    let mut made = HashSet::default();
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::New(class, constructor, _)) = node
                && sums.is_case(class.0)
            {
                made.insert(constructor.0);
            }
        });
    }
    let mut made: Vec<_> = made.into_iter().collect();
    made.sort_unstable();
    for constructor in made {
        let mut function: Function = program.functions[constructor].clone();
        for statement in &mut function.body {
            parts(statement, &mut |child| put(child, &sums));
        }
        sums.constructors.insert(constructor, FunctionId(program.functions.len()));
        program.functions.push(function);
    }

    sums
}

/// The most cases with an object that each have a place of their own for it.
const APART: usize = 3;

/// The class with a place for the number of the case and for each field of each case. Two cases share the place of an
/// object only where there are many with one each, because what one of them needs an object for keeps the others too.
fn whole_of(classes: &[Class], cases: &[usize], places: &mut HashMap<(usize, usize), usize>) -> Class {
    let held = |case: usize| classes[case].fields.iter().skip(1).filter(|kind| is_followed(**kind)).count();
    let is_shared = cases.len() > APART && cases.iter().all(|&case| held(case) == 1);
    let mut fields = vec![Type::Int];
    for &case in cases {
        let mut taken = vec![0];
        for (field, &kind) in classes[case].fields.iter().enumerate() {
            if field == 0 {
                places.insert((case, 0), 0);
                continue;
            }
            let shared = (1..fields.len())
                .find(|at| !taken.contains(at) && fields[*at] == kind && (is_shared || !is_followed(kind)));
            let place = shared.unwrap_or_else(|| {
                fields.push(kind);

                fields.len() - 1
            });
            taken.push(place);
            places.insert((case, field), place);
        }
    }
    let one = &classes[cases[0]];

    Class {
        name: [one.name.as_slice(), WHOLE].concat(),
        fields,
        methods: vec![None; one.methods.len()],
        cases: Vec::new(),
        case_of: None,
        value: None,
        json: None,
        writes: None,
        keyed: None,
        cyclic: cases.iter().any(|&case| classes[case].cyclic),
        properties: Vec::new(),
        inherited: Vec::new(),
        parent: Vec::new(),
        above: Vec::new(),
        restricted: Vec::new(),
        signatures: Vec::new(),
        uses: Vec::new(),
        described: Vec::new(),
        ..one.clone()
    }
}

/// Has the constructor of a case write the fields of the class of its enum, on the object it is given.
fn put(child: Child<'_>, sums: &Sums) {
    let write = |class: &mut ClassId, field: &mut usize| {
        *field = sums.place(class.0, *field);
        *class = ClassId(sums.whole(class.0));
    };
    match child {
        Child::Expression(expression) => {
            match expression {
                Expression::Field(object, class, field) | Expression::SetField(object, class, field, _)
                    if is_this(object) =>
                {
                    write(class, field);
                }
                _ => {}
            }
            children(expression, &mut |child| put(child, sums));
        }
        Child::Place(Place::Field(object, class, field)) => {
            if is_this(object) {
                write(class, field);
            }
            put(Child::Expression(object), sums);
        }
        Child::Place(Place::Element(outer, index)) => {
            put(Child::Place(outer), sums);
            put(Child::Expression(index), sums);
        }
        Child::Place(Place::Local(_)) => {}
        Child::Statement(statement) => parts(statement, &mut |child| put(child, sums)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| put(child, sums));
            }
        }
    }
}

/// Whether the expression is the object a constructor is given.
fn is_this(object: &Expression) -> bool {
    match object {
        Expression::Local(local) => *local == Local(0),
        Expression::Assign(_, value) | Expression::At(_, value) => is_this(value),
        _ => false,
    }
}
