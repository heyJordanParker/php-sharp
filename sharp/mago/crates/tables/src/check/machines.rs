//! Spec section 20.2: a machine is a value that moves between its cases, and it changes by its moves alone.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::Name;
use crate::declarations::Access;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::Shape;
use crate::types::TypeId;

/// The graph of one machine, each case by the class it runs as.
struct Graph {
    cases: Vec<(u32, bool)>,
    /// The cases each entry point gives, and its name.
    entries: Vec<(Name, Vec<u32>)>,
    /// The name of each move, the cases it moves from and those it gives.
    moves: Vec<(Name, Vec<u32>, Vec<u32>)>,
}

impl Graph {
    /// The cases `start` names and every case a move reaches from one of them.
    fn reachable(&self, mut reached: Vec<u32>) -> Vec<u32> {
        let mut next = 0;
        while let Some(&case) = reached.get(next) {
            next += 1;
            for (_, _, to) in self.moves.iter().filter(|(_, from, _)| from.contains(&case)) {
                for &to in to {
                    if !reached.contains(&to) {
                        reached.push(to);
                    }
                }
            }
        }

        reached
    }
}

impl Checker<'_> {
    fn is_machine(&self, class: u32) -> bool {
        let declared = &self.declarations.classes[class as usize];

        declared.kind == NodeKind::Enum
            && (declared.at.file as usize) < self.tables.files.len()
            && self.child(declared.at, NodeKind::Keyword).is_some()
    }

    /// The machine whose value `of` holds: the machine itself, or the machine of a case of it.
    fn machine_of(&self, of: TypeId) -> Option<u32> {
        match self.types.shape(of) {
            Shape::Union => self.types.all[of as usize].arguments.iter().find_map(|&one| self.machine_of(one)),
            Shape::Class => {
                let class = self.types.all[of as usize].key;
                let declared = &self.declarations.classes[class as usize];
                let machine = if declared.kind == NodeKind::EnumCase { declared.outer } else { class };

                self.is_machine(machine).then_some(machine)
            }
            _ => None,
        }
    }

    /// The cases a value of `of` may be.
    fn cases_held(&self, of: TypeId, graph: &Graph, held: &mut Vec<u32>) {
        match self.types.shape(of) {
            Shape::Union => {
                for &one in &self.types.all[of as usize].arguments {
                    self.cases_held(one, graph, held);
                }
            }
            Shape::Class => {
                let class = self.types.all[of as usize].key;
                if graph.cases.iter().any(|&(case, _)| case == class) {
                    held.push(class);
                } else {
                    held.extend(graph.cases.iter().map(|&(case, _)| case));
                }
            }
            _ => {}
        }
    }

    fn graph(&mut self, machine: u32) -> Graph {
        let mut all: Vec<u32> = self.declarations.classes[machine as usize].members.values().copied().collect();
        all.sort_unstable();
        let mut cases = Vec::new();
        for &member in &all {
            if self.declarations.members[member as usize].sort != Sort::Case {
                continue;
            }
            if let Some(case) = self.case_class(machine, member) {
                let last = self.modified(self.declarations.classes[case as usize].at, b"final");
                cases.push((case, last));
            }
        }
        let mut graph = Graph { cases, entries: Vec::new(), moves: Vec::new() };
        let unfinished: Vec<u32> = graph.cases.iter().filter(|&&(_, last)| !last).map(|&(case, _)| case).collect();
        let mut methods: Vec<(u32, Vec<u32>)> = all.iter().map(|&member| (member, unfinished.clone())).collect();
        for &(case, _) in &graph.cases {
            let mut own: Vec<u32> = self.declarations.classes[case as usize].members.values().copied().collect();
            own.sort_unstable();
            methods.extend(own.into_iter().map(|member| (member, vec![case])));
        }
        for (member, from) in methods {
            let declared = &self.declarations.members[member as usize];
            let (sort, name, is_static) = (declared.sort, declared.name, declared.is_static);
            if sort != Sort::Method {
                continue;
            }
            let returned = self.value_of(member);
            let mut to = Vec::new();
            if self.machine_of(returned) == Some(machine) {
                self.cases_held(returned, &graph, &mut to);
            }
            if to.is_empty() {
                continue;
            }
            if !is_static {
                graph.moves.push((name, from, to));
            } else if self.declarations.members[member as usize].class == machine {
                graph.entries.push((name, to));
            }
        }
        graph
    }

    /// Refuses each case of a machine no entry point or move reaches, one with no move out that isn't `final`, a
    /// `final` one with a move, and one that reaches no `final` case when the machine has one.
    pub(super) fn machines(&mut self) {
        for class in 1..self.declarations.classes.len() as u32 {
            if !self.is_machine(class) {
                continue;
            }
            let graph = self.graph(class);
            let reached = graph.reachable(graph.entries.iter().flat_map(|(_, to)| to.iter().copied()).collect());
            let ends = graph.cases.iter().any(|&(_, last)| last);
            for &(case, last) in &graph.cases {
                let moved = graph.moves.iter().any(|(_, from, _)| from.contains(&case));
                let stuck = ends && !graph.reachable(vec![case]).iter().any(|&one| graph.cases.contains(&(one, true)));
                let at = self.declarations.classes[case as usize].at;
                let end = self.tables.files[at.file as usize][at.row as usize].end;
                let named = (at.row + 1..end)
                    .map(|row| At { file: at.file, row })
                    .find(|&one| self.kind(one) == NodeKind::LocalIdentifier)
                    .unwrap_or(at);
                if last == moved || (!last && moved && stuck) {
                    self.found("invalid-machine", named);
                }
                if !reached.contains(&case) {
                    self.found("invalid-machine", named);
                }
            }
        }
        self.machine_properties();
    }

    /// Refuses each property that holds a machine and may change other than by a move: one whose `set` isn't
    /// `private`, whose initial value is no entry point, or that a constructor parameter gives.
    fn machine_properties(&mut self) {
        for class in 1..self.declarations.classes.len() as u32 {
            let declared = &self.declarations.classes[class as usize];
            let (kind, at) = (declared.kind, declared.at);
            if kind != NodeKind::Class || at.file as usize >= self.tables.files.len() || self.library(at.file) {
                continue;
            }
            let mut members: Vec<u32> = declared.members.values().copied().collect();
            members.sort_unstable();
            for member in members {
                self.machine_property(member);
            }
        }
    }

    fn machine_property(&mut self, member: u32) {
        let declared = &self.declarations.members[member as usize];
        let (sort, at, set, private, field) =
            (declared.sort, declared.at, declared.set, declared.private, declared.field);
        if sort != Sort::Property || at.file as usize >= self.tables.files.len() {
            return;
        }
        let held = self.value_of(member);
        let Some(machine) = self.machine_of(held) else {
            return;
        };
        let promoted = self.kind(at) == NodeKind::FunctionLikeParameter;
        let first = if promoted { Some(at) } else { self.parts(at).first().copied() };
        let Some(first) = first else {
            return;
        };
        let rows = &self.tables.files[at.file as usize];
        let end = rows[first.row as usize].end;
        let hooks =
            (first.row + 1..end).find(|&row| self.kind(At { file: at.file, row }) == NodeKind::PropertyHookList);
        // A computed property stores nothing.
        if !field && !promoted && hooks.is_none() {
            return;
        }
        let closed = if field {
            private
        } else {
            set == Access::Private && self.member_written(at) && !self.member_modified(at, b"readonly")
        };
        let named = if promoted { at } else { self.named_property(first).unwrap_or(at) };
        if !closed {
            self.found("invalid-machine", named);
        }
        let initial = if field {
            let item = (first.row + 1..end)
                .map(|row| At { file: at.file, row })
                .find(|&one| self.kind(one) == NodeKind::PropertyConcreteItem);
            item.and_then(|one| self.parts(one).get(1).copied())
        } else {
            let after = hooks.map_or(end, |row| self.tables.files[at.file as usize][row as usize].end);
            self.parts(first).into_iter().find(|&one| one.row >= after && self.kind(one) != NodeKind::Hint)
        };
        match initial {
            Some(value) if !promoted => {
                if !self.calls_entry(machine, value) {
                    self.found("invalid-machine", value);
                }
            }
            _ if promoted => self.found("invalid-machine", named),
            _ => {}
        }
    }

    /// The name of the method `value` calls on `machine` itself, as `open` in `Status.open()`.
    fn machine_call(&mut self, machine: u32, value: At) -> Option<Name> {
        if self.kind(value) != NodeKind::MethodCall {
            return None;
        }
        let parts = self.parts(value);
        let (&object, &called) = (parts.first()?, parts.get(1)?);
        let full = match self.kind(object) {
            NodeKind::Identifier => self.name(object),
            NodeKind::ConstantAccess => self.name(*self.parts(object).first()?),
            _ => return None,
        };

        (self.class_named(full, object) == Some(machine)).then(|| self.name(called))
    }

    fn calls_entry(&mut self, machine: u32, value: At) -> bool {
        let Some(called) = self.machine_call(machine, value) else {
            return false;
        };

        self.graph(machine).entries.iter().any(|&(name, _)| name == called)
    }

    /// Refuses the write of `value` to `target`, which holds a value of `declared`, when it is no move of the value
    /// the target holds.
    pub(super) fn machine_write(&mut self, target: At, value: At, declared: TypeId) {
        let Some(machine) = self.machine_of(declared) else {
            return;
        };
        let graph = self.graph(machine);
        if self.kind(value) == NodeKind::MethodCall
            && let Some(&object) = self.parts(value).first()
            && let Some(&called) = self.parts(value).get(1)
            && graph.moves.iter().any(|&(name, _, _)| name == self.name(called))
            && self.holds_value_of(object, target)
        {
            return;
        }
        // A case built here is refused where it is built.
        if let Some(called) = self.machine_call(machine, value) {
            let full = self.declarations.classes[machine as usize].name;
            let case = [self.text(full), b"\\", self.text(called)].concat();
            let case = self.tables.names.intern(&case);
            if self.declarations.by_name.contains_key(&case) {
                return;
            }
        }
        if self.effects.building && self.calls_entry(machine, value) {
            return;
        }
        self.found("invalid-machine", value);
    }

    /// Refuses the value an initializer of `at` gives the property `called`, which holds a value of `declared`: `new`
    /// starts a machine with an entry point, and `with` changes it by a move of the value it copies.
    pub(super) fn machine_initialized(&mut self, at: At, called: Name, value: At, declared: TypeId) {
        let Some(machine) = self.machine_of(declared) else {
            return;
        };
        if self.kind(at) == NodeKind::Instantiation {
            if !self.calls_entry(machine, value) {
                self.found("invalid-machine", value);
            }

            return;
        }
        let graph = self.graph(machine);
        if self.kind(value) == NodeKind::MethodCall
            && let Some(&object) = self.parts(value).first()
            && let Some(&moved) = self.parts(value).get(1)
            && graph.moves.iter().any(|&(name, _, _)| name == self.name(moved))
            && let Some(&copied) = self.parts(at).first()
        {
            let holder = self.read(object).and_then(|local| self.locals[local].tested).unwrap_or(object);
            let parts = self.parts(holder);
            if self.kind(holder) == NodeKind::PropertyAccess
                && let &[of, property] = parts.as_slice()
                && self.same(of, copied)
                && self.name(property) == called
            {
                return;
            }
        }
        self.found("invalid-machine", value);
    }

    /// Whether `receiver` holds the value of `place`: it is `place`, or a name a pattern bound from `place`.
    fn holds_value_of(&mut self, receiver: At, place: At) -> bool {
        if self.same(receiver, place) {
            return true;
        }

        self.read(receiver).and_then(|local| self.locals[local].tested).is_some_and(|tested| self.same(tested, place))
    }

    /// Whether a value of `of`, a machine's, may be a case that lacks the move or the property `called`.
    pub(super) fn lacks_case(&mut self, of: TypeId, called: Name, moving: bool) -> bool {
        let Some(machine) = self.machine_of(of) else {
            return false;
        };
        let graph = self.graph(machine);
        let from: Vec<u32> = if moving {
            graph
                .moves
                .iter()
                .filter(|&&(name, _, _)| name == called)
                .flat_map(|(_, from, _)| from.iter().copied())
                .collect()
        } else {
            graph
                .cases
                .iter()
                .map(|&(case, _)| case)
                .filter(|&case| {
                    self.declarations.classes[case as usize]
                        .members
                        .get(&called)
                        .is_some_and(|&one| self.declarations.members[one as usize].sort == Sort::Property)
                })
                .collect()
        };
        let mut held = Vec::new();
        self.cases_held(of, &graph, &mut held);

        !from.is_empty() && held.iter().any(|case| !from.contains(case))
    }

    /// Refuses at `at` the case `called` of the machine of `of` built outside the machine.
    pub(super) fn case_built(&mut self, of: TypeId, called: Name, at: At) {
        let Some(machine) = self.machine_of(of) else {
            return;
        };
        let case = self.declarations.classes[machine as usize]
            .members
            .get(&called)
            .is_some_and(|&one| self.declarations.members[one as usize].sort == Sort::Case);
        let inside = self.class == machine || self.declarations.classes[self.class as usize].outer == machine;
        if case && !inside {
            self.found("invalid-machine", at);
        }
    }
}
