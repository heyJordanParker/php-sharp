//! A project's check reads the app and never runs it, so a build compiles the check's own files alone: each place a
//! file of an extension host would load a class of the app is the error `check-runs-the-app`.

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Enum;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Inheritance;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::Interface;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::Program;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::walker::Walker;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;

/// The folder of the project's packages, whose classes a check may run.
const PACKAGES: &[u8] = b"vendor/";

/// Refuses each place the analyzed file, one of an extension host's, runs a class of the app.
pub(crate) fn check_runs_app(context: &mut Context<'_, '_>, program: &Program<'_>) {
    let file = String::from_utf8_lossy(&context.source_file.name);
    if !context.settings.extension_host_files.iter().any(|held| *held == file) {
        return;
    }

    let mut runs: Vec<(Span, String)> = Vec::new();
    AppUses.walk_program(program, &mut Uses { context, runs: &mut runs });
    for (at, ran) in runs {
        context.collector.report_with_code(
            IssueCode::CheckRunsTheApp,
            Issue::error(format!("This check runs `{ran}`. A check reads the app and never runs it."))
                .with_annotation(Annotation::primary(at).with_message("The app's code would run here."))
                .with_help(format!(
                    "Name it, as in `nameof({ran})`, or move it to a package that the app and the check both use."
                )),
        );
    }
}

struct Uses<'walk, 'ctx, 'arena> {
    context: &'walk Context<'ctx, 'arena>,
    runs: &'walk mut Vec<(Span, String)>,
}

impl Uses<'_, '_, '_> {
    /// Whether the class `name` resolves to is the app's own: a file of the project holds it, outside the packages and
    /// the hosts' folders.
    fn is_of_the_app<T>(&self, name: &T) -> bool
    where
        T: HasSpan,
    {
        let codebase = self.context.codebase;
        let Some(class) = codebase.get_class_like(word(self.context.resolved_names.get(name))) else {
            return false;
        };
        let Some(file) = codebase.file_name(class.span.file_id) else {
            return false;
        };
        let file = String::from_utf8_lossy(file.as_bytes());

        !file.as_bytes().starts_with(PACKAGES)
            && !self.context.settings.project_packages.iter().any(|folder| file.starts_with(folder.as_str()))
            && !self.context.settings.extension_host_files.iter().any(|held| *held == file)
    }

    /// Records `class`, or its `member`, when an expression that names it runs it.
    fn run(&mut self, at: Span, class: &Expression<'_>, member: Option<&[u8]>) {
        let (written, ran) = match class {
            Expression::Identifier(name) => (name.value(), self.is_of_the_app(name)),
            Expression::ConstantAccess(access) => (access.name.value(), self.is_of_the_app(&access.name)),
            Expression::GenericClass(generic) => return self.run(at, generic.class, member),
            _ => return,
        };
        if !ran {
            return;
        }
        let mut name = String::from_utf8_lossy(written).into_owned();
        if let Some(member) = member {
            name.push('.');
            name.push_str(&String::from_utf8_lossy(member));
        }
        self.runs.push((at, name));
    }

    fn header(&mut self, inheritance: Option<&Inheritance<'_>>) {
        for parent in inheritance.into_iter().flat_map(Inheritance::names) {
            if self.is_of_the_app(&parent) {
                let name = self.context.resolved_names.get(&parent);
                let short = name.rsplit(|byte| *byte == b'\\').next().unwrap_or(name);
                self.runs.push((parent.span(), String::from_utf8_lossy(short).into_owned()));
            }
        }
    }
}

struct AppUses;

impl<'ast, 'arena> Walker<'ast, 'arena, Uses<'_, '_, 'arena>> for AppUses {
    fn walk_in_instantiation(&self, instantiation: &'ast Instantiation<'arena>, uses: &mut Uses<'_, '_, 'arena>) {
        uses.run(instantiation.span(), instantiation.class, None);
    }

    fn walk_in_property_access(&self, access: &'ast PropertyAccess<'arena>, uses: &mut Uses<'_, '_, 'arena>) {
        let (Some(class), ClassLikeMemberSelector::Identifier(member)) =
            (uses.context.resolved_names.static_property_class(access), &access.property)
        else {
            return;
        };
        if uses.is_of_the_app(&class.name) {
            let name = format!(
                "{}.{}",
                String::from_utf8_lossy(class.name.value()),
                String::from_utf8_lossy(member.value)
            );
            uses.runs.push((access.span(), name));
        }
    }

    fn walk_in_method_call(&self, call: &'ast MethodCall<'arena>, uses: &mut Uses<'_, '_, 'arena>) {
        let ClassLikeMemberSelector::Identifier(method) = &call.method else {
            return;
        };
        // A `Class<T>` of the app gives its name, and every other member of it loads the class.
        if let Expression::TypeOf(type_of) = call.object
            && let Hint::Identifier(name) = &type_of.r#type
            && method.value != b"name"
            && uses.is_of_the_app(name)
        {
            let ran = format!(
                "typeof({}).{}",
                String::from_utf8_lossy(name.value()),
                String::from_utf8_lossy(method.value)
            );
            uses.runs.push((call.span(), ran));

            return;
        }
        if let Some(class) = uses.context.resolved_names.static_call_class(call)
            && uses.is_of_the_app(&class.name)
        {
            let name = format!(
                "{}.{}",
                String::from_utf8_lossy(class.name.value()),
                String::from_utf8_lossy(method.value)
            );
            uses.runs.push((call.span(), name));
        }
    }

    fn walk_in_class(&self, class: &'ast Class<'arena>, uses: &mut Uses<'_, '_, 'arena>) {
        uses.header(class.inheritance.as_ref());
    }

    fn walk_in_interface(&self, interface: &'ast Interface<'arena>, uses: &mut Uses<'_, '_, 'arena>) {
        uses.header(interface.inheritance.as_ref());
    }

    fn walk_in_enum(&self, r#enum: &'ast Enum<'arena>, uses: &mut Uses<'_, '_, 'arena>) {
        uses.header(r#enum.inheritance.as_ref());
    }
}
