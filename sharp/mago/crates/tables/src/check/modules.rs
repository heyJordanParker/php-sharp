//! The modules of a project, spec sections 23 and 32: what each binds, what the container then builds, and which
//! namespaces import which.

use mago_hash::{HashMap, HashSet};
use mago_syntax::cst::NodeKind;

use crate::Place;
use crate::declarations::At;
use crate::types::{ANY, Shape, TypeId};

use super::Checker;

#[derive(Clone, PartialEq, Eq)]
enum Kind {
    Base,
    Environment(Vec<u8>),
    Test,
}

struct Module {
    at: At,
    kind: Kind,
    /// The namespace it serves, in lowercase.
    space: Vec<u8>,
    bindings: Vec<Binding>,
}

struct Binding {
    at: At,
    lifetime: Lifetime,
    /// None when its type names what nothing declares.
    service: Option<TypeId>,
    target: Option<u32>,
    value: Value,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lifetime {
    Transient,
    Scoped,
    Singleton,
}

enum Value {
    Class(Option<u32>, At),
    Classes(Vec<(Option<u32>, At)>),
    Expression,
}

/// A binding by its module and its number there.
type Node = (usize, usize);

/// What the container builds for a binding: a class, if it builds one, and the bindings that serve what it takes.
struct Built {
    class: Option<u32>,
    served: Vec<Node>,
}

/// What a constructor or a binding's lambda takes: its type, or none when nothing is written, and its row.
type Taken = (Option<TypeId>, Option<At>);

struct Walk<'services> {
    /// The modules whose bindings come before the base ones.
    overrides: &'services [usize],
    own: Option<usize>,
    start: Node,
    bindings: Vec<Node>,
    seen: HashSet<(Node, bool, bool)>,
    cycle: Option<Node>,
    captive: Option<Node>,
    owner: Option<Node>,
}

#[derive(Default)]
pub(super) struct Modules {
    all: Vec<Module>,
    /// Each call of plain PHP, with what it gives.
    returned: Vec<(At, TypeId)>,
    /// Each `Tenants.run`, with the tenant it takes.
    tenants: Vec<(At, TypeId)>,
    built: HashMap<(Node, Vec<usize>), std::rc::Rc<[Built]>>,
}

impl Checker<'_> {
    /// Checks every module, and every class the container builds with no binding.
    pub(super) fn modules(&mut self) {
        self.read_modules();
        for number in 0..self.modules.all.len() {
            if !self.library(self.modules.all[number].at.file) {
                self.module(number);
            }
        }
        for class in 1..self.declarations.classes.len() as u32 {
            self.built_unbound(class);
        }
        self.import_cycles();
        self.bound_from_plain();
        self.tenant_runs();
    }

    /// Notes that the call at `at` of plain PHP gives `value`.
    pub(super) fn plain_call(&mut self, at: At, value: TypeId) {
        self.modules.returned.push((at, value));
    }

    /// Notes that the `Tenants.run` at `at` takes the tenant `tenant`.
    pub(super) fn tenant_run(&mut self, at: At, tenant: TypeId) {
        self.modules.tenants.push((at, tenant));
    }

    /// Refuses a plain PHP call that gives a class a module binds, which reaches code through the container alone.
    fn bound_from_plain(&mut self) {
        for (at, value) in std::mem::take(&mut self.modules.returned) {
            let given = if self.types.shape(value) == Shape::Union {
                self.types.all[value as usize].arguments.to_vec()
            } else {
                vec![value]
            };
            let refused = !self.library(at.file)
                && given.into_iter().filter(|&one| self.types.shape(one) == Shape::Class).any(|one| {
                    let key = self.types.all[one as usize].key;
                    let plain = self.declarations.classes[key as usize].at.file as usize >= self.tables.files.len();
                    let bound = self.modules.all.iter().any(|module| {
                        module.kind != Kind::Test && module.bindings.iter().any(|b| b.service == Some(one))
                    });
                    // A binding's own lambda adapts a plain class to the service it binds.
                    let adapted = plain
                        && self.modules.all.iter().flat_map(|module| &module.bindings).any(|binding| {
                            let held = binding.at;

                            binding.service == Some(one)
                                && matches!(binding.value, Value::Expression)
                                && held.file == at.file
                                && held.row <= at.row
                                && at.row < self.tables.files[held.file as usize][held.row as usize].end
                        });

                    bound && !adapted
                });
            if refused {
                self.found_once("invalid-binding", at);
            }
        }
    }

    /// Refuses a `Tenants.run` of a tenant whose store no module binds.
    fn tenant_runs(&mut self) {
        for (at, tenant) in std::mem::take(&mut self.modules.tenants) {
            let served = self.modules.all.iter().any(|module| {
                module.bindings.iter().any(|one| one.service.and_then(|one| self.served_tenant(one)) == Some(tenant))
            });
            if !served && self.types.shape(tenant) == Shape::Class {
                self.found_once("invalid-binding", at);
            }
        }
    }

    fn read_modules(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            let Some(environment) = self.tables.module_files.get(file as usize).cloned() else {
                continue;
            };
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) == NodeKind::Module
                    && let Some(module) = self.read_module(at, environment.as_deref())
                {
                    self.modules.all.push(module);
                }
            }
        }
    }

    fn read_module(&mut self, at: At, environment: Option<&[u8]>) -> Option<Module> {
        let parent = self.child(at, NodeKind::ModuleParent).and_then(|one| self.child(one, NodeKind::Identifier));
        let kind = match (parent, environment) {
            (None, Some([])) => Kind::Base,
            (Some(_), Some(name)) if !name.is_empty() => Kind::Environment(name.to_vec()),
            (Some(_), None) => Kind::Test,
            _ => return None,
        };
        let space = match parent {
            Some(parent) => Some(self.name(parent)),
            None => self.declarations.namespaces.get(&at.file).copied(),
        };
        let space = space.map_or_else(Vec::new, |one| self.text(one).to_ascii_lowercase());
        let mut bindings = Vec::new();
        for member in self.parts(at) {
            if self.kind(member) == NodeKind::ModuleMember
                && let Some(written) = self.child(member, NodeKind::Binding)
            {
                bindings.push(self.read_binding(written));
            }
        }

        Some(Module { at, kind, space, bindings })
    }

    fn read_binding(&mut self, at: At) -> Binding {
        let lifetime = match self.text(self.name(at)) {
            b"singleton" => Lifetime::Singleton,
            b"scoped" => Lifetime::Scoped,
            _ => Lifetime::Transient,
        };
        let service = self.child(at, NodeKind::Hint).map(|hint| self.hint(hint, 0, u32::MAX));
        if service == Some(ANY)
            && let Some(named) = self.child(at, NodeKind::Hint).and_then(|one| self.child(one, NodeKind::Identifier))
        {
            self.bound_name(named);
        }
        let service = service.filter(|&one| !self.types.is_any(one));
        let target = self.child(at, NodeKind::BindingTarget).and_then(|one| self.child(one, NodeKind::Identifier));
        let target = target.and_then(|named| self.bound_class(named));
        let parts = self.child(at, NodeKind::BindingValue).map(|one| self.parts(one)).unwrap_or_default();
        let value = match parts.first().map(|&one| (self.kind(one), one)) {
            Some((NodeKind::Identifier, named)) => {
                let name = self.name(named);
                Value::Class(self.class_named(name, named), named)
            }
            Some((NodeKind::BindingClasses, list)) => Value::Classes(
                self.parts(list)
                    .into_iter()
                    .filter(|&one| self.kind(one) == NodeKind::Identifier)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|named| {
                        let name = self.name(named);
                        (self.class_named(name, named), named)
                    })
                    .collect(),
            ),
            _ => Value::Expression,
        };

        Binding { at, lifetime, service, target, value }
    }

    /// Refuses the name `named` of a service that nothing declares.
    fn bound_name(&mut self, named: At) {
        let name = self.name(named);
        if self.class_named(name, named).is_none() {
            self.found_over("non-existent-class-like", named);
        }
    }

    /// The class `named` names, which is refused when nothing declares one.
    fn bound_class(&mut self, named: At) -> Option<u32> {
        let name = self.name(named);
        let found = self.class_named(name, named);
        let class = found.filter(|&one| self.declarations.classes[one as usize].kind == NodeKind::Class);
        if class.is_none() {
            self.found_over("non-existent-class-like", named);
        }

        found
    }

    fn module(&mut self, number: usize) {
        let at = self.modules.all[number].at;
        let kind = self.modules.all[number].kind.clone();
        if kind == Kind::Test && !self.holds_test(at.file) {
            self.found("invalid-binding", at);
        }
        let mut bound: Vec<(TypeId, Option<u32>)> = Vec::new();
        for one in 0..self.modules.all[number].bindings.len() {
            self.binding_of(number, one, &kind, &mut bound);
        }
        self.walk_module(number, &kind);
        if kind == Kind::Base {
            self.listed_namespaces(at);
        }
    }

    fn binding_of(&mut self, number: usize, one: usize, kind: &Kind, bound: &mut Vec<(TypeId, Option<u32>)>) {
        let binding = &self.modules.all[number].bindings[one];
        let (at, target, service) = (binding.at, binding.target, binding.service);
        let Some(service) = service else {
            return;
        };
        if *kind == Kind::Test {
            self.test_binding(at, service, target);
        }
        if self.binds_migrations(at) {
            return;
        }
        let key = (service, target);
        if bound.contains(&key) {
            self.found("invalid-binding", at);
        } else {
            bound.push(key);
            self.bound_twice(number, at, key);
        }
        if self.dispatcher(service) {
            self.app_dispatcher(number, at);
        }
        self.tenant_binding(number, at, service);
        let values = match &self.modules.all[number].bindings[one].value {
            Value::Class(class, value) => vec![(*class, *value)],
            Value::Classes(values) => values.clone(),
            Value::Expression => {
                let space = self.modules.all[number].space.clone();
                for (taken, _) in self.lambda_takes(at) {
                    if self.missing(&space, None, taken, &self.before_base(number)) {
                        self.found("missing-service", at);
                    }
                }
                return;
            }
        };
        let service = if matches!(self.modules.all[number].bindings[one].value, Value::Classes(_)) {
            if self.types.shape(service) != Shape::List {
                return self.found("invalid-binding", at);
            }
            self.types.argument(service, 0)
        } else {
            service
        };
        for (class, value) in values {
            let Some(class) = class else {
                self.found_over("non-existent-class-like", value);
                continue;
            };
            let instance = self.instance(class);
            if !self.buildable(class) || !self.fits(instance, service) {
                self.found("invalid-binding", value);
                continue;
            }
            let listed = self.library_class(class, at).then(|| self.modules.all[number].space.clone());
            self.takes_services(class, listed, &self.before_base(number), value);
        }
    }

    /// Reports each parameter of `class`'s constructor no binding serves, at `at`.
    fn takes_services(&mut self, class: u32, listed: Option<Vec<u8>>, overrides: &[usize], at: At) {
        let space = listed.unwrap_or_else(|| self.class_space(class));
        for (taken, _) in self.constructor_takes(class) {
            if self.missing(&space, Some(class), taken, overrides) {
                self.found("missing-service", at);
            }
        }
    }

    /// The modules that come before the base ones for the module `number`.
    fn before_base(&self, number: usize) -> Vec<usize> {
        match &self.modules.all[number].kind {
            Kind::Base => Vec::new(),
            kind @ Kind::Environment(_) => {
                (0..self.modules.all.len()).filter(|&other| self.modules.all[other].kind == *kind).collect()
            }
            Kind::Test => vec![number],
        }
    }

    fn class_space(&self, class: u32) -> Vec<u8> {
        let name = self.text(self.declarations.classes[class as usize].name);

        name.iter().rposition(|&byte| byte == b'\\').map_or_else(Vec::new, |end| name[..end].to_ascii_lowercase())
    }

    /// Whether `class` is a library's and the module at `at` an app's, so that the app's module serves it.
    fn library_class(&self, class: u32, at: At) -> bool {
        let file = self.declarations.classes[class as usize].at.file as usize;
        let outside = |file: usize| self.tables.places.get(file).is_none_or(|&place| place == Place::Outside);

        outside(file) && !outside(at.file as usize)
    }

    fn buildable(&self, class: u32) -> bool {
        let declared = &self.declarations.classes[class as usize];
        let at = declared.at;

        declared.kind == NodeKind::Class
            && if (at.file as usize) < self.tables.files.len() {
                !self.modified(at, b"abstract")
            } else {
                !self.outside_abstract(class)
            }
    }

    fn constructor_takes(&mut self, class: u32) -> Vec<Taken> {
        let sharp = (self.declarations.classes[class as usize].at.file as usize) < self.tables.files.len();
        let called = if sharp {
            let name = self.declarations.classes[class as usize].name;
            self.short_name(name)
        } else {
            self.tables.names.intern(b"__construct")
        };
        let instance = self.instance(class);
        let Some((constructor, _)) = self.find(instance, called) else {
            return Vec::new();
        };
        let count = self.declarations.members[constructor as usize].parameters.len();

        (0..count)
            .map(|slot| {
                let taken = self.parameter_of(constructor, slot);
                let parameter = &self.declarations.members[constructor as usize].parameters[slot];

                ((parameter.hint.is_some() || !self.types.is_any(taken)).then_some(taken), parameter.hint)
            })
            .collect()
    }

    fn lambda_takes(&mut self, binding: At) -> Vec<Taken> {
        let Some(list) = self.child(binding, NodeKind::FunctionLikeParameterList) else {
            return Vec::new();
        };

        self.parts(list)
            .into_iter()
            .map(|parameter| {
                let hint = self.child(parameter, NodeKind::Hint);
                (hint.map(|hint| self.hint(hint, 0, u32::MAX)), hint)
            })
            .collect()
    }

    /// Whether a service is one object, or a collection of them.
    fn service(&self, of: TypeId) -> bool {
        match self.types.shape(of) {
            Shape::Class => true,
            Shape::List | Shape::Map | Shape::Set => {
                self.types.all[of as usize].arguments.iter().any(|&one| self.service(one))
            }
            _ => false,
        }
    }

    /// Whether no module gives what is taken: nothing that can be bound, or nothing bound.
    fn missing(&self, space: &[u8], requester: Option<u32>, taken: Option<TypeId>, overrides: &[usize]) -> bool {
        match taken {
            None => true,
            // A type nothing declares is refused where it is written.
            Some(ANY) => false,
            Some(taken) => !self.service(taken) || self.serving(space, taken, requester, overrides).is_none(),
        }
    }

    /// The binding that serves `service` to `requester`, a class of the namespace `space`.
    fn serving(&self, space: &[u8], service: TypeId, requester: Option<u32>, overrides: &[usize]) -> Option<Node> {
        let found = |number: usize| {
            let bindings = &self.modules.all[number].bindings;
            let of = |target: Option<u32>| {
                bindings.iter().position(|one| one.service == Some(service) && one.target == target)
            };

            requester.and_then(|one| of(Some(one))).or_else(|| of(None)).map(|one| (number, one))
        };
        let mut tested = overrides.iter().copied().filter(|&one| self.modules.all[one].kind == Kind::Test);
        if let Some(node) = tested.find_map(found) {
            return Some(node);
        }
        let reached = |number: &usize| self.modules.all[*number].kind == Kind::Base;
        // The namespace and each above it, and last the standard library's.
        let namespaces = std::iter::successors(Some(space), |one| {
            (!one.is_empty()).then(|| &one[..one.iter().rposition(|&byte| byte == b'\\').unwrap_or(0)])
        });
        namespaces.chain([b"sharp".as_slice()]).find_map(|at| {
            let mut near = overrides
                .iter()
                .copied()
                .filter(|one| !reached(one))
                .chain((0..self.modules.all.len()).filter(reached))
                .filter(|&one| self.modules.all[one].kind != Kind::Test && self.modules.all[one].space == at);

            near.find_map(found)
        })
    }

    fn built_by(&mut self, node: Node, overrides: &[usize]) -> std::rc::Rc<[Built]> {
        if let Some(built) = self.modules.built.get(&(node, overrides.to_vec())) {
            return std::rc::Rc::clone(built);
        }
        let module = &self.modules.all[node.0];
        let (space, at) = (module.space.clone(), module.at);
        let classes = match &module.bindings[node.1].value {
            Value::Class(class, _) => vec![*class],
            Value::Classes(values) => values.iter().map(|one| one.0).collect(),
            Value::Expression => Vec::new(),
        };
        let lambda = matches!(module.bindings[node.1].value, Value::Expression);
        let binding = module.bindings[node.1].at;
        let mut built = Vec::new();
        if lambda {
            let taken = self.lambda_takes(binding);
            let served = self.served(&space, None, &taken, overrides);
            built.push(Built { class: None, served });
        }
        for class in classes.into_iter().flatten() {
            let listed = self.library_class(class, at);
            let from = if listed { space.clone() } else { self.class_space(class) };
            let taken = self.constructor_takes(class);
            let served = self.served(&from, Some(class), &taken, overrides);
            built.push(Built { class: Some(class), served });
        }
        let built: std::rc::Rc<[Built]> = built.into();
        self.modules.built.insert((node, overrides.to_vec()), std::rc::Rc::clone(&built));

        built
    }

    fn served(&self, space: &[u8], requester: Option<u32>, taken: &[Taken], overrides: &[usize]) -> Vec<Node> {
        taken
            .iter()
            .filter_map(|one| one.0.filter(|&of| !self.types.is_any(of)))
            .filter_map(|of| self.serving(space, of, requester, overrides))
            .collect()
    }

    /// Refuses a service that needs itself, a singleton that holds a scoped one, and an owner of a `Disposable` one.
    fn walk_module(&mut self, number: usize, kind: &Kind) {
        let overrides = self.before_base(number);
        let own = (*kind != Kind::Base).then_some(number);
        let mut starts: Vec<Node> = (0..self.modules.all[number].bindings.len()).map(|one| (number, one)).collect();
        if *kind != Kind::Base {
            for base in 0..self.modules.all.len() {
                if self.modules.all[base].kind != Kind::Base {
                    continue;
                }
                for one in 0..self.modules.all[base].bindings.len() {
                    let binding = &self.modules.all[base].bindings[one];
                    let Some(service) = binding.service else {
                        continue;
                    };
                    let space = self.modules.all[base].space.clone();
                    if self.serving(&space, service, binding.target, &overrides) == Some((base, one)) {
                        starts.push((base, one));
                    }
                }
            }
        }
        let mut reported: Vec<(&'static str, Node)> = Vec::new();
        for start in starts {
            let mut walk = Walk {
                overrides: &overrides,
                own,
                start,
                bindings: vec![start],
                seen: HashSet::default(),
                cycle: None,
                captive: None,
                owner: None,
            };
            let held = self.lifetime(start) == Lifetime::Singleton;
            self.visit_parameters(&mut walk, start, held);
            for (code, node) in
                [("service-cycle", walk.cycle), ("captive-service", walk.captive), ("unowned-disposable", walk.owner)]
            {
                if let Some(node) = node
                    && !reported.contains(&(code, node))
                {
                    reported.push((code, node));
                    let at = self.modules.all[node.0].bindings[node.1].at;
                    self.found(code, at);
                }
            }
        }
    }

    fn lifetime(&self, node: Node) -> Lifetime {
        self.modules.all[node.0].bindings[node.1].lifetime
    }

    /// Where a walk reports what it reached: at the binding of the module walked that is nearest to it.
    fn reported_at(walk: &Walk<'_>, reached: Option<Node>) -> Option<Node> {
        let Some(own) = walk.own else {
            return Some(walk.start);
        };

        reached.into_iter().chain(walk.bindings.iter().rev().copied()).find(|node| node.0 == own)
    }

    fn visit_parameters(&mut self, walk: &mut Walk<'_>, node: Node, held: bool) {
        for built in self.built_by(node, walk.overrides).iter() {
            for &served in &built.served {
                if let Some(class) = built.class
                    && walk.owner.is_none()
                    && self.owns_undisposed(class, served)
                    && let Some(at) = Self::reported_at(walk, Some(served))
                {
                    walk.owner = Some(at);
                }
                self.visit(walk, served, held);
            }
        }
    }

    fn visit(&mut self, walk: &mut Walk<'_>, node: Node, held: bool) {
        if node == walk.start {
            if walk.cycle.is_none() {
                walk.cycle = Self::reported_at(walk, None);
            }
            return;
        }
        let lifetime = self.lifetime(node);
        if held
            && lifetime == Lifetime::Scoped
            && walk.captive.is_none()
            && let Some(at) = Self::reported_at(walk, Some(node))
        {
            walk.captive = Some(at);
        }
        let held = held && lifetime != Lifetime::Singleton;
        if walk.seen.insert((node, held, Self::reported_at(walk, None).is_some())) {
            walk.bindings.push(node);
            self.visit_parameters(walk, node, held);
            walk.bindings.pop();
        }
    }

    fn disposable(&mut self, class: u32) -> bool {
        std::iter::once(class)
            .chain(self.ancestors(class))
            .any(|one| self.text(self.declarations.classes[one as usize].name) == b"Sharp\\Disposable")
    }

    fn owns_undisposed(&mut self, class: u32, served: Node) -> bool {
        let binding = &self.modules.all[served.0].bindings[served.1];
        let (lifetime, service) = (binding.lifetime, binding.service);

        lifetime == Lifetime::Transient
            && service.is_some_and(|one| {
                self.types.shape(one) == Shape::Class && self.disposable(self.types.all[one as usize].key)
            })
            && !self.disposable(class)
    }

    /// Whether the file `file` declares a test class, spec section 32.
    fn holds_test(&mut self, file: u32) -> bool {
        self.tables.places.get(file as usize) == Some(&Place::Tests)
            && (1..self.declarations.classes.len() as u32).any(|class| {
                self.declarations.classes[class as usize].at.file == file
                    && self.buildable(class)
                    && self.test_class(class)
            })
    }

    /// Whether a method of `class`, or of a class above it, is marked `[Test]`.
    pub(super) fn test_class(&mut self, class: u32) -> bool {
        let mut classes = self.parents(class);
        classes.push(class);
        let attributes: Vec<At> = classes
            .into_iter()
            .flat_map(|one| self.declarations.classes[one as usize].members.values())
            .flat_map(|&member| self.declarations.members[member as usize].attributes())
            .copied()
            .collect();

        self.has_attribute(&attributes, b"Test")
    }

    /// The classes the container builds with no binding: a program, a test class and a listener.
    fn built_unbound(&mut self, class: u32) {
        let declared = &self.declarations.classes[class as usize];
        let (kind, at) = (declared.kind, declared.at);
        if kind != NodeKind::Class || self.tables.places.get(at.file as usize).is_none_or(|&one| one == Place::Outside)
        {
            return;
        }
        let main = self.tables.names.intern(b"main");
        let members = &self.declarations.classes[class as usize].members;
        let program = members.contains_key(&main);
        let listener = members
            .values()
            .any(|&member| self.child(self.declarations.members[member as usize].at, NodeKind::On).is_some());
        for _ in 0..usize::from(program) + usize::from(listener) {
            self.takes_of_built(class, &[]);
        }
        if self.buildable(class) && self.test_class(class) {
            let overrides: Vec<usize> = (0..self.modules.all.len())
                .filter(|&one| {
                    let module = &self.modules.all[one];
                    module.kind == Kind::Test && module.at.file == at.file
                })
                .collect();
            self.takes_of_built(class, &overrides);
        }
    }

    fn takes_of_built(&mut self, class: u32, overrides: &[usize]) {
        let space = self.class_space(class);
        let at = self.declarations.classes[class as usize].at;
        for (taken, written) in self.constructor_takes(class) {
            if self.missing(&space, Some(class), taken, overrides) {
                self.found_once("missing-service", written.unwrap_or(at));
            }
        }
    }

    /// Refuses a test's binding that replaces a service that is no effect.
    fn test_binding(&mut self, at: At, service: TypeId, target: Option<u32>) {
        if self.types.shape(service) != Shape::Class {
            return;
        }
        let served = self.types.all[service as usize].key;
        if self.is_effect_class(served) || self.dispatcher(service) {
            return;
        }
        let replaced = self.modules.all.iter().any(|module| {
            module.kind != Kind::Test
                && module.bindings.iter().any(|base| base.service == Some(service) && base.target == target)
        });
        if replaced {
            self.found("test-replaces-non-effect", at);
        }
    }

    fn dispatcher(&self, service: TypeId) -> bool {
        self.types.shape(service) == Shape::Class
            && self.text(self.declarations.classes[self.types.all[service as usize].key as usize].name)
                == b"Sharp\\Dispatcher"
    }

    /// Refuses a binding another module of the same namespace and kind has too.
    fn bound_twice(&mut self, number: usize, at: At, key: (TypeId, Option<u32>)) {
        let module = &self.modules.all[number];
        let twice = module.kind != Kind::Test
            && self.modules.all.iter().any(|other| {
                other.at.file != at.file
                    && other.space == module.space
                    && other.kind == module.kind
                    && other.bindings.iter().any(|one| one.service == Some(key.0) && one.target == key.1)
            });
        if twice {
            self.found("invalid-binding", at);
        }
    }

    fn project_module(&self, module: &Module) -> bool {
        let at = module.at;

        self.tables.places[at.file as usize] != Place::Outside && !self.library(at.file)
    }

    /// Refuses a binding of the dispatcher outside the app's top module.
    fn app_dispatcher(&mut self, number: usize, at: At) {
        let module = &self.modules.all[number];
        if module.kind == Kind::Test || !self.project_module(module) {
            return;
        }
        let parts = |space: &[u8]| space.split(|&byte| byte == b'\\').count();
        let binding: Vec<&[u8]> = self
            .modules
            .all
            .iter()
            .filter(|other| other.kind != Kind::Test && self.project_module(other))
            .filter(|other| other.bindings.iter().any(|one| one.service.is_some_and(|one| self.dispatcher(one))))
            .map(|other| other.space.as_slice())
            .collect();
        let fewest = binding.iter().map(|space| parts(space)).min();
        let mut top: Vec<&[u8]> = binding.into_iter().filter(|space| Some(parts(space)) == fewest).collect();
        top.sort_unstable();
        top.dedup();
        if top != [module.space.as_slice()] {
            self.found("invalid-binding", at);
        }
    }

    /// The tenant a binding of a `TenantStore` serves.
    fn served_tenant(&self, service: TypeId) -> Option<TypeId> {
        if self.types.shape(service) != Shape::Class {
            return None;
        }
        let found = &self.types.all[service as usize];
        let name = self.text(self.declarations.classes[found.key as usize].name);

        (name == b"Sharp\\Net\\TenantStore").then(|| found.arguments.first().copied()).flatten()
    }

    fn tenant_binding(&mut self, number: usize, at: At, service: TypeId) {
        let module = &self.modules.all[number];
        if !self.project_module(module) {
            return;
        }
        let stores: Vec<(usize, At, TypeId)> = (0..self.modules.all.len())
            .filter(|&other| self.project_module(&self.modules.all[other]))
            .flat_map(|other| self.modules.all[other].bindings.iter().map(move |one| (other, one)))
            .filter_map(|(other, one)| {
                one.service.and_then(|service| self.served_tenant(service)).map(|tenant| (other, one.at, tenant))
            })
            .collect();
        let refused = match self.served_tenant(service) {
            None => stores.iter().any(|store| store.2 == service),
            Some(tenant) => {
                stores.iter().any(|store| store.2 != tenant)
                    || stores.iter().any(|store| {
                        store.1 != at
                            && (store.0 == number
                                || (module.kind == Kind::Base && self.modules.all[store.0].kind == Kind::Base))
                    })
            }
        };
        if refused {
            self.found("invalid-binding", at);
        }
    }

    /// Refuses a namespace a module's `imports` line lists that is none, or that a list above leaves out.
    fn listed_namespaces(&mut self, module: At) {
        if self.library(module.file) {
            return;
        }
        for named in self.import_line(module) {
            let written = self.text(self.name(named)).to_vec();
            if !self.namespace_given(&written) {
                self.found("non-existent-use-import", named);
            } else if self.list_refuses(module.file, &written) {
                self.found("unlisted-import", named);
            }
        }
    }

    /// The names on the `imports` line of the module at `module`.
    fn import_line(&self, module: At) -> Vec<At> {
        self.parts(module)
            .into_iter()
            .filter(|&member| self.kind(member) == NodeKind::ModuleMember)
            .filter_map(|member| self.child(member, NodeKind::Imports))
            .flat_map(|imports| self.parts(imports))
            .filter(|&one| self.kind(one) == NodeKind::Identifier)
            .collect()
    }

    /// Whether `written` is a namespace that code declares or an `extern` line gives.
    fn namespace_given(&mut self, written: &[u8]) -> bool {
        let prefix = [written, b"\\"].concat();
        let declared = self.declarations.namespaces.values().any(|&one| {
            let one = self.tables.names.text(one);
            one.eq_ignore_ascii_case(written)
                || (one.len() > prefix.len() && one[..prefix.len()].eq_ignore_ascii_case(&prefix))
        });
        if declared || !self.plain.holders(written).is_empty() || self.externed_namespace(written) {
            return true;
        }
        self.load_functions();

        self.prelude.function_likes.map().keys().any(|(class, function)| {
            let function = function.as_bytes();
            class.is_empty() && function.len() > prefix.len() && function[..prefix.len()].eq_ignore_ascii_case(&prefix)
        })
    }

    /// Whether a module's `imports` line leaves `name` out of what code of the file `file` imports.
    pub(super) fn list_refuses(&self, file: u32, name: &[u8]) -> bool {
        let within = |name: &[u8], space: &[u8]| {
            space.is_empty()
                || (name.len() >= space.len()
                    && name[..space.len()].eq_ignore_ascii_case(space)
                    && matches!(name.get(space.len()), None | Some(b'\\')))
        };
        if self.tables.places.get(file as usize) == Some(&Place::Tests) || within(name, b"Sharp") {
            return false;
        }
        let own = self.declarations.namespaces.get(&file).map_or_else(Vec::new, |&one| self.text(one).to_vec());
        let listing: Vec<(Vec<u8>, Vec<At>)> = self
            .modules
            .all
            .iter()
            .filter(|module| module.kind == Kind::Base && within(&own, &module.space))
            .map(|module| (module.space.clone(), self.import_line(module.at)))
            .filter(|(_, listed)| !listed.is_empty())
            .collect();

        listing.iter().any(|(space, listed)| {
            !within(name, space) && !listed.iter().any(|&one| within(name, self.text(self.name(one))))
        })
    }

    /// Refuses each import that closes a cycle between namespaces, spec section 23.
    fn import_cycles(&mut self) {
        let mut edges: Vec<(Vec<u8>, Vec<u8>, At)> = Vec::new();
        for (at, full) in self.declarations.imported.clone() {
            let file = at.file;
            if self.library(file)
                || !matches!(
                    self.tables.places.get(file as usize),
                    Some(Place::Project | Place::WebEntry | Place::Migrations)
                )
            {
                continue;
            }
            let Some(&own) = self.declarations.namespaces.get(&file) else {
                continue;
            };
            let own = self.text(own).to_ascii_lowercase();
            let name = self.text(full).to_ascii_lowercase();
            if name.starts_with(b"sharp\\") {
                continue;
            }
            let parent = name.iter().rposition(|&byte| byte == b'\\').map_or(0, |end| end);
            let declared = self.declarations.by_name.contains_key(&full) || self.outside_class(full).is_some();
            let written = self.text(full).to_vec();
            let target = if !declared && self.namespace_given(&written) { name } else { name[..parent].to_vec() };
            if target != own {
                edges.push((own, target, at));
            }
        }
        for one in 0..edges.len() {
            let (own, target) = (&edges[one].0, &edges[one].1);
            let mut reached: HashSet<&[u8]> = HashSet::default();
            let mut pending: Vec<&[u8]> = vec![target];
            let mut closes = false;
            while let Some(space) = pending.pop() {
                if space == own {
                    closes = true;
                    break;
                }
                if reached.insert(space) {
                    pending.extend(edges.iter().filter(|edge| edge.0 == space).map(|edge| edge.1.as_slice()));
                }
            }
            if closes {
                self.found("import-cycle", edges[one].2);
            }
        }
    }
}
