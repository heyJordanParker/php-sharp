# Sharp.Media.Svg

Sanitizes the SVG a stranger uploads, so that it can stand in a page.

## Public API
- `Svg.sanitize(input, options?) -> Result<string, SvgError>`
- `SvgSanitizeOptions`, what a caller takes out beside what the allowlist leaves out: `forbiddenElements`, `forbiddenAttributes`, and with `allowRemoteReferences: false` each link and image of another host
- `SvgError`: `InvalidXml(problem)`, `DisallowedDtd`, `NotSvgRoot(root)`

## Depends on
- `sharp-runtime`: `svg`, which reads the XML with roxmltree and holds the allowlist
