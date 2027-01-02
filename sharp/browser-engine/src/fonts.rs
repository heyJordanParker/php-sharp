//! The browser's own fonts, so a page has the same boxes on every machine.

use std::sync::LazyLock;

use blitz_dom::FontContext;
use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, GenericFamily, SourceCache};

const SANS: [&[u8]; 4] = [
    include_bytes!("../fonts/LiberationSans-Regular.ttf"),
    include_bytes!("../fonts/LiberationSans-Bold.ttf"),
    include_bytes!("../fonts/LiberationSans-Italic.ttf"),
    include_bytes!("../fonts/LiberationSans-BoldItalic.ttf"),
];
const SERIF: [&[u8]; 4] = [
    include_bytes!("../fonts/LiberationSerif-Regular.ttf"),
    include_bytes!("../fonts/LiberationSerif-Bold.ttf"),
    include_bytes!("../fonts/LiberationSerif-Italic.ttf"),
    include_bytes!("../fonts/LiberationSerif-BoldItalic.ttf"),
];
const MONO: [&[u8]; 4] = [
    include_bytes!("../fonts/LiberationMono-Regular.ttf"),
    include_bytes!("../fonts/LiberationMono-Bold.ttf"),
    include_bytes!("../fonts/LiberationMono-Italic.ttf"),
    include_bytes!("../fonts/LiberationMono-BoldItalic.ttf"),
];

static ALL: LazyLock<FontContext> = LazyLock::new(|| {
    let mut fonts = Collection::new(CollectionOptions { shared: false, system_fonts: false });
    let families = [
        (SANS, ["Liberation Sans", "Arial", "Helvetica"], &[GenericFamily::SansSerif, GenericFamily::SystemUi, GenericFamily::UiSansSerif][..]),
        (SERIF, ["Liberation Serif", "Times New Roman", "Times"], &[GenericFamily::Serif, GenericFamily::UiSerif]),
        (MONO, ["Liberation Mono", "Courier New", "Courier"], &[GenericFamily::Monospace, GenericFamily::UiMonospace]),
    ];
    for (files, names, generics) in families {
        for name in names {
            let mut family = None;
            for file in files {
                let named = FontInfoOverride { family_name: Some(name), ..FontInfoOverride::default() };
                let made = fonts.register_fonts(Blob::from(file.to_vec()), Some(named));
                family = family.or(made.first().map(|(id, _)| *id));
            }
            if name.starts_with("Liberation") {
                for generic in generics {
                    fonts.set_generic_families(*generic, family.into_iter());
                }
            }
        }
    }
    // The marks of lists and summaries.
    fonts.register_fonts(Blob::from(blitz_dom::BULLET_FONT.to_vec()), None);
    FontContext { collection: fonts, source_cache: SourceCache::default() }
});

pub fn all() -> FontContext {
    ALL.clone()
}
