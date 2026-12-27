//! PHP's stream contexts: the options and the callback a stream is opened with.

use std::cell::RefCell;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::resource::Resource;
use crate::value::Key;
use crate::value::Text;

/// What a context holds.
#[derive(Debug, Default)]
pub struct Context {
    /// Each wrapper's options, by the wrapper's name.
    pub options: Array,
    /// The callback PHP calls as a stream reads and writes, which no stream here calls yet.
    pub notification: Option<Mixed>,
}

/// Why the options of a context are refused.
pub const MALFORMED: &str = "Options should have the form [\"wrappername\"][\"optionname\"] = $value";

impl Context {
    /// Sets one option of a wrapper, as `php_stream_context_set_option` does.
    pub fn set(&mut self, wrapper: &[u8], option: &[u8], value: Mixed) {
        let wrapper = Key::Text(Text::new(wrapper.to_vec()));
        let mut held = match self.options.get(&wrapper) {
            Some(Mixed::Array(held)) => held,
            _ => Array::new(),
        };
        held.insert(Key::Text(Text::new(option.to_vec())), value);
        self.options.insert(wrapper, Mixed::Array(held));
    }

    /// Sets every option of an array by wrapper and name. Options of a list and names that are numbers are left out.
    ///
    /// # Errors
    ///
    /// Returns [`MALFORMED`] at the first entry that is no wrapper's array, after setting those before it.
    pub fn set_all(&mut self, options: &Array) -> Result<(), &'static str> {
        for (wrapper, held) in options.iter() {
            let (Key::Text(wrapper), Mixed::Array(held)) = (wrapper, held) else {
                return Err(MALFORMED);
            };
            for (option, value) in held.iter() {
                if let Key::Text(option) = option {
                    self.set(&wrapper, &option, value);
                }
            }
        }

        Ok(())
    }
}

/// The context a stream opened with none has, which every such stream shares.
#[must_use]
pub fn default() -> Resource {
    thread_local! {
        static DEFAULT: RefCell<Option<Resource>> = const { RefCell::new(None) };
    }

    DEFAULT.with_borrow_mut(|held| held.get_or_insert_with(|| Resource::context(Context::default())).clone())
}
