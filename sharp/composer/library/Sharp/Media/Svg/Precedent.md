# Sharp.Media.Svg

DOMPurify / Rust `ammonia` strict allowlist model: the markup is parsed into a tree, and only what a list names is written again.

Deviations:
- An element that no list names goes with all it holds. There it goes alone, and its children stay.
- `use` stays when it names an id of its own document. DOMPurify takes out every `use`.
- A link or an image of another host goes unless the caller allows it. There it stays.
- A `data-` attribute goes, since a page's scripts act on it. There it stays.
- A DTD is refused, as is text that is not well-formed XML. There an HTML parser repairs any text.
