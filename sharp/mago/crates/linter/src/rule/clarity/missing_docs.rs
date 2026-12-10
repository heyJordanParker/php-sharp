use indoc::indoc;
use regex::bytes::Regex;
use schemars::JsonSchema;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_syntax::comments::docblock::get_docblock_for_node;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::DirectVariable;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::Program;
use mago_syntax::cst::Property;
use mago_syntax::cst::Statement;

use crate::category::Category;
use crate::context::LintContext;
use crate::requirements::RuleRequirements;
use crate::rule::Config;
use crate::rule::LintRule;
use crate::rule_meta::RuleMeta;
use crate::settings::RuleSettings;

#[derive(Debug, Clone)]
pub struct MissingDocsRule {
    meta: &'static RuleMeta,
    cfg: MissingDocsConfig,
    exclusions: Box<CompiledExclusions>,
}

#[derive(Debug, Clone, Eq, PartialEq, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct MissingDocsConfig {
    pub level: Level,
    pub functions: bool,
    pub classes: bool,
    pub interfaces: bool,
    pub traits: bool,
    pub enums: bool,
    pub enum_cases: bool,
    pub constants: bool,
    pub statics: bool,
    pub methods: bool,
    pub properties: bool,
    /// Per-declaration-kind regular expressions that exempt matching names from
    /// requiring a docblock. A declaration is exempt only when *every* name it
    /// declares matches at least one pattern for its kind.
    pub exclusions: MissingDocsExclusions,
}

/// Regular expressions, grouped by declaration kind, that exempt matching names
/// from the missing-docs check.
///
/// Defaults to empty lists for every kind, so existing configurations that do
/// not set `exclusions` behave exactly as before.
#[derive(Debug, Clone, Default, Eq, PartialEq, JsonSchema)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, rename_all = "kebab-case", deny_unknown_fields))]
pub struct MissingDocsExclusions {
    pub functions: Vec<String>,
    pub classes: Vec<String>,
    pub interfaces: Vec<String>,
    pub traits: Vec<String>,
    pub enums: Vec<String>,
    pub enum_cases: Vec<String>,
    pub constants: Vec<String>,
    pub statics: Vec<String>,
    pub methods: Vec<String>,
    pub properties: Vec<String>,
}

/// Compiled counterpart of [`MissingDocsExclusions`], built once when the rule is
/// constructed so patterns are not recompiled per declaration.
#[derive(Debug, Clone, Default)]
struct CompiledExclusions {
    functions: Vec<Regex>,
    classes: Vec<Regex>,
    interfaces: Vec<Regex>,
    traits: Vec<Regex>,
    enums: Vec<Regex>,
    enum_cases: Vec<Regex>,
    constants: Vec<Regex>,
    statics: Vec<Regex>,
    methods: Vec<Regex>,
    properties: Vec<Regex>,
}

impl CompiledExclusions {
    fn from_config(exclusions: &MissingDocsExclusions) -> Self {
        Self {
            functions: compile_patterns(&exclusions.functions),
            classes: compile_patterns(&exclusions.classes),
            interfaces: compile_patterns(&exclusions.interfaces),
            traits: compile_patterns(&exclusions.traits),
            enums: compile_patterns(&exclusions.enums),
            enum_cases: compile_patterns(&exclusions.enum_cases),
            constants: compile_patterns(&exclusions.constants),
            statics: compile_patterns(&exclusions.statics),
            methods: compile_patterns(&exclusions.methods),
            properties: compile_patterns(&exclusions.properties),
        }
    }
}

/// Compiles a list of pattern strings, silently dropping any that fail to parse
/// so an invalid user-supplied regex never aborts the lint run.
fn compile_patterns(patterns: &[String]) -> Vec<Regex> {
    patterns.iter().filter_map(|pattern| Regex::new(pattern).ok()).collect()
}

impl Default for MissingDocsConfig {
    fn default() -> Self {
        Self {
            level: Level::Help,
            functions: true,
            classes: false,
            interfaces: false,
            traits: false,
            enums: false,
            enum_cases: true,
            constants: true,
            statics: true,
            methods: true,
            properties: true,
            exclusions: MissingDocsExclusions::default(),
        }
    }
}

impl Config for MissingDocsConfig {
    fn default_enabled() -> bool {
        false
    }

    fn level(&self) -> Level {
        self.level
    }
}

impl LintRule for MissingDocsRule {
    type Config = MissingDocsConfig;

    fn meta() -> &'static RuleMeta {
        const META: RuleMeta = RuleMeta {
            name: "Missing Docs",
            code: "missing-docs",
            description: indoc! {"
                Detects declarations that are missing a docblock.

                This rule can be configured to require documentation for functions,
                classes, interfaces, traits, enums, enum cases, constants, statics,
                methods, and properties.

                Documentation is useful when it explains intent, behaviour, usage,
                invariants, or other details that are not obvious from the code alone.
            "},
            good_example: indoc! {r#"
                <?php

                /**
                 * A helpful piece of documentation.
                 */
                function foo() {}
            "#},
            bad_example: indoc! {r#"
                <?php

                function foo() {}
            "#},
            category: Category::Clarity,
            requirements: RuleRequirements::None,
        };

        &META
    }

    fn targets() -> &'static [NodeKind] {
        const TARGETS: &[NodeKind] = &[NodeKind::Program];
        TARGETS
    }

    fn build(settings: &RuleSettings<Self::Config>) -> Self {
        let exclusions = Box::new(CompiledExclusions::from_config(&settings.config.exclusions));

        Self { meta: Self::meta(), cfg: settings.config.clone(), exclusions }
    }

    fn check<'arena>(&self, ctx: &mut LintContext<'_, 'arena>, node: Node<'_, 'arena>) {
        let Node::Program(program) = node else {
            return;
        };

        for stmt in &program.statements {
            self.check_statement(ctx, program, stmt);
        }
    }
}

impl MissingDocsRule {
    fn check_statement<'ast, 'arena>(
        &self,
        ctx: &mut LintContext<'_, 'arena>,
        program: &'ast Program<'arena>,
        stmt: &'ast Statement<'arena>,
    ) {
        match stmt {
            Statement::Function(func) if self.cfg.functions => {
                let names = [func.name.value];
                self.check_docs(ctx, program, func, "function", &names, &self.exclusions.functions);
            }
            Statement::Namespace(ns) => {
                for inner_stmt in ns.statements() {
                    self.check_statement(ctx, program, inner_stmt);
                }
            }
            Statement::Class(class) => {
                if self.cfg.classes {
                    let names = [class.name.value];
                    self.check_docs(ctx, program, class, "class", &names, &self.exclusions.classes);
                }

                self.check_members(ctx, program, class.members.iter());
            }
            Statement::Interface(interface) => {
                if self.cfg.interfaces {
                    let names = [interface.name.value];
                    self.check_docs(ctx, program, interface, "interface", &names, &self.exclusions.interfaces);
                }

                self.check_members(ctx, program, interface.members.iter());
            }
            Statement::Trait(tr) => {
                if self.cfg.traits {
                    let names = [tr.name.value];
                    self.check_docs(ctx, program, tr, "trait", &names, &self.exclusions.traits);
                }

                self.check_members(ctx, program, tr.members.iter());
            }
            Statement::Enum(en) => {
                if self.cfg.enums {
                    let names = [en.name.value];
                    self.check_docs(ctx, program, en, "enum", &names, &self.exclusions.enums);
                }

                self.check_members(ctx, program, en.members.iter());
            }
            Statement::Constant(constant) if self.cfg.constants => {
                let names: Vec<_> = constant.items.iter().map(|item| item.name.value).collect();
                self.check_docs(ctx, program, constant, "constant", &names, &self.exclusions.constants);
            }
            Statement::Static(static_decl) if self.cfg.statics => {
                let names: Vec<_> = static_decl.items.iter().map(|item| variable_name(item.variable())).collect();
                self.check_docs(ctx, program, static_decl, "static variable", &names, &self.exclusions.statics);
            }
            _ => {}
        }
    }

    fn check_members<'ast, 'arena>(
        &self,
        ctx: &mut LintContext<'_, 'arena>,
        program: &'ast Program<'arena>,
        members: impl Iterator<Item = &'ast ClassLikeMember<'arena>>,
    ) {
        for member in members {
            match member {
                ClassLikeMember::Constant(constant) if self.cfg.constants => {
                    let names: Vec<_> = constant.items.iter().map(|item| item.name.value).collect();
                    self.check_docs(ctx, program, constant, "class constant", &names, &self.exclusions.constants);
                }
                ClassLikeMember::EnumCase(enum_case) if self.cfg.enum_cases => {
                    let names = [enum_case.item.name().value];
                    self.check_docs(ctx, program, enum_case, "enum case", &names, &self.exclusions.enum_cases);
                }
                ClassLikeMember::Method(method) if self.cfg.methods => {
                    let names = [method.name.value];
                    self.check_docs(ctx, program, method, "method", &names, &self.exclusions.methods);
                }
                ClassLikeMember::Property(prop) if self.cfg.properties => {
                    let names = property_names(prop);
                    self.check_docs(ctx, program, prop, "property", &names, &self.exclusions.properties);
                }
                _ => {}
            }
        }
    }

    fn check_docs<'ast, 'arena>(
        &self,
        ctx: &mut LintContext<'_, 'arena>,
        program: &'ast Program<'arena>,
        node: &'ast impl HasSpan,
        subject: &'static str,
        names: &[&[u8]],
        exclusions: &[Regex],
    ) {
        if is_excluded(names, exclusions) {
            return;
        }

        let trivia = get_docblock_for_node(program, node);

        if trivia.is_none_or(|t| !t.kind.is_docblock()) {
            ctx.collector.report(
                Issue::new(self.cfg.level, format!("Missing docblock for {subject}"))
                    .with_code(self.meta.code)
                    .with_annotation(
                        Annotation::primary(node.span()).with_message(format!("This {subject} is missing a docblock")),
                    )
                    .with_help(format!("Add a docblock above this {subject}")),
            );
        }
    }
}

/// Returns `true` when a declaration should be exempt from the missing-docs check.
///
/// A declaration is exempt only when there is at least one pattern for its kind
/// and *every* name it declares matches at least one of those patterns.
fn is_excluded(names: &[&[u8]], exclusions: &[Regex]) -> bool {
    if exclusions.is_empty() || names.is_empty() {
        return false;
    }

    names.iter().all(|name| exclusions.iter().any(|pattern| pattern.is_match(name)))
}

/// Returns a variable's name with the leading `$` dropped, so patterns match the
/// bare name (e.g. `^get` matches `$getter`).
fn variable_name<'arena>(variable: &DirectVariable<'arena>) -> &'arena [u8] {
    variable.name.strip_prefix(b"$".as_slice()).unwrap_or(variable.name)
}

/// Collects every name declared by a property, across both plain (`$a, $b`) and
/// hooked property forms.
fn property_names<'arena>(property: &Property<'arena>) -> Vec<&'arena [u8]> {
    match property {
        Property::Plain(plain) => plain.items.iter().map(|item| variable_name(item.variable())).collect(),
        Property::Hooked(hooked) => vec![variable_name(hooked.item.variable())],
        Property::Computed(computed) => vec![variable_name(&computed.variable)],
    }
}
