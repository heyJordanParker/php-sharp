//! The rows of ext/intl's functions, which the table holds only where the program links ICU.

use super::Function;
use super::at;
use super::bytes;
use super::int;
use super::written;
use crate::icu;
use crate::icu::Form;
use crate::icu::Icu;
use crate::mixed::Mixed;

pub(super) const INTL: &[(&str, Function)] = &[
    ("normalizer_normalize(string $string, int $form=)", |a| {
        let (icu, form) = asked(a, "normalizer_normalize")?;
        let text = bytes(at(a, 0));
        // ASCII is in every form that keeps its case.
        if form != Form::NfkcCasefold && text.is_ascii() {
            return Ok(written(text));
        }
        let Ok(units) = icu.utf16(&text).inspect_err(|&status| {
            failed(status, "normalizer_normalize", "Error converting input string to UTF-16");
        }) else {
            return Ok(Mixed::Bool(false));
        };
        let normalized = icu.normalized(form, &units).and_then(|units| icu.utf8(&units));
        Ok(normalized.map_or_else(
            |status| {
                failed(status, "normalizer_normalize", "Error normalizing string");

                Mixed::Bool(false)
            },
            written,
        ))
    }),
    ("normalizer_is_normalized(string $string, int $form=)", |a| {
        let (icu, form) = asked(a, "normalizer_is_normalized")?;
        let text = bytes(at(a, 0));
        if form != Form::NfkcCasefold && text.is_ascii() {
            return Ok(Mixed::Bool(true));
        }
        let Ok(units) = icu.utf16(&text).inspect_err(|&status| {
            failed(status, "normalizer_is_normalized", "Error converting string to UTF-16.");
        }) else {
            return Ok(Mixed::Bool(false));
        };
        let answer = icu.is_normalized(form, &units).unwrap_or_else(|status| {
            let why = "Error testing if string is the given normalization form.";
            failed(status, "normalizer_is_normalized", why);

            false
        });

        Ok(Mixed::Bool(answer))
    }),
    ("intl_get_error_code()", |_| Ok(Mixed::Int(i64::from(icu::last_error().0)))),
    ("intl_get_error_message()", |_| {
        let (status, message) = icu::last_error();
        let name = icu::linked().map(|icu| icu.error_name(status)).unwrap_or_default();

        Ok(written(message.map_or_else(|| name.clone(), |message| format!("{message}: {name}")).into_bytes()))
    }),
    ("intl_is_failure(int $errorCode)", |a| Ok(Mixed::Bool(int(at(a, 0)) > 0))),
    ("intl_error_name(int $errorCode)", |a| {
        let status = i32::try_from(int(at(a, 0))).unwrap_or(i32::MAX);

        Ok(written(icu::linked().map(|icu| icu.error_name(status)).unwrap_or_default().into_bytes()))
    }),
];

/// ICU and the form a normalizer function was asked for, with intl's last error forgotten as each of its functions
/// forgets it.
fn asked(a: &[Mixed], function: &str) -> Result<(&'static Icu, Form), (&'static [u8], String)> {
    icu::set_error(icu::ZERO_ERROR, None);
    let Some(icu) = icu::linked() else {
        return Err((b"Error", format!("Call to undefined function {function}()")));
    };
    let Some(form) = Form::of(a.get(1).map_or(0x10, int)) else {
        let why = format!("{function}(): Argument #2 ($form) must be a a valid normalization form");

        return Err((b"ValueError", why));
    };

    Ok((icu, form))
}

fn failed(status: icu::Status, function: &str, message: &str) {
    icu::set_error(status, Some(format!("{function}(): {message}")));
}
