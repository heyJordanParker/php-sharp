# 121. PHP# has no warnings

A check of PHP# code is a compile error, or it doesn't exist. It errs only on what the spec defines, so a newer compiler refuses code that built only when the spec changes. So a new check has to be right each time it fires, and one that needs a person to judge is no part of the language. An extension adds advice of its own, at the level it chooses.

Rejected: a setting that picks what fails a build, since two projects would then speak two languages.
