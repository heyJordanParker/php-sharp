//! PHP's functions that a page calls, each under a name of its own, so a page holds the ones it calls and no more.

use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::url;
use crate::value::Text;
use crate::words::Words;

/// What a page calls each function by, and what runs it on the value it is given.
macro_rules! functions {
    ($($symbol:ident => |$value:ident| $gives:expr;)*) => {
        $(
            /// # Safety
            ///
            /// The words are a value, one holder of which this takes.
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $symbol(value: Words) -> Words {
                // SAFETY: the caller's contract.
                let $value = text_of(&unsafe { value.take() }, &mut |_| {});

                Words::new(Mixed::String(Text::new($gives)))
            }
        )*
    };
}

functions! {
    sharp_php_strval_1 => |text| text;
    sharp_php_urlencode_1 => |text| url::urlencode(&text);
    sharp_php_urldecode_1 => |text| url::urldecode(&text);
    sharp_php_rawurlencode_1 => |text| url::rawurlencode(&text);
    sharp_php_rawurldecode_1 => |text| url::rawurldecode(&text);
}
