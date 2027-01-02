//! `map` and `filter` of a lambda over a list or a map, each told to the solver by what it holds.
//!
//! As a method that calls itself, each needs an induction for the least law of it, which the solver does not do. A `map`
//! is the list that holds, at each place, what the lambda gives of the item there. A `filter` is the list whose places
//! and the places of the items that pass are one to one, and a `filter` of a join is the join of two.

use super::*;

/// What a fold over a list builds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Map,
    Filter,
    /// A map of the entries of another whose value passes.
    FilterMap,
}

/// A fold of a lambda over a list, as its definition writes it.
#[derive(Clone)]
pub(crate) struct Over {
    name: String,
    shape: Shape,
    parameters: Vec<String>,
    item: String,
    /// What the lambda gives of the item: a value, or whether it passes, and either inside `Res` where it can throw.
    gives: Term,
    thrown: bool,
}

/// A lambda at the values one call passes it.
#[derive(Clone)]
pub(super) struct Lambda {
    name: String,
    captured: Vec<Ptr>,
    item: Ptr,
    gives: Ptr,
}

/// How a list was built, which says what a filter of it is.
#[derive(Clone)]
pub(super) enum Made {
    Unit(Ptr),
    Join(Ptr, Ptr),
    Filter(Ptr, Lambda),
}

/// A filter the open scopes tell the solver of: its list, whether an item passes, and what it holds.
#[derive(Clone)]
pub(super) struct Filtered {
    of: (Ptr, Ptr),
    item: Ptr,
    passes: Ptr,
    list: (Ptr, Ptr),
    /// What names how it moves the items.
    moves: Ptr,
    /// The names it is told of with.
    told_with: Vec<Vec<Ptr>>,
}

/// Two filters of one list.
#[derive(Clone)]
pub(super) struct Pair {
    /// The names it is told of with.
    pub(super) told_with: Vec<Vec<Ptr>>,
    /// That one keeps an item of the list and the other does not.
    pub(super) apart: Ptr,
    /// That they are one.
    pub(super) one: Ptr,
}

impl Over {
    /// The fold `command` defines, `(define-fun-rec name ((list …) (at Int) …) sort (ite past empty (let ((item …))
    /// step)))`, where it is one of the three shapes.
    pub(crate) fn of(command: &Term) -> Option<Over> {
        let [_, name, rows, _, body] = command.items()? else {
            return None;
        };
        let name = name.name().filter(|name| name.starts_with("t.lambda."))?;
        let [_, _, _, walked] = body.items()? else {
            return None;
        };
        let [head, bound, step] = walked.items()? else {
            return None;
        };
        let item = bound.items()?.first()?.items()?.first()?.name().filter(|_| head.name() == Some("let"))?;
        let thrown = step.head() == Some("match");
        // `(match gives (((ok test) (match rest (((ok rest) (ok next)) …))) …))`, a lambda that can throw.
        let arm = |step: &Term| step.items()?.get(2)?.items()?.first()?.items()?.get(1).cloned();
        let next = if thrown { arm(&arm(step)?)?.items()?.get(1)?.clone() } else { step.clone() };
        let (shape, gives) = match next.items()? {
            [join, unit, _] if join.name() == Some("seq.++") => (Shape::Map, unit.items()?.get(1)?),
            [ite, passes, kept, _] if ite.name() == Some("ite") => match kept.head()? {
                "seq.++" => (Shape::Filter, passes),
                "Map.mk" => (Shape::FilterMap, passes),
                _ => return None,
            },
            _ => return None,
        };
        let gives = if thrown { step.items()?.get(1)?.clone() } else { gives.clone() };
        let parameters =
            rows.items()?.iter().map(|row| Some(row.items()?.first()?.name()?.to_owned())).collect::<Option<_>>()?;

        Some(Over { name: name.to_owned(), shape, parameters, item: item.to_owned(), gives, thrown })
    }
}

impl Builder {
    /// The call `whole` of `over` with `arguments`, from its list's first place on.
    pub(super) fn over(&mut self, over: &Over, whole: &Term, arguments: &[Ptr]) -> Result<Ptr, String> {
        let first = if over.shape == Shape::FilterMap { 3 } else { 2 };
        let list = arguments[0];
        let element = self.element(self.sort_of(list))?;
        let captured = arguments[first..].to_vec();

        let outer = std::mem::take(&mut self.bound);
        for (name, value) in over.parameters[first..].iter().zip(&captured) {
            self.bind_name(name.clone(), *value);
        }
        let item = self.fresh(&over.item, element);
        self.bind_name(over.item.clone(), item);
        self.binders.push(item);
        let gives = self.term(&over.gives);
        self.binders.pop();
        self.bound = outer;
        let mut lambda = Lambda { name: over.name.clone(), captured, item, gives: gives? };

        let mut passed = None;
        if over.thrown {
            let given = lambda.gives;
            let sort = self.sort_of(given);
            let (ok, got) = self.result(sort)?;
            lambda.gives = self.app(got, &[given])?;
            let holds = self.app(ok, &[given])?;
            passed = Some(self.each(list, item, holds)?);
        }
        let built = match over.shape {
            Shape::Map => self.mapped(list, &lambda)?,
            Shape::Filter => self.filtered(list, &lambda)?,
            Shape::FilterMap => {
                let map = whole.items().and_then(|parts| parts.get(1)?.items()?.get(1)).cloned();
                let map = map.ok_or("a filter of no map")?;
                let map = self.term(&map)?;
                self.filtered_map(map, &lambda)?
            }
        };
        let Some(passed) = passed else {
            return Ok(built);
        };
        let of = self.sort_of(built);
        let named = self.named(of)?;
        let result = self.instance("Res", &[named], vec![of])?;
        let (made, thrown) = (self.found(result, "ok")?, self.found(result, "thrown")?);
        let (made, thrown) = (self.app(made.function, &[built])?, self.app(thrown.function, &[])?);
        self.made(self.either(passed, made, thrown), "a fold that can throw")
    }

    /// The test whether a result is a value, and the value it holds.
    fn result(&self, sort: Ptr) -> Result<(Ptr, Ptr), String> {
        let ok = self.found(sort, "ok")?.tester;
        let got = self.data.get(&sort).and_then(|data| data.accessors.get("got")).copied();

        Ok((ok, got.ok_or("a result with no value")?))
    }

    /// `term`, which is over `item`, of `value`.
    fn given(&self, term: Ptr, item: Ptr, value: Ptr) -> Ptr {
        // SAFETY: terms of this context, and a value of the sort of the constant it stands for.
        unsafe { Z3_substitute(self.c, term, 1, [item].as_ptr(), [value].as_ptr()) }
    }

    fn read(&self, array: Ptr, place: Ptr) -> Ptr {
        // SAFETY: an array of this context and a value of its domain.
        unsafe { Z3_mk_select(self.c, array, place) }
    }

    fn all(&self, claims: &[Ptr]) -> Ptr {
        // SAFETY: claims of this context.
        unsafe { Z3_mk_and(self.c, count(claims), claims.as_ptr()) }
    }

    fn implies(&self, known: Ptr, claim: Ptr) -> Ptr {
        // SAFETY: claims of this context.
        unsafe { Z3_mk_implies(self.c, known, claim) }
    }

    pub(super) fn equal(&self, left: Ptr, right: Ptr) -> Ptr {
        // SAFETY: two terms of one sort.
        unsafe { Z3_mk_eq(self.c, left, right) }
    }

    /// The places of a list a case holds to a few items, which the scope then holds it to.
    fn places_within(&mut self, length: Ptr) -> Option<Vec<Ptr>> {
        let most = i64::from(self.within?);
        // SAFETY: a length of this context, held to a number.
        self.limits.push(unsafe { Z3_mk_le(self.c, length, self.numeral(most)) });

        Some((0..most).map(|place| self.numeral(place)).collect())
    }

    /// Whether `holds`, which is over `item`, holds of each item of `list`.
    fn each(&mut self, list: Ptr, item: Ptr, holds: Ptr) -> Result<Ptr, String> {
        let (array, length) = (self.list_array(list)?, self.list_length(list)?);
        let claim = |builder: &Self, place: Ptr| {
            let held = builder.given(holds, item, builder.read(array, place));
            builder.implies(builder.in_range(place, length), held)
        };
        if let Some(places) = self.places_within(length) {
            let claims: Vec<Ptr> = places.into_iter().map(|place| claim(self, place)).collect();
            return Ok(self.all(&claims));
        }
        let place = self.fresh("list.at", self.sorts["Int"]);
        let body = claim(self, place);
        // SAFETY: a constant to bind and a claim of this context.
        let each = unsafe { Z3_mk_forall_const(self.c, 0, 1, [place].as_ptr(), 0, std::ptr::null(), body) };

        self.made(each, "what holds of each item")
    }

    /// The list of what `lambda` gives of each item of `list`.
    fn mapped(&mut self, list: Ptr, lambda: &Lambda) -> Result<Ptr, String> {
        let (array, length) = (self.list_array(list)?, self.list_length(list)?);
        let element = self.sort_of(lambda.gives);
        let sort = self.list_sort(element)?;
        if let Some(places) = self.places_within(length) {
            let mut held = self.junk_array(element);
            for place in places {
                let value = self.given(lambda.gives, lambda.item, self.read(array, place));
                let value = self.kept_inside(place, length, value);
                // SAFETY: an array, a place and an item of this context.
                held = unsafe { Z3_mk_store(self.c, held, place, value) };
            }
            return self.list_make(sort, held, length);
        }
        let place = self.fresh("list.at", self.sorts["Int"]);
        let value = self.given(lambda.gives, lambda.item, self.read(array, place));
        let value = self.kept_inside(place, length, value);
        let arguments = [&[array, length], lambda.captured.as_slice()].concat();
        let held = self.array_of(&format!("{}.map", lambda.name), &arguments, place, value, &[(array, None)])?;

        self.list_make(sort, held, length)
    }

    /// The list of the items of `list` that pass `lambda`.
    fn filtered(&mut self, list: Ptr, lambda: &Lambda) -> Result<Ptr, String> {
        let passes = |builder: &Self, item: Ptr| builder.given(lambda.gives, lambda.item, item);
        let (array, length, sort) = (self.list_array(list)?, self.list_length(list)?, self.sort_of(list));
        if let Some(places) = self.places_within(length) {
            let mut held = self.list_empty(sort)?;
            for place in places {
                let item = self.read(array, place);
                let more = self.list_push(held, item)?;
                let keeps = self.all(&[self.in_range(place, length), passes(self, item)]);
                held = self.either(keeps, more, held);
            }
            return Ok(held);
        }
        let built = match self.made_of.get(&list).cloned() {
            Some(Made::Unit(item)) => {
                let empty = self.list_empty(sort)?;
                self.either(passes(self, item), list, empty)
            }
            Some(Made::Join(first, second)) => {
                let (first, second) = (self.filtered(first, lambda)?, self.filtered(second, lambda)?);
                self.list_join(first, second)?
            }
            Some(Made::Filter(whole, before)) => {
                let item = lambda.item;
                let gives = self.all(&[self.given(before.gives, before.item, item), lambda.gives]);
                let captured = [before.captured.as_slice(), &lambda.captured].concat();
                let both = Lambda { name: format!("{}&{}", before.name, lambda.name), captured, item, gives };
                self.filtered(whole, &both)?
            }
            None => {
                let (items, size) = self.filter_of((array, length), lambda)?;
                let held = self.list_make(sort, items, size)?;
                self.made_of.insert(held, Made::Filter(list, lambda.clone()));
                held
            }
        };

        self.made(built, "a filter")
    }

    /// The items and the count of the filter by `lambda` of the list of `length` items `array` holds: functions of them,
    /// so the same filter of the same list is one, told to the solver by the place each item comes from, and the place
    /// each item that passes goes to.
    fn filter_of(&mut self, (array, length): (Ptr, Ptr), lambda: &Lambda) -> Result<(Ptr, Ptr), String> {
        let int = self.sorts["Int"];
        let arguments = [&[array, length], lambda.captured.as_slice()].concat();
        let domain: Vec<Ptr> = arguments.iter().map(|argument| self.sort_of(*argument)).collect();
        let of = |builder: &mut Self, part: &str, range: Ptr| {
            let symbol = builder.symbol(&format!("{}.filter.{part}", lambda.name));
            // SAFETY: sorts of this context.
            let function = unsafe { Z3_mk_func_decl(builder.c, symbol, count(&domain), domain.as_ptr(), range) };
            builder.app(function, &arguments)
        };
        let (items_of, size_of) = (of(self, "items", self.sort_of(array))?, of(self, "size", int)?);
        let told = |builder: &Self, made: Ptr| builder.stated.iter().find_map(|stated| stated.get(&made).copied());
        if let (Some(items), Some(size)) = (told(self, items_of), told(self, size_of)) {
            return Ok((items, size));
        }

        let names = self.around(items_of);
        let items = self.name_of("list.filter", &names, items_of)?;
        let size = self.name_of("list.filter.size", &names, size_of)?;
        let told_with = told_with(&names, &[items, size]);
        let outer = std::mem::replace(&mut self.telling, told_with.clone());
        self.state(&names, items, self.equal(items, items_of))?;
        self.state(&names, size, self.equal(size, size_of))?;
        let source = self.called_so("list.filter.of", &names, array)?;
        // The place an item comes from, and the place one goes to, as functions of a name for how the filter moves them:
        // two filters that keep the same items of a list have one. They are no functions of the arrays, since the solver
        // tries each two arrays a function takes as equal.
        // SAFETY: sorts of this context, and functions over them.
        let (move_of, from, to) = unsafe {
            let sort = Z3_mk_uninterpreted_sort(self.c, self.symbol("list.filter.moves"));
            let sorts: Vec<Ptr> = names.iter().map(|name| self.sort_of(*name)).collect();
            let move_of = c"list.filter.move".as_ptr();
            let domain = [sort, int];
            let over = |name: &str| Z3_mk_func_decl(self.c, self.symbol(name), 2, domain.as_ptr(), int);

            (
                Z3_mk_fresh_func_decl(self.c, move_of, count(&sorts), sorts.as_ptr(), sort),
                over("list.filter.from"),
                over("list.filter.to"),
            )
        };
        let moves = self.app(move_of, &names)?;
        let at = |builder: &mut Self, function: Ptr, place: Ptr| builder.app(function, &[moves, place]);
        // A filter that keeps as many items as its list holds keeps each where it was.
        let whole = self.equal(size, length);
        let stays = |builder: &Self, place: Ptr, moved: Ptr| builder.implies(whole, builder.equal(moved, place));
        let passes = |builder: &Self, item: Ptr| builder.given(lambda.gives, lambda.item, item);
        let zero = self.numeral(0);

        // SAFETY: counts of this context.
        let counted = unsafe { [Z3_mk_le(self.c, zero, size), Z3_mk_le(self.c, size, length)] };
        self.state(&names, size, self.all(&counted))?;

        // The places of the filter and the places of the items that pass are one to one. Every other place is too, which
        // no law asks, so each place is known to go back to where it comes from before it is known to be in a list.
        let place = self.fresh("list.at", int);
        let (held, comes) = (self.read(items, place), at(self, from, place)?);
        let back = at(self, to, comes)?;
        let junk = self.junk(self.sort_of(held));
        let item = self.read(source, comes);
        let kept = self.all(&[self.equal(held, item), self.in_range(comes, length), passes(self, item)]);
        let told_of =
            self.all(&[self.equal(back, place), self.either(self.in_range(place, size), kept, self.equal(held, junk))]);
        self.state(&[names.as_slice(), &[place]].concat(), held, told_of)?;
        // The first item is read by no law that asks only whether there is one.
        self.state(&names, size, self.given(told_of, place, zero))?;

        let (item, goes) = (self.read(source, place), at(self, to, place)?);
        let back = at(self, from, goes)?;
        let known = self.all(&[self.in_range(place, length), passes(self, item)]);
        let kept = self.all(&[self.in_range(goes, size), self.equal(self.read(items, goes), item)]);
        let told_of = self.all(&[self.equal(back, place), stays(self, place, goes), self.implies(known, kept)]);
        self.state(&[names.as_slice(), &[place]].concat(), item, told_of)?;

        if names.is_empty() {
            // A filter each item passes is its list, and two filters the same items of a list pass are one.
            let element = self.sort_of(held);
            let (sort, endless) = (self.list_sort(element)?, self.is_endless(element, 3));
            let make = |builder: &mut Self, (items, size): (Ptr, Ptr)| builder.list_make(sort, items, size);
            // SAFETY: a claim of this context.
            let every = unsafe { Z3_mk_true(self.c) };
            let whole = Filtered {
                of: (array, length),
                item: lambda.item,
                passes: every,
                list: (array, length),
                moves,
                told_with: Vec::new(),
            };
            let now = Filtered {
                of: (array, length),
                item: lambda.item,
                passes: lambda.gives,
                list: (items, size),
                moves,
                told_with: told_with.clone(),
            };
            let others: Vec<Filtered> = self
                .filters
                .iter()
                .flatten()
                .filter(|other| other.of == (array, length))
                .cloned()
                .chain([whole])
                .collect();
            for other in others {
                self.telling = [told_with.as_slice(), &other.told_with].concat();
                let (list, other_list) = (make(self, (items, size))?, make(self, other.list)?);
                let one = self.all(&[self.equal(list, other_list), self.equal(moves, other.moves)]);
                // Where they are two, an item of the list tells them apart.
                let place = self.name_of("list.filter.apart", &[], zero)?;
                let item = self.read(array, place);
                let same = self.equal(passes(self, item), self.given(other.passes, other.item, item));
                // SAFETY: a claim of this context.
                let apart = self.all(&[self.in_range(place, length), unsafe { Z3_mk_not(self.c, same) }]);
                if let Some(pairs) = self.pairs.last_mut() {
                    pairs.push(Pair { told_with: self.telling.clone(), apart, one });
                }
                if endless {
                    // The solver tries each two arrays as equal, and two that are hold as many items: what fills a list
                    // up can be a value none of its items is, where its sort has no end of them.
                    let alike = self.equal(items, other.list.0);
                    let one = self.all(&[self.equal(size, other.list.1), self.equal(moves, other.moves)]);
                    self.state(&[], items, self.implies(alike, one))?;
                }
            }
            if let Some(filters) = self.filters.last_mut() {
                filters.push(now);
            }
        }
        self.telling = outer;
        if let Some(stated) = self.stated.last_mut() {
            stated.extend([(items_of, items), (size_of, size)]);
        }

        Ok((items, size))
    }

    /// Whether `sort` has more values than any list holds, seen through at most `depth` fields.
    fn is_endless(&self, sort: Ptr, depth: usize) -> bool {
        let held = |field: &Ptr| {
            // SAFETY: a function of this context.
            let range = unsafe { Z3_get_range(self.c, *field) };
            self.is_endless(range, depth - 1)
        };

        sort == self.sorts["Int"]
            || sort == self.sorts["String"]
            || depth > 0 && self.data.get(&sort).is_some_and(|data| data.fields.values().flatten().any(held))
    }

    /// The map of the entries of `map` whose value passes `lambda`, its keys a filter of the map's.
    fn filtered_map(&mut self, map: Ptr, lambda: &Lambda) -> Result<Ptr, String> {
        let data = self.data.get(&self.sort_of(map)).ok_or("a map was expected")?;
        let part = |name: &str| data.accessors.get(name).copied().ok_or("a map with no parts");
        let (keys, at) = (part("Map.keys")?, part("Map.at")?);
        let make = data.constructors.get("Map.mk").map(|found| found.function).ok_or("a map with no constructor")?;
        let (keys, at) = (self.app(keys, &[map])?, self.app(at, &[map])?);
        // SAFETY: an array sort of this context.
        let range = unsafe { Z3_get_array_sort_range(self.c, self.sort_of(at)) };
        let (some, none) = (self.found(range, "some")?.tester, self.found(range, "none")?.function);
        let value = self.data.get(&range).and_then(|data| data.accessors.get("val")).copied();
        let value = value.ok_or("an option with no value")?;
        let none = self.app(none, &[])?;

        let key = self.fresh("map.key", self.element(self.sort_of(keys))?);
        let held = self.read(at, key);
        let item = self.app(value, &[held])?;
        let gives = self.given(lambda.gives, lambda.item, item);
        let captured = [lambda.captured.as_slice(), &[at]].concat();
        let by_key = Lambda { name: lambda.name.clone(), captured, item: key, gives };
        let kept = self.filtered(keys, &by_key)?;

        let is_held = self.app(some, &[held])?;
        let passing = self.either(self.all(&[is_held, gives]), held, none);
        let (array, length) = (self.list_array(keys)?, self.list_length(keys)?);
        let at = if let Some(places) = self.places_within(length) {
            let domain = self.sort_of(key);
            // SAFETY: a sort and a value of this context.
            let mut left = unsafe { Z3_mk_const_array(self.c, domain, none) };
            for place in places {
                let of = self.read(array, place);
                let entry =
                    self.either(self.in_range(place, length), self.given(passing, key, of), self.read(left, of));
                // SAFETY: an array, a key and an entry of this context.
                left = unsafe { Z3_mk_store(self.c, left, of, entry) };
            }
            left
        } else {
            let name = format!("{}.filter.at", lambda.name);
            self.array_of(&name, &by_key.captured, key, passing, &[(at, None)])?
        };

        self.app(make, &[kept, at])
    }
}
