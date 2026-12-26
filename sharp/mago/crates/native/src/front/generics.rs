//! `Method.makeGenericMethod`, spec section 25, and the type arguments a program can give it. A program gets a class
//! value only for a type it names in a `typeof` or reads from a member, so each generic method is compiled for each of
//! those its bounds allow.

use mago_syntax::cst::Expression;

use super::Body;
use super::Concrete;
use super::DeclaredMethod;
use super::Front;
use super::Instance;
use super::Specialization;
use super::Tables;
use super::Unsupported;
use super::Use;
use super::attributes::answers_to;
use super::members::classes;
use super::members::thrown;
use super::methods::listed;
use super::reflect::by_text;
use super::type_of::type_text;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const GENERIC_METHOD: &str = "makeGenericMethod";
const METHOD_TYPE_PARAMETERS: &str = "methodTypeParameters";

impl<'program> Front<'program, '_> {
    /// `Internal.makeGenericMethod(declaring, name, given)`: the type arguments `given`, once each fits.
    pub(super) fn generic_method(
        &self,
        body: &mut Body<'_>,
        read: [&Expression<'program>; 3],
    ) -> Result<mir::Expression, Unsupported> {
        self.used.borrow_mut().insert(Specialization(Use::MakesGeneric));
        let [declaring, name, given] = read;
        let values =
            vec![self.expression(body, declaring)?, self.expression(body, name)?, self.expression(body, given)?];
        let function = match body.tables.reflection(GENERIC_METHOD) {
            Some(function) => function,
            None => self.generic_method_function(body.tables),
        };

        Ok(mir::Expression::Call(function, values))
    }

    /// `Internal.methodTypeParameters(declaring, name)`: each type parameter of the method, as `T : bound`.
    pub(super) fn method_type_parameters(
        &self,
        body: &mut Body<'_>,
        read: [&Expression<'program>; 2],
    ) -> Result<mir::Expression, Unsupported> {
        let [declaring, name] = read;
        let values = vec![self.expression(body, declaring)?, self.expression(body, name)?];
        let function = match body.tables.reflection(METHOD_TYPE_PARAMETERS) {
            Some(function) => function,
            None => method_type_parameters_function(body.tables),
        };

        Ok(mir::Expression::Call(function, values))
    }

    fn generic_method_function(&self, tables: &Tables) -> mir::FunctionId {
        let [declaring, name, given] = [0, 1, 2].map(mir::Local);
        let list = Type::List(Element::Counted);
        let text = |text: String| mir::Expression::Text(text.into_bytes());
        let count = || Box::new(mir::Expression::Count(Box::new(mir::Expression::Local(given))));
        let number = |value: usize| Box::new(mir::Expression::Int(i64::try_from(value).unwrap_or(i64::MAX)));
        let thrown = |message: Vec<mir::Expression>| {
            let message = Box::new(mir::Expression::Join(message));
            let error = mir::Expression::Exception(mir::Exception::Argument, message);

            mir::Expression::Throw(Box::new(error), list)
        };
        let unread = thrown(vec![text("`makeGenericMethod` of this method is not compiled yet.".to_owned())]);
        let mut arms = Vec::new();
        for (instance, held) in classes(tables) {
            let Some(methods) = listed(tables, &instance) else {
                continue;
            };
            let mut named = Vec::new();
            for (_, method) in methods {
                let Some(template) = tables.templates.get(&instance.class) else {
                    continue;
                };
                let Some(declared) = template.methods.iter().find(|declared| declared.name == method.name) else {
                    continue;
                };
                let dotted = String::from_utf8_lossy(&template.name).replace('\\', ".");
                let called = format!("{dotted}.{}", String::from_utf8_lossy(&method.name));
                let arity = declared.type_parameters.len();
                let plural = if arity == 1 { "" } else { "s" };
                let miscounted = thrown(vec![
                    text(format!("`{called}` takes {arity} type argument{plural}, and makeGenericMethod gave it ")),
                    mir::Expression::IntToText(count()),
                ]);
                let argument = |at: usize| {
                    let held = Box::new(mir::Expression::Local(given));

                    mir::Expression::Index(held, number(at), Type::Text)
                };
                let mut written = vec![text(format!("`{called}<"))];
                for at in 0..arity {
                    if at > 0 {
                        written.push(text(", ".to_owned()));
                    }
                    written.push(mir::Expression::Runtime("sharp_class_written", Type::Text, vec![argument(at)]));
                }
                written.push(text(format!(
                    ">` gives `{called}` type arguments outside the bounds of its type parameters"
                )));
                let mut found = mir::Expression::Local(given);
                for (at, fitting) in self.fitting_types(tables, declared).into_iter().enumerate() {
                    // None for a parameter that takes every type.
                    let Some(fitting) = fitting else {
                        continue;
                    };
                    let is = |fits: &Concrete| {
                        let fits = type_text(&tables.templates, &tables.interfaces, fits).unwrap_or_default();
                        let fits = Box::new(mir::Expression::Text(fits));

                        mir::Expression::Binary(mir::Binary::Equal, Type::Text, Box::new(argument(at)), fits)
                    };
                    let either = |left, right| mir::Expression::Or(Box::new(left), Box::new(right));
                    let fits = fitting.iter().map(is).reduce(either).unwrap_or(mir::Expression::Bool(false));
                    let refused = Box::new(thrown(written.clone()));
                    found = mir::Expression::Conditional(Box::new(fits), Box::new(found), refused);
                }
                let counted = mir::Expression::Binary(mir::Binary::Equal, Type::Int, count(), number(arity));
                let found = mir::Expression::Conditional(Box::new(counted), Box::new(found), Box::new(miscounted));
                named.push((method.name.clone(), found));
            }
            arms.push((held, by_text(named, name, &unread)));
        }
        let found = by_text(arms, declaring, &unread);
        let locals = vec![Type::Text, Type::Text, list];

        tables.reflecting(GENERIC_METHOD, 3, locals, list, found)
    }

    /// The types the program has that fit each type parameter of `declared`, or none for a parameter that takes every
    /// type.
    fn fitting_types(&self, tables: &Tables, declared: &DeclaredMethod) -> Vec<Option<Vec<Concrete>>> {
        let bounds = declared.bounds.iter().map(|bound| {
            let bound = bound.as_ref().and_then(|bound| bound.with(&[]))?;
            let spelled = type_text(&tables.templates, &tables.interfaces, &bound)?;
            if spelled == b"Any?" {
                return None;
            }
            let fits = |found: &&Concrete| {
                matches!(found, Concrete::Object(Instance { class, .. })
                    if answers_to(tables, class).contains(&spelled))
            };

            Some(tables.named.iter().filter(fits).cloned().collect())
        });

        bounds.collect()
    }

    /// Each list of type arguments `makeGenericMethod` can give `declared`.
    pub(super) fn type_arguments(&self, tables: &Tables, declared: &DeclaredMethod) -> Vec<Vec<Concrete>> {
        if !tables.makes_generic {
            return Vec::new();
        }
        let every: Vec<Concrete> = tables.named.iter().cloned().collect();
        let mut lists = vec![Vec::new()];
        for fitting in self.fitting_types(tables, declared) {
            let fitting = fitting.unwrap_or_else(|| every.clone());
            lists = lists
                .iter()
                .flat_map(|list: &Vec<Concrete>| {
                    fitting.iter().map(|found| {
                        let mut list = list.clone();
                        list.push(found.clone());

                        list
                    })
                })
                .collect();
        }

        lists
    }
}

fn method_type_parameters_function(tables: &Tables) -> mir::FunctionId {
    let [declaring, name] = [0, 1].map(mir::Local);
    let list = Type::List(Element::Counted);
    let texts = |texts: Vec<mir::Expression>| mir::Expression::List(Element::Counted, texts);
    let unread = thrown("`typeParameters` of this method is not compiled yet.", list);
    let mut arms = Vec::new();
    for (instance, held) in classes(tables) {
        let (Some(methods), Some(template)) = (listed(tables, &instance), tables.templates.get(&instance.class)) else {
            continue;
        };
        let mut named = Vec::new();
        for (_, method) in methods {
            let Some(declared) = template.methods.iter().find(|declared| declared.name == method.name) else {
                continue;
            };
            let parameters = declared.type_parameters.iter().zip(&declared.bounds).map(|(parameter, bound)| {
                let bound = bound.as_ref()?.with(&[])?;
                let spelled = type_text(&tables.templates, &tables.interfaces, &bound)?;

                Some(mir::Expression::Text([parameter.as_slice(), b" : ", &spelled].concat()))
            });
            let found = parameters.collect::<Option<Vec<_>>>().map_or_else(|| unread.clone(), texts);
            named.push((method.name.clone(), found));
        }
        arms.push((held, by_text(named, name, &unread)));
    }
    let found = by_text(arms, declaring, &unread);

    tables.reflecting(METHOD_TYPE_PARAMETERS, 2, vec![Type::Text, Type::Text], list, found)
}
