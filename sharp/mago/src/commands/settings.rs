//! `.sharp/settings.php`, the check `sharp run` and `sharp watch` run before the app: each setting the code reads by a
//! name it writes is read into its type by the engine, as `Environment` reads it, spec section 29.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write;

use mago_analyzer::effects::Server;
use serde::Deserialize;
use serde::Serialize;

/// What the code does with a setting whose text is a server's address, as `.sharp/servers.json` holds it by the
/// setting's name.
#[derive(Debug, Serialize, Deserialize)]
pub struct Reached {
    pub server: Server,
    /// Each user a connection to the address is given, where the code writes it.
    pub users: BTreeSet<String>,
    /// Each setting a connection to the address takes its password from.
    pub passwords: BTreeSet<String>,
}

/// One setting of the project: the name `Environment.require` or `Environment.variable` is given, the type it is read
/// as, and the first place that reads it so.
pub struct Setting<'a> {
    pub name: &'a str,
    /// The type's id, such as `int` or `App\Port`.
    pub r#type: &'a str,
    /// The file and line, as `app/Module.sharp:14`.
    pub place: String,
    /// True when a `require` reads it.
    pub required: bool,
}

/// The variable a published image sets to `1`, so that a required setting nobody gave stops its start, as under
/// `SHARP_ENV=Production`.
pub const PUBLISHED: &str = "SHARP_PUBLISHED";

/// The check's source. A name that two places read is checked once for each type, and is required when any of them
/// requires it, at the first place that does.
pub fn check_source<'a>(settings: impl IntoIterator<Item = Setting<'a>>) -> String {
    let mut read: BTreeMap<(&str, &str), Setting<'a>> = BTreeMap::new();
    for setting in settings {
        read.entry((setting.name, setting.r#type))
            .and_modify(|held| {
                if setting.required && !held.required {
                    held.required = true;
                    held.place.clone_from(&setting.place);
                }
            })
            .or_insert(setting);
    }

    let mut rows = String::new();
    for setting in read.values() {
        let _ = writeln!(
            rows,
            "    [{}, {}, {}, {}],",
            text(setting.name),
            text(setting.r#type),
            text(&setting.place),
            setting.required
        );
    }

    format!(
        r#"<?php
// Written by `sharp build`: reads each setting the code reads by a name it writes, before the app starts.
require __DIR__ . '/autoload.php';
$fromFile = array_flip(explode(',', (string) getenv('SHARP_FROM_ENV_FILE')));
$production = getenv('SHARP_ENV') === 'Production' || getenv('{PUBLISHED}') === '1';
$failed = false;
$named = [];
foreach ([
{rows}] as [$name, $type, $place, $required]) {{
    $text = getenv($name);
    if ($text === false) {{
        if (!$required || isset($named[$name])) {{
            continue;
        }}
        $named[$name] = true;
        if ($production) {{
            file_put_contents('php://stderr', "error: $name has no value. $place requires it. Set it in the environment.\n");
            $failed = true;
        }} else {{
            file_put_contents('php://stderr', "note: $name has no value. $place requires it. Write it in .env.\n");
        }}
        continue;
    }}
    if (\Sharp\Internal\parseAs("Sharp\\System\\Setting<$type>", ['value' => $text], true) instanceof \Sharp\Result\Err) {{
        $from = isset($fromFile[$name]) ? '.env' : 'the environment';
        $short = substr(strrchr('\\' . $type, '\\'), 1);
        file_put_contents('php://stderr', "error: $name in $from is no $short. $place needs one.\n");
        $failed = true;
    }}
}}
exit($failed ? 1 : 0);
"#
    )
}

/// `value` as a PHP text in single quotes.
fn text(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_read_twice_is_checked_once_and_required_where_it_is_required() {
        let setting =
            |place: &str, required| Setting { name: "KEY", r#type: "string", place: place.to_owned(), required };

        let source = check_source([setting("app/A.sharp:1", false), setting("app/B.sharp:2", true)]);

        assert!(source.contains("    ['KEY', 'string', 'app/B.sharp:2', true],\n] as"), "{source}");
    }
}
