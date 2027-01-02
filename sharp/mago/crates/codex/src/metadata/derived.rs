//! The maps of a codebase that no one file owns, each stored and read alone.

use mago_database::file::FileId;
use mago_word::StableMap;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::WordSet;

use crate::metadata::ClassLikeParents;
use crate::metadata::ClassLikeRow;
use crate::metadata::CodebaseMetadata;
use crate::metadata::ListenerRow;
use crate::metadata::constant::ConstantMetadata;
use crate::metadata::encode_part;
use crate::metadata::r#extern::ExternMetadata;
use crate::metadata::function_like::FunctionLikeMetadata;
use crate::metadata::shared::Shared;
use crate::signature::FileSignature;

/// Lists the maps once: [`DerivedMaps`] holds each of them, under the name its blob has.
macro_rules! derived_maps {
    ($($map:ident: $value:ty,)*) => {
        /// The maps of a codebase that no one file owns, each a copy the codebase shares until it writes to the map.
        ///
        /// Each is stored alone, so a compile writes again only the maps its edit changed, and a restored one is
        /// decoded when it is first read.
        #[derive(Debug, Clone, Default)]
        pub struct DerivedMaps {
            $($map: Shared<$value>,)*
        }

        impl DerivedMaps {
            /// The name of each map, in the order [`Self::encode_changed`] gives them.
            pub const NAMES: &'static [&'static str] = &[$(stringify!($map),)*];

            /// The bytes of each map that `last` holds another value of, or of every map without one, in the order of
            /// [`Self::NAMES`].
            ///
            /// # Errors
            ///
            /// Returns bincode's error when a map does not encode.
            pub fn encode_changed(
                &self,
                last: Option<&Self>,
            ) -> Result<Vec<Option<Vec<u8>>>, bincode::error::EncodeError> {
                Ok(vec![$(
                    match last {
                        Some(last) if last.$map == self.$map => None,
                        _ => Some(encode_part(&*self.$map)?),
                    },
                )*])
            }

            /// Decodes each map that is still encoded, on the threads that are free. It doesn't wait for the constants,
            /// PHP's nearly all, which take as long as every other map, and which an edit reads late.
            pub fn decode(&self) {
                let constants = Shared::clone(&self.constants);
                // Without the thread, they are decoded once they are read. A job of the pool could run on a thread that
                // waits for another job, which then waits for them too.
                let _ = std::thread::Builder::new().spawn(move || constants.decode());
                rayon::scope(|scope| {
                    $(if stringify!($map) != "constants" {
                        scope.spawn(|_| self.$map.decode());
                    })*
                });
            }

            /// The maps whose bytes `read` gives by name, each decoded when it is first read, or none when it lacks one.
            pub fn read(mut read: impl FnMut(&'static str) -> Option<Vec<u8>>) -> Option<Self> {
                Some(Self { $($map: Shared::from_part(read(stringify!($map))?),)* })
            }
        }

        impl CodebaseMetadata {
            /// Moves the maps no one file owns out of this codebase, which [`Self::put_derived_maps`] puts back.
            #[must_use]
            pub fn split_off_derived_maps(&mut self) -> DerivedMaps {
                DerivedMaps { $($map: std::mem::take(&mut self.$map),)* }
            }

            /// Puts `maps` back into this codebase, in the place of its own.
            pub fn put_derived_maps(&mut self, maps: DerivedMaps) {
                $(self.$map = maps.$map;)*
            }
        }
    };
}

derived_maps! {
    short_names: WordMap<u32>,
    class_like_rows: WordMap<ClassLikeRow>,
    listener_rows: StableMap<(Word, Word), ListenerRow>,
    class_like_parents: WordMap<ClassLikeParents>,
    constants: WordMap<Shared<ConstantMetadata>>,
    externs: StableMap<(Word, Word), Vec<ExternMetadata>>,
    extern_signatures: StableMap<(Word, Word), Shared<FunctionLikeMetadata>>,
    all_class_like_descendants: WordMap<WordSet>,
    direct_classlike_descendants: WordMap<WordSet>,
    file_signatures: StableMap<FileId, Shared<FileSignature>>,
}
