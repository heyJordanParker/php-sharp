//! A PHPUnit test class raised into the `[Test]` form, as Apple's XCTest to Swift Testing migration guide maps it: a
//! test method is marked `[Test]`, each assertion is one `Expect` check, and what has no form there stays plain PHP.

use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_hash::HashMap;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::Block;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LiteralStringKind;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::PartialArgument;
use mago_syntax::cst::Sequence;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Variable;
use mago_word::word;

use crate::Converter;

const TEST_CASE: &str = "PHPUnit\\Framework\\TestCase";
const PHPUNIT_ATTRIBUTES: &[u8] = b"phpunit\\framework\\attributes\\";
const EXPECT: &str = "Sharp\\Testing\\Expect";
const TEST: &str = "Sharp\\Testing\\Test";

/// What the conversion of a test class remembers across its members.
#[derive(Default)]
pub(crate) struct Tests {
    /// Each data provider a test method consumes, by its lowercase name, which the class loses.
    providers: Vec<Vec<u8>>,
    /// The list `[Test(arguments: …)]` takes for each test method with a literal data provider, by its lowercase name.
    arguments: HashMap<Vec<u8>, String>,
}

/// A test method as PHPUnit finds it.
pub(crate) struct TestMethod {
    /// The method's name in PHP#.
    pub name: String,
    /// The lists of the method's attributes that only PHPUnit reads, which the conversion deletes.
    pub deleted: Vec<Span>,
}

impl Converter<'_, '_> {
    /// Whether `metadata` is a PHPUnit test class: it extends PHPUnit's `TestCase`.
    pub(crate) fn extends_test_case(&self, metadata: &ClassLikeMetadata) -> bool {
        self.input.codebase.class_extends(metadata.name, word(TEST_CASE))
    }

    fn in_test_class(&self) -> bool {
        self.class.as_ref().is_some_and(|class| self.extends_test_case(class.metadata))
    }

    /// Reads the data providers of the test methods of `members` that give literal rows, before any member is
    /// converted.
    pub(crate) fn read_providers(&mut self, members: &Sequence<'_, ClassLikeMember<'_>>) {
        self.tests = Tests::default();
        for member in members {
            let ClassLikeMember::Method(method) = member else {
                continue;
            };
            let Some(provider) = self.provider_of(method) else {
                continue;
            };
            let Some(arguments) = self.rows_of(members, &provider) else {
                continue;
            };
            self.tests.providers.push(provider.to_ascii_lowercase());
            self.tests.arguments.insert(method.name.value.to_ascii_lowercase(), arguments);
        }
    }

    /// Whether `method` is a data provider a test method's `[Test(arguments: …)]` took in.
    pub(crate) fn is_taken_provider(&self, method: &Method<'_>) -> bool {
        self.in_test_class() && self.tests.providers.iter().any(|name| name.eq_ignore_ascii_case(method.name.value))
    }

    /// Whether `method` is a PHPUnit test: public, not static, named `test…`, or marked `#[Test]` or `@test`.
    fn is_test(&self, method: &Method<'_>) -> bool {
        let hidden = method
            .modifiers
            .iter()
            .any(|modifier| matches!(modifier, Modifier::Private(_) | Modifier::Protected(_) | Modifier::Static(_)));
        if hidden || method.name.value.eq_ignore_ascii_case(b"__construct") {
            return false;
        }
        let name = method.name.value;
        let by_name = name.len() > 4 && name[..4].eq_ignore_ascii_case(b"test");
        let by_attribute = self.attribute_names(method).iter().any(|attribute| attribute == b"test");
        let by_docblock = self.docblock_before(method.span()).is_some_and(|(_, docblock)| tag_in(docblock, b"@test"));

        by_name || by_attribute || by_docblock
    }

    /// The name of each PHPUnit attribute on `method`, lowercase, without PHPUnit's namespace.
    fn attribute_names(&self, method: &Method<'_>) -> Vec<Vec<u8>> {
        method
            .attribute_lists
            .iter()
            .flat_map(|list| list.attributes.iter())
            .filter_map(|attribute| {
                let resolved = self.input.names.get(&attribute.name).to_ascii_lowercase();
                resolved.strip_prefix(PHPUNIT_ATTRIBUTES).map(<[u8]>::to_vec)
            })
            .collect()
    }

    /// The data provider `method` names, by `#[DataProvider('name')]` or `@dataProvider name`.
    fn provider_of(&self, method: &Method<'_>) -> Option<Vec<u8>> {
        if !self.is_test(method) {
            return None;
        }
        for list in &method.attribute_lists {
            for attribute in &list.attributes {
                let resolved = self.input.names.get(&attribute.name).to_ascii_lowercase();
                if resolved != [PHPUNIT_ATTRIBUTES, b"dataprovider"].concat() {
                    continue;
                }
                let arguments = attribute.argument_list.as_ref()?;
                let [PartialArgument::Positional(argument)] = arguments.arguments.as_slice() else {
                    return None;
                };
                let Expression::Literal(Literal::String(name)) = argument.value else {
                    return None;
                };
                return name.value.map(<[u8]>::to_vec);
            }
        }
        let (_, docblock) = self.docblock_before(method.span())?;
        let at = find_tag(docblock, b"@dataProvider")?;
        let rest = &docblock[at + b"@dataProvider".len()..];
        let name: Vec<u8> = rest
            .iter()
            .skip_while(|byte| byte.is_ascii_whitespace())
            .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
            .copied()
            .collect();

        (!name.is_empty()).then_some(name)
    }

    /// The list `[Test(arguments: …)]` takes for the provider `provider` of `members`, when it returns one literal per
    /// row.
    fn rows_of(&self, members: &Sequence<'_, ClassLikeMember<'_>>, provider: &[u8]) -> Option<String> {
        let method = members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if method.name.value.eq_ignore_ascii_case(provider) => Some(method),
            _ => None,
        })?;
        let MethodBody::Concrete(block) = &method.body else {
            return None;
        };
        let [Statement::Return(returned)] = block.statements.as_slice() else {
            return None;
        };
        let Some(Expression::Array(rows)) = returned.value else {
            return None;
        };
        let mut texts = Vec::new();
        for row in &rows.elements {
            let value = match row {
                ArrayElement::Value(row) => row.value,
                ArrayElement::KeyValue(row) => row.value,
                _ => return None,
            };
            let Expression::Array(columns) = value else {
                return None;
            };
            let mut items = columns.elements.iter();
            let (Some(ArrayElement::Value(column)), None) = (items.next(), items.next()) else {
                return None;
            };
            let Expression::Literal(literal) = column.value else {
                return None;
            };
            texts.push(literal_text(literal)?);
        }

        Some(format!("[{}]", texts.join(", ")))
    }

    /// The conversion of a PHPUnit test method, or `None` when `method` is no test.
    pub(crate) fn test_method(&mut self, method: &Method<'_>) -> Option<TestMethod> {
        if !self.in_test_class() || !self.is_test(method) {
            return None;
        }
        let metadata = self.class.as_ref()?.metadata;
        let mut deleted = Vec::new();
        for list in &method.attribute_lists {
            for attribute in &list.attributes {
                let resolved = self.input.names.get(&attribute.name).to_ascii_lowercase();
                let kind = resolved.strip_prefix(PHPUNIT_ATTRIBUTES).unwrap_or_default();
                if kind != b"test" && kind != b"dataprovider" {
                    let shown = String::from_utf8_lossy(self.input.names.get(&attribute.name));
                    self.refuse(attribute.span(), format!("`{shown}` has no `[Test]` form, and stays as written"));
                    return None;
                }
            }
            deleted.push(list.span());
        }
        let name = test_name(method.name.value);
        let taken = self.input.codebase.get_method(metadata.name, word(&name)).is_some()
            || metadata.appearing_property_ids.contains_key(&word(format!("${name}")));
        let name = if taken { String::from_utf8_lossy(method.name.value).into_owned() } else { name };

        Some(TestMethod { name, deleted })
    }

    /// Writes `[Test]`, with the arguments its data provider gives, before `method`, and the name `test` gives it.
    pub(crate) fn mark_test(&mut self, method: &Method<'_>, test: &TestMethod) {
        let mark = self.imports.import(TEST);
        let arguments = self
            .tests
            .arguments
            .get(&method.name.value.to_ascii_lowercase())
            .map(|arguments| format!("(arguments: {arguments})"))
            .unwrap_or_default();
        let at = method.span().start.offset;
        let indentation = self.indentation(at);
        self.edits.insert(at, format!("[{mark}{arguments}]\n{indentation}"));
        for list in &test.deleted {
            self.edits.delete(list.start.offset, self.skip_whitespace(list.end.offset));
        }
        if test.name.as_bytes() != method.name.value {
            self.edits.replace(method.name.span, test.name.clone());
        }
    }

    /// Writes the `Expect` check a PHPUnit assertion in a test class becomes, and gives whether `call` is one.
    pub(crate) fn assertion(&mut self, call: &Call<'_>) -> bool {
        if !self.in_test_class() {
            return false;
        }
        let (method, arguments) = match call {
            Call::Method(call) if matches!(call.object, Expression::Variable(Variable::Direct(this)) if this.name == b"$this") => {
                (&call.method, &call.argument_list)
            }
            Call::StaticMethod(call) if matches!(call.class, Expression::Self_(_) | Expression::Static(_)) => {
                (&call.method, &call.argument_list)
            }
            _ => return false,
        };
        let ClassLikeMemberSelector::Identifier(name) = method else {
            return false;
        };
        let lower = String::from_utf8_lossy(name.value).to_ascii_lowercase();
        if matches!(lower.as_str(), "createmock" | "createstub") {
            self.double(call, arguments);
            return true;
        }
        if matches!(lower.as_str(), "getmockbuilder" | "createconfiguredmock" | "createpartialmock") {
            let shown = String::from_utf8_lossy(name.value);
            self.refuse(name.span, format!("`{shown}` has no PHP# form, and stays as written: bind an effect's fake"));
            return true;
        }
        if !is_assertion(lower.as_bytes()) {
            return false;
        }
        if matches!(lower.as_str(), "expectexception" | "expectexceptionmessage") {
            return true;
        }
        let values: Vec<&Expression<'_>> = arguments
            .arguments
            .iter()
            .filter_map(|argument| match argument {
                Argument::Positional(argument) if argument.ellipsis.is_none() => Some(argument.value),
                _ => None,
            })
            .collect();
        let wanted = match lower.as_str() {
            "asserttrue" | "assertfalse" | "assertnull" | "assertnotnull" | "assertisstring" => 1,
            "assertsame"
            | "assertequals"
            | "assertnotsame"
            | "assertnotequals"
            | "assertcount"
            | "assertinstanceof"
            | "assertstringcontainsstring" => 2,
            _ => {
                let shown = String::from_utf8_lossy(name.value);
                self.refuse(name.span, format!("`{shown}` has no `Expect` form, and stays as written"));
                return true;
            }
        };
        if values.len() != wanted || arguments.arguments.len() != wanted {
            let shown = String::from_utf8_lossy(name.value);
            self.refuse(
                name.span,
                format!("`{shown}` with a message or a spread has no `Expect` form, and stays as written"),
            );
            return true;
        }
        let instance = lower == "assertinstanceof";
        let class = if instance {
            match self.class_constant_name(values[0]) {
                Some(Some(class)) => Some(class),
                Some(None) => return true,
                None => {
                    self.refuse(values[0].span(), "`assertInstanceOf` takes `Foo::class`, and stays as written");
                    return true;
                }
            }
        } else {
            None
        };
        for value in values.iter().skip(usize::from(instance)) {
            self.expression(value, None);
        }
        let rendered: Vec<String> = values
            .iter()
            .enumerate()
            .map(|(index, value)| match (&class, index) {
                (Some(class), 0) => class.clone(),
                _ => self.render(value),
            })
            .collect();
        let operands: Vec<String> =
            values.iter().zip(&rendered).map(|(value, rendered)| operand(value, rendered)).collect();
        let expect = self.imports.import(EXPECT);
        let text = match lower.as_str() {
            "asserttrue" => format!("{expect}.that({})", rendered[0]),
            "assertfalse" => format!("{expect}.that(!{})", operands[0]),
            "assertnull" => format!("{expect}.that({} == null)", operands[0]),
            "assertnotnull" => format!("{expect}.require({})", rendered[0]),
            "assertsame" | "assertequals" => format!("{expect}.that({} == {})", operands[1], operands[0]),
            "assertnotsame" | "assertnotequals" => format!("{expect}.that({} != {})", operands[1], operands[0]),
            "assertinstanceof" => format!("{expect}.that({} is {})", operands[1], rendered[0]),
            "assertisstring" => format!("{expect}.that({} is string)", operands[0]),
            "assertstringcontainsstring" => format!("{expect}.that({}.contains({}))", operands[1], rendered[0]),
            _ => format!("{expect}.that({}.count() == {})", operands[1], operands[0]),
        };
        self.edits.replace(call.span(), text);

        true
    }

    /// The PHP# name of the class `value`, as `Foo::class`, names, none when `value` is no such name, and `Some(None)`
    /// after a refusal of the class.
    fn class_constant_name(&mut self, value: &Expression<'_>) -> Option<Option<String>> {
        let Expression::Access(Access::ClassConstant(constant)) = value else {
            return None;
        };
        let (Expression::Identifier(identifier), ClassLikeConstantSelector::Identifier(class)) =
            (constant.class, &constant.constant)
        else {
            return None;
        };
        if !class.value.eq_ignore_ascii_case(b"class") {
            return None;
        }

        Some(self.class_name(identifier))
    }

    /// `$this->createMock(Effect::class)` as `new FakeEffect()`, the effect's fake, or a refusal for a class no fake stands
    /// in for.
    fn double(&mut self, call: &Call<'_>, arguments: &mago_syntax::cst::ArgumentList<'_>) {
        let [Argument::Positional(argument)] = arguments.arguments.as_slice() else {
            self.refuse(call.span(), "a mock takes the class alone");
            return;
        };
        let span = argument.span();
        let Expression::Access(Access::ClassConstant(constant)) = argument.value else {
            self.refuse(span, "a mock takes `Class::class`");
            return;
        };
        let Expression::Identifier(identifier) = constant.class else {
            self.refuse(span, "a mock takes `Class::class`");
            return;
        };
        let resolved = self.input.names.get(identifier);
        let codebase = self.input.codebase;
        let Some(effect) = codebase.get_class_like(word(resolved)).filter(|class| {
            std::iter::once(*class)
                .chain(class.all_parent_classes.iter().filter_map(|parent| codebase.get_class_like(*parent)))
                .any(|class| class.flags.is_abstract_effect())
        }) else {
            let shown = String::from_utf8_lossy(resolved);
            self.refuse(
                span,
                format!("a mock of `{shown}`, which is no effect, stays as written: a test replaces only an effect"),
            );
            return;
        };
        let full = effect.original_name.as_str_lossy().into_owned();
        let (namespace, short) = full.rsplit_once('\\').unwrap_or(("", &full));
        let candidates = [format!("{namespace}\\Fake{short}"), format!("Sharp\\Testing\\Fake{short}")];
        let Some(fake) = candidates.into_iter().find(|name| codebase.get_class_like(word(name)).is_some()) else {
            self.refuse(span, format!("`{short}` has no fake, which a test of it needs: write `Fake{short}`"));
            return;
        };
        let needs = codebase.get_method(word(&fake), word("__construct")).is_some_and(|constructor| {
            constructor
                .parameters
                .iter()
                .any(|parameter| parameter.default_type.is_none() && !parameter.flags.is_variadic())
        });
        if needs {
            self.refuse(
                span,
                format!("`{fake}` takes arguments, which `new {fake}()` does not give: write its construction"),
            );
            return;
        }
        let written = self.imports.import(&fake);
        self.edits.replace(call.span(), format!("new {written}()"));
    }

    /// Whether `method` is the `setUp` of a test class, which becomes the class's constructor.
    pub(crate) fn is_set_up(&self, method: &Method<'_>) -> bool {
        self.in_test_class()
            && method.name.value.eq_ignore_ascii_case(b"setUp")
            && method.parameter_list.parameters.is_empty()
    }

    /// Refuses the lifecycle method `method` of a test class, which has no `[Test]` form, and gives whether it did.
    pub(crate) fn lifecycle(&mut self, method: &Method<'_>) -> bool {
        if !self.in_test_class() {
            return false;
        }
        let lower = String::from_utf8_lossy(method.name.value).to_ascii_lowercase();
        let known = [
            "teardown",
            "setupbeforeclass",
            "teardownafterclass",
            "assertpreconditions",
            "assertpostconditions",
            "onnotsuccessfultest",
        ];
        if !known.contains(&lower.as_str()) {
            return false;
        }
        let shown = String::from_utf8_lossy(method.name.value);
        self.refuse(method.name.span, format!("`{shown}` has no `[Test]` form, and stays as written"));

        true
    }

    /// Wraps the statements that follow `$this->expectException(X::class)` into `Expect.throws<X>(() => { … })`.
    pub(crate) fn test_throws(&mut self, block: &Block<'_>) {
        if !self.in_test_class() {
            return;
        }
        for statement in &block.statements {
            let Statement::Expression(statement) = statement else {
                continue;
            };
            let Expression::Call(Call::Method(call)) = statement.expression else {
                continue;
            };
            let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                continue;
            };
            if !name.value.eq_ignore_ascii_case(b"expectException")
                || !matches!(call.object, Expression::Variable(Variable::Direct(this)) if this.name == b"$this")
            {
                continue;
            }
            let [Argument::Positional(argument)] = call.argument_list.arguments.as_slice() else {
                self.refuse(call.span(), "`expectException` takes the exception's class alone");
                return;
            };
            let Expression::Access(Access::ClassConstant(constant)) = argument.value else {
                self.refuse(argument.span(), "`expectException` takes `Exception::class`");
                return;
            };
            let (Expression::Identifier(identifier), ClassLikeConstantSelector::Identifier(class)) =
                (constant.class, &constant.constant)
            else {
                self.refuse(argument.span(), "`expectException` takes `Exception::class`");
                return;
            };
            if !class.value.eq_ignore_ascii_case(b"class") {
                self.refuse(argument.span(), "`expectException` takes `Exception::class`");
                return;
            }
            let Some(thrown) = self.class_name(identifier) else {
                return;
            };
            let expect = self.imports.import(EXPECT);
            let Some(message) = self.expected_message(block, statement.span()) else {
                return;
            };
            let span = statement.span();
            self.edits.render(self.source, span.start.offset, span.end.offset);
            match message {
                Some(message) => {
                    self.edits.replace(span, format!("const thrown = {expect}.throws<{thrown}>(() => {{"));
                    self.edits.insert(
                        block.right_brace.start.offset,
                        format!("}});\n{expect}.that(thrown.getMessage() == {message});\n"),
                    );
                }
                None => {
                    self.edits.replace(span, format!("{expect}.throws<{thrown}>(() => {{"));
                    self.edits.insert(block.right_brace.start.offset, "});\n");
                }
            }

            return;
        }
    }

    /// The text of the message `$this->expectExceptionMessage(…)` expects, a statement of `block` after `thrown`, the
    /// statement of `expectException`, which it deletes. `Some(None)` when the block has none, and `None` after a
    /// refusal.
    fn expected_message(&mut self, block: &Block<'_>, thrown: Span) -> Option<Option<String>> {
        for statement in &block.statements {
            let Statement::Expression(statement) = statement else {
                continue;
            };
            let Expression::Call(Call::Method(call)) = statement.expression else {
                continue;
            };
            let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                continue;
            };
            if !name.value.eq_ignore_ascii_case(b"expectExceptionMessage")
                || !matches!(call.object, Expression::Variable(Variable::Direct(this)) if this.name == b"$this")
                || statement.span().start.offset < thrown.end.offset
            {
                continue;
            }
            let [Argument::Positional(argument)] = call.argument_list.arguments.as_slice() else {
                self.refuse(call.span(), "`expectExceptionMessage` takes the message alone");
                return None;
            };
            self.expression(argument.value, None);
            let message = self.render(argument.value);
            let span = statement.span();
            self.edits.render(self.source, span.start.offset, span.end.offset);
            self.edits.delete(span.start.offset, span.end.offset);

            return Some(Some(message));
        }

        Some(None)
    }
}

/// `rendered`, the text of `value`, as an operand: parenthesized unless it is a single term.
fn operand(value: &Expression<'_>, rendered: &str) -> String {
    let single = matches!(
        value,
        Expression::Variable(_)
            | Expression::Literal(_)
            | Expression::Call(_)
            | Expression::Access(_)
            | Expression::Identifier(_)
            | Expression::Parenthesized(_)
    );

    if single { rendered.to_owned() } else { format!("({rendered})") }
}

fn literal_text(literal: &Literal<'_>) -> Option<String> {
    Some(match literal {
        Literal::Integer(integer) => String::from_utf8_lossy(integer.raw).into_owned(),
        Literal::Float(float) => String::from_utf8_lossy(float.raw).into_owned(),
        Literal::True(_) => "true".to_owned(),
        Literal::False(_) => "false".to_owned(),
        Literal::Null(_) => "null".to_owned(),
        Literal::String(string) => {
            let value = string.value?;
            let plain = value.iter().all(|byte| !matches!(byte, b'"' | b'\\' | b'$' | b'{' | b'`' | b'\n'));
            let quoted = matches!(string.kind, LiteralStringKind::SingleQuoted | LiteralStringKind::DoubleQuoted);
            if !plain || !quoted {
                return None;
            }
            format!("\"{}\"", String::from_utf8_lossy(value))
        }
    })
}

/// Whether `name`, a class a `use` line imports, is PHPUnit's `TestCase` or one of its attributes, which a test class
/// in the `[Test]` form no longer reads.
pub(crate) fn is_phpunit_import(name: &str) -> bool {
    name.eq_ignore_ascii_case(TEST_CASE) || name.to_ascii_lowercase().as_bytes().starts_with(PHPUNIT_ATTRIBUTES)
}

/// Whether `name`, lowercase, is a method PHPUnit's `TestCase` gives a test to call.
fn is_assertion(name: &[u8]) -> bool {
    name.starts_with(b"assert") || name.starts_with(b"expect") || name.starts_with(b"marktest")
}

/// The name of a test method in PHP#: PHPUnit's `test` prefix goes, and the rest starts in lowercase.
fn test_name(name: &[u8]) -> String {
    let text = String::from_utf8_lossy(name).into_owned();
    let stripped = if text.len() > 4 && text[..4].eq_ignore_ascii_case("test") { &text[4..] } else { &*text };
    let mut parts = stripped.trim_start_matches('_').split('_').filter(|part| !part.is_empty());
    let mut written = String::new();
    if let Some(first) = parts.next() {
        let mut characters = first.chars();
        if let Some(initial) = characters.next() {
            written.extend(initial.to_lowercase());
            written.push_str(characters.as_str());
        }
    }
    for part in parts {
        let mut characters = part.chars();
        if let Some(initial) = characters.next() {
            written.extend(initial.to_uppercase());
            written.push_str(characters.as_str());
        }
    }

    written
}

fn tag_in(docblock: &[u8], tag: &[u8]) -> bool {
    find_tag(docblock, tag).is_some()
}

/// Where `tag` starts in `docblock`, when what follows it ends the tag.
fn find_tag(docblock: &[u8], tag: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = docblock[from..].windows(tag.len()).position(|window| window == tag) {
        let at = from + found;
        if docblock.get(at + tag.len()).is_none_or(|byte| !byte.is_ascii_alphanumeric()) {
            return Some(at);
        }
        from = at + tag.len();
    }

    None
}
