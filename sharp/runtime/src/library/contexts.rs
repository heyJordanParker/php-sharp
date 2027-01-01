//! The rows of PHP's stream contexts.

use super::Function;
use super::Given;
use super::at;
use super::bytes;
use super::given;
use crate::DEPRECATION;
use crate::context;
use crate::context::Context;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::resource::Resource;
use crate::value::Key;
use crate::value::Text;

pub(super) const CONTEXTS: &[(&str, Function)] = &[
    ("stream_context_create(?array $options=, ?array $params=)", |a| {
        let mut held = Context::default();
        if let Some(options) = given(a, 0) {
            set_options(&mut held, options, "stream_context_create", 1, "options")?;
        }
        if let Some(Mixed::Array(params)) = given(a, 1) {
            set_params(&mut held, params, "stream_context_create")?;
        }

        Ok(Mixed::Resource(Resource::context(held)))
    }),
    ("stream_context_get_options($stream_or_context)", |a| {
        with(a, "stream_context_get_options", |held| Ok(Mixed::Array(held.options.clone())))
    }),
    ("stream_context_get_params($context)", |a| {
        with(a, "stream_context_get_params", |held| {
            let mut params = Array::new();
            if let Some(notification) = &held.notification {
                params.insert(key(b"notification"), notification.clone());
            }
            params.insert(key(b"options"), Mixed::Array(held.options.clone()));

            Ok(Mixed::Array(params))
        })
    }),
    ("stream_context_set_option($context, array|string $wrapper_or_options, ?string $option_name=, $value=)", |a| {
        let refused = |argument: u32, parameter: &str, why: &str| {
            let message = format!(
                "stream_context_set_option(): Argument #{argument} (${parameter}) {why} when argument #2 \
                 ($wrapper_or_options) is {}",
                if matches!(at(a, 1), Mixed::Array(_)) { "an array" } else { "a string" }
            );

            (b"ValueError".as_slice(), message)
        };
        if a.len() == 2 {
            names::warn(&format!(
                "{DEPRECATION}Calling stream_context_set_option() with 2 arguments is deprecated, use \
                 stream_context_set_options() instead"
            ));
        }
        let (name, value) = (given(a, 2), a.get(3));
        with(a, "stream_context_set_option", |held| {
            if matches!(at(a, 1), Mixed::Array(_)) {
                if name.is_some() {
                    return Err(refused(3, "option_name", "must be null"));
                }
                if value.is_some() {
                    return Err(refused(4, "value", "cannot be provided"));
                }
                set_options(held, at(a, 1), "stream_context_set_option", 2, "wrapper_or_options")?;
            } else {
                let name = name.ok_or_else(|| refused(3, "option_name", "cannot be null"))?;
                let value = value.ok_or_else(|| refused(4, "value", "must be provided"))?;
                held.set(&bytes(at(a, 1)), &bytes(name), value.clone());
            }

            Ok(Mixed::Bool(true))
        })
    }),
    ("stream_context_set_options($context, array $options)", |a| {
        with(a, "stream_context_set_options", |held| {
            set_options(held, at(a, 1), "stream_context_set_options", 2, "options")?;

            Ok(Mixed::Bool(true))
        })
    }),
    ("stream_context_set_params($context, array $params)", |a| {
        with(a, "stream_context_set_params", |held| {
            if let Mixed::Array(params) = at(a, 1) {
                set_params(held, params, "stream_context_set_params")?;
            }

            Ok(Mixed::Bool(true))
        })
    }),
    ("stream_context_get_default(?array $options=)", |a| {
        let shared = context::default();
        if let Some(options) = given(a, 0) {
            defaulted(&shared, options, "stream_context_get_default")?;
        }

        Ok(Mixed::Resource(shared))
    }),
    ("stream_context_set_default(array $options)", |a| {
        let shared = context::default();
        defaulted(&shared, at(a, 0), "stream_context_set_default")?;

        Ok(Mixed::Resource(shared))
    }),
];

fn key(name: &[u8]) -> Key {
    Key::Text(Text::new(name.to_vec()))
}

fn defaulted(shared: &Resource, options: &Mixed, function: &str) -> Result<(), (&'static [u8], String)> {
    let set = shared.with_context(|held| set_options(held, options, function, 1, "options"));

    set.unwrap_or(Ok(()))
}

fn set_options(
    held: &mut Context,
    options: &Mixed,
    function: &str,
    argument: u32,
    parameter: &str,
) -> Result<(), (&'static [u8], String)> {
    let Mixed::Array(options) = options else {
        let given = names::type_name(options);
        let why = format!("{function}(): Argument #{argument} (${parameter}) must be of type array, {given} given");

        return Err((b"TypeError", why));
    };

    held.set_all(options).map_err(|why| (b"ValueError".as_slice(), why.to_owned()))
}

fn set_params(held: &mut Context, params: &Array, function: &str) -> Result<(), (&'static [u8], String)> {
    if let Some(callback) = params.get(&key(b"notification")) {
        if !names::is_callable(&callback) {
            let text = |held: &Mixed| String::from_utf8_lossy(&bytes(held)).into_owned();
            let why = match &callback {
                Mixed::String(name) => {
                    format!("function \"{}\" not found or invalid function name", String::from_utf8_lossy(name))
                }
                Mixed::Array(pair) => match pair.get(&Key::Word(0)) {
                    Some(Mixed::String(class)) if !names::is_class(&class) => {
                        format!("class \"{}\" not found", text(&Mixed::String(class)))
                    }
                    _ => "array callback is not valid".to_owned(),
                },
                _ => "no array or string was given".to_owned(),
            };
            // PHP names the first parameter of the function that was called.
            let parameter = if function.ends_with("create") { "options" } else { "context" };
            let why = format!(
                "{function}(): Argument #1 (${parameter}) must be an array with valid callbacks as values, {why}"
            );

            return Err((b"TypeError", why));
        }
        held.notification = Some(callback);
    }
    match params.get(&key(b"options")) {
        None => Ok(()),
        Some(Mixed::Array(options)) => held.set_all(&options).map_err(|why| (b"ValueError".as_slice(), why.to_owned())),
        Some(_) => Err((b"TypeError", "Invalid stream/context parameter".to_owned())),
    }
}

/// Runs `used` on the context an argument names, or on the context of the stream it names.
fn with(arguments: &[Mixed], function: &str, used: impl FnOnce(&mut Context) -> Given) -> Given {
    let Mixed::Resource(resource) = at(arguments, 0) else {
        let given = names::type_name(at(arguments, 0));
        let parameter = if function.ends_with("get_options") { "stream_or_context" } else { "context" };
        let why = format!("{function}(): Argument #1 (${parameter}) must be of type resource, {given} given");

        return Err((b"TypeError", why));
    };
    let context = match resource.with(|stream| stream.context.clone()) {
        Some(held) => held.unwrap_or_else(context::default),
        None => resource.clone(),
    };

    context.with_context(used).unwrap_or_else(|| {
        let why = format!("{function}(): Argument #1 ($context) must be a valid stream/context");

        Err((b"TypeError", why))
    })
}
