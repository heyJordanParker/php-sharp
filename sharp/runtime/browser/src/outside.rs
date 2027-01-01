//! What a page's code can't do: each function calls one the browser has none of, by the name of what is missing. The
//! compiler refuses a page whose code still reaches one, and names it, so no page finds out while it runs.

use crate::ValueError;
use crate::Warn;
use crate::mixed::Mixed;

macro_rules! missing {
    ($($name:ident)*) => {
        unsafe extern "C" {
            $(safe fn $name() -> !;)*
        }
    };
}

missing! {
    sharp_outside_regular_expressions
    sharp_outside_time_zones
    sharp_outside_files
    sharp_outside_passwords
    sharp_outside_secrets
    sharp_outside_text_encodings
    sharp_outside_untyped_json
    sharp_outside_filters
    sharp_outside_network
    sharp_outside_html_reading
    sharp_outside_normalization
}

pub mod date {
    pub struct Zone {
        pub offset: i64,
        pub changes: bool,
        pub rules: bool,
    }

    pub fn timezone_identifiers_list(_: bool) -> &'static [&'static str] {
        super::sharp_outside_time_zones()
    }

    pub fn zone_of(_: &[u8], _: i64) -> Option<Zone> {
        super::sharp_outside_time_zones()
    }
}

pub mod file {
    pub fn pathinfo_extension(_: &[u8]) -> Vec<u8> {
        super::sharp_outside_files()
    }

    pub fn pathinfo_filename(_: &[u8]) -> Vec<u8> {
        super::sharp_outside_files()
    }
}

pub mod filter {
    pub fn email(_: &[u8]) -> bool {
        super::sharp_outside_filters()
    }

    pub fn ip(_: &[u8], _: i64) -> bool {
        super::sharp_outside_filters()
    }

    pub fn url(_: &[u8]) -> bool {
        super::sharp_outside_filters()
    }
}

pub mod hash {
    pub fn password_hash(_: &[u8]) -> String {
        super::sharp_outside_passwords()
    }

    pub fn password_verify(_: &[u8], _: &[u8]) -> bool {
        super::sharp_outside_passwords()
    }
}

pub mod library {
    use crate::mixed::Mixed;
    use crate::value::Text;

    pub fn filtered(_: Mixed, _: i64, _: i64) -> Mixed {
        super::sharp_outside_filters()
    }

    pub fn json_decoded(_: Text, _: bool) -> Mixed {
        super::sharp_outside_untyped_json()
    }

    pub fn parsed_url(url: &[u8]) -> Mixed {
        crate::url::parse_url(url).map_or(Mixed::Bool(false), |_| super::sharp_outside_network())
    }
}

pub mod network {
    pub fn inet_ntop(_: &[u8]) -> Option<Vec<u8>> {
        super::sharp_outside_network()
    }

    pub fn inet_pton(_: &[u8]) -> Result<Option<Vec<u8>>, super::ValueError> {
        super::sharp_outside_network()
    }
}

pub mod normalizer {
    use std::borrow::Cow;

    use super::ValueError;

    pub fn normalizer_normalize(_: &[u8], _: i64) -> Result<Option<Cow<'_, [u8]>>, ValueError> {
        super::sharp_outside_normalization()
    }
}

pub mod pcre {
    use super::Warn;

    pub struct Group<'text> {
        pub name: Option<Vec<u8>>,
        pub value: Option<&'text [u8]>,
    }

    pub struct Matches<'text> {
        pub groups: Vec<Group<'text>>,
        pub mark: Option<Vec<u8>>,
    }

    pub fn preg_match<'text>(_: &[u8], _: &'text [u8], _: &mut Warn<'_>) -> Result<Option<Matches<'text>>, ()> {
        super::sharp_outside_regular_expressions()
    }

    pub fn preg_match_all<'text>(_: &[u8], _: &'text [u8], _: &mut Warn<'_>) -> Result<Vec<Matches<'text>>, ()> {
        super::sharp_outside_regular_expressions()
    }

    pub fn preg_grep<'text>(_: &[u8], _: &[&'text [u8]], _: &mut Warn<'_>) -> Result<(Vec<&'text [u8]>, i64), ()> {
        super::sharp_outside_regular_expressions()
    }

    pub fn preg_split<'text>(_: &[u8], _: &'text [u8], _: &mut Warn<'_>) -> Result<Vec<&'text [u8]>, ()> {
        super::sharp_outside_regular_expressions()
    }

    pub fn preg_last_error() -> i64 {
        super::sharp_outside_regular_expressions()
    }

    pub fn preg_last_error_msg(_: i64) -> &'static str {
        super::sharp_outside_regular_expressions()
    }

    pub fn preg_quote(_: &[u8], _: Option<&[u8]>) -> Vec<u8> {
        super::sharp_outside_regular_expressions()
    }

    pub fn preg_replace(_: &[u8], _: &[u8], _: &[u8], _: i64, _: &mut Warn<'_>) -> Result<(Vec<u8>, i64), ()> {
        super::sharp_outside_regular_expressions()
    }
}

pub mod secret {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Refusal {
        Unset,
        Malformed(u32),
        Outside,
    }

    impl Refusal {
        pub fn message(self) -> String {
            super::sharp_outside_secrets()
        }
    }

    pub fn encrypt(_: &[u8], _: &[u8]) -> Result<Vec<u8>, Refusal> {
        super::sharp_outside_secrets()
    }

    pub fn decrypt(_: &[u8], _: &[u8]) -> Result<Vec<u8>, Refusal> {
        super::sharp_outside_secrets()
    }
}

pub mod encodings {
    use super::Mixed;
    use super::Warn;

    pub fn mb_convert_encoding(_: &Mixed, _: &[u8], _: Option<&Mixed>, _: &mut Warn<'_>) -> Result<Option<Mixed>, ()> {
        super::sharp_outside_text_encodings()
    }
}

pub mod html_reading {
    pub fn decode() -> Vec<u8> {
        super::sharp_outside_html_reading()
    }
}
