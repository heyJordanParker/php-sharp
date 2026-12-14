//! Spec section 35: the shape of a project, which `sharp new` writes. A PHP# file of a project is under `app/` or
//! `tests/`, the app has one web entry, `app/Web.sharp`, and its migrations are the classes of `app/Migrations/`, named
//! `M<yyyyMMddHHmmss>_<Name>`.

use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Span;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;

const WEB_ENTRY_FILE: &str = "app/Web.sharp";
const MIGRATIONS_FOLDER: &str = "app/Migrations/";
const MIGRATION: &str = "Sharp\\Data\\Migration";
const HTTP_CONTEXT: &str = "Sharp\\Net\\HttpContext";

/// Reports a class of a project that breaks the shape, at `at`.
pub(crate) fn check_project_shape(context: &mut Context<'_, '_>, class: &ClassLikeMetadata, at: Span) {
    if !context.dialect.is_sharp() || !class.flags.is_project() || !class.flags.is_user_defined() {
        return;
    }
    let file = String::from_utf8_lossy(&context.source_file.name).into_owned();
    if file.starts_with("vendor/") {
        return;
    }

    if class.kind.is_class() && context.codebase.is_instance_of(class.name, word(MIGRATION)) {
        report_migration(context, class, &file, at);

        return;
    }

    if !file.starts_with("app/") && !file.starts_with("tests/") {
        let tail = file.split_once('/').map_or(file.as_str(), |(_, rest)| rest);
        let message = format!("`{file}` is outside app/ and tests/. Move it to app/{tail}.");
        report(context, at, message, "This file is outside the project's shape.");

        return;
    }

    if file != WEB_ENTRY_FILE && has_web_entry(context, class) {
        let message = format!("`{file}` is a second web entry. The app has one, {WEB_ENTRY_FILE}.");
        report(context, at, message, "This class has a `main(HttpContext)`.");
    }
}

fn report_migration(context: &mut Context<'_, '_>, class: &ClassLikeMetadata, file: &str, at: Span) {
    if !file.starts_with(MIGRATIONS_FOLDER) {
        let message = format!("`{file}` is a migration outside {MIGRATIONS_FOLDER}.");
        report(context, at, message, "Move this migration into the migrations folder.");

        return;
    }

    let name = class.original_name.as_bytes().rsplit(|byte| *byte == b'\\').next().unwrap_or_default();
    let name = String::from_utf8_lossy(name);
    if is_timestamped(&name) {
        return;
    }

    let message = format!(
        "`{file}` is a migration named {name}. Name it M<yyyyMMddHHmmss>_{name}, as sharp migrations add does."
    );
    report(context, at, message, "This migration's name has no timestamp.");
}

/// Whether `name` is `M`, 14 digits, `_` and a name.
fn is_timestamped(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('M') else {
        return false;
    };
    let Some((digits, tail)) = rest.split_once('_') else {
        return false;
    };

    digits.len() == 14 && digits.bytes().all(|byte| byte.is_ascii_digit()) && !tail.is_empty()
}

/// Whether `class` has a `main` whose first parameter is the `HttpContext`, spec section 8's web front controller.
fn has_web_entry(context: &Context<'_, '_>, class: &ClassLikeMetadata) -> bool {
    context.codebase.get_method(class.name, word("main")).is_some_and(|main| {
        main.parameters.first().and_then(|parameter| parameter.type_metadata.as_ref()).is_some_and(|hint| {
            hint.type_union
                .get_single_named_object()
                .is_some_and(|object| object.name.as_bytes().eq_ignore_ascii_case(HTTP_CONTEXT.as_bytes()))
        })
    })
}

fn report(context: &mut Context<'_, '_>, at: Span, message: String, annotation: &'static str) {
    context.collector.report_with_code(
        IssueCode::ProjectShape,
        Issue::error(message).with_annotation(Annotation::primary(at).with_message(annotation)),
    );
}
