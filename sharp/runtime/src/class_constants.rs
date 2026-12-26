// PHP's integer constants of the built-in classes: the classes that have them, then each name and value. The
// runtime declares them by name, and the compiler reads this file to write each value where it is read.

/// Classes, then the constants each of them has.
type Held = (&'static [&'static [u8]], &'static [(&'static [u8], i64)]);

pub(crate) const CLASS_CONSTANTS: &[Held] = &[
    (
        &[b"DateTimeZone"],
        &[
            (b"AFRICA", 1),
            (b"AMERICA", 2),
            (b"ANTARCTICA", 4),
            (b"ARCTIC", 8),
            (b"ASIA", 16),
            (b"ATLANTIC", 32),
            (b"AUSTRALIA", 64),
            (b"EUROPE", 128),
            (b"INDIAN", 256),
            (b"PACIFIC", 512),
            (b"UTC", 1024),
            (b"ALL", 2047),
            (b"ALL_WITH_BC", 4095),
            (b"PER_COUNTRY", 4096),
        ],
    ),
    (
        &[b"ReflectionClass", b"ReflectionObject"],
        &[
            (b"IS_IMPLICIT_ABSTRACT", 16),
            (b"IS_EXPLICIT_ABSTRACT", 64),
            (b"IS_FINAL", 32),
            (b"IS_READONLY", 0x0001_0000),
            (b"SKIP_INITIALIZATION_ON_SERIALIZE", 8),
            (b"SKIP_DESTRUCTOR", 16),
        ],
    ),
    (
        &[b"ReflectionProperty"],
        &[
            (b"IS_STATIC", 16),
            (b"IS_READONLY", 128),
            (b"IS_PUBLIC", 1),
            (b"IS_PROTECTED", 2),
            (b"IS_PRIVATE", 4),
            (b"IS_ABSTRACT", 64),
            (b"IS_PROTECTED_SET", 2048),
            (b"IS_PRIVATE_SET", 4096),
            (b"IS_VIRTUAL", 512),
            (b"IS_FINAL", 32),
        ],
    ),
    (
        &[b"ReflectionMethod"],
        &[
            (b"IS_STATIC", 16),
            (b"IS_PUBLIC", 1),
            (b"IS_PROTECTED", 2),
            (b"IS_PRIVATE", 4),
            (b"IS_ABSTRACT", 64),
            (b"IS_FINAL", 32),
        ],
    ),
    (&[b"ReflectionFunction"], &[(b"IS_DEPRECATED", 2048)]),
    (&[b"ArrayObject", b"ArrayIterator", b"RecursiveArrayIterator"], &[(b"STD_PROP_LIST", 1), (b"ARRAY_AS_PROPS", 2)]),
    (&[b"RecursiveArrayIterator"], &[(b"CHILD_ARRAYS_ONLY", 4)]),
    (
        &[b"SplDoublyLinkedList", b"SplQueue", b"SplStack"],
        &[(b"IT_MODE_LIFO", 2), (b"IT_MODE_FIFO", 0), (b"IT_MODE_DELETE", 1), (b"IT_MODE_KEEP", 0)],
    ),
    (&[b"SplPriorityQueue"], &[(b"EXTR_BOTH", 3), (b"EXTR_PRIORITY", 2), (b"EXTR_DATA", 1)]),
    (
        &[b"CachingIterator", b"RecursiveCachingIterator"],
        &[
            (b"CALL_TOSTRING", 1),
            (b"CATCH_GET_CHILD", 16),
            (b"TOSTRING_USE_KEY", 2),
            (b"TOSTRING_USE_CURRENT", 4),
            (b"TOSTRING_USE_INNER", 8),
            (b"FULL_CACHE", 256),
        ],
    ),
    (
        &[b"FilesystemIterator", b"RecursiveDirectoryIterator"],
        &[
            (b"CURRENT_MODE_MASK", 240),
            (b"CURRENT_AS_PATHNAME", 32),
            (b"CURRENT_AS_FILEINFO", 0),
            (b"CURRENT_AS_SELF", 16),
            (b"KEY_MODE_MASK", 3840),
            (b"KEY_AS_PATHNAME", 0),
            (b"FOLLOW_SYMLINKS", 0x4000),
            (b"KEY_AS_FILENAME", 256),
            (b"NEW_CURRENT_AND_KEY", 256),
            (b"OTHER_MODE_MASK", 0x7000),
            (b"SKIP_DOTS", 4096),
            (b"UNIX_PATHS", 8192),
        ],
    ),
    (
        &[b"RecursiveIteratorIterator", b"RecursiveTreeIterator"],
        &[(b"LEAVES_ONLY", 0), (b"SELF_FIRST", 1), (b"CHILD_FIRST", 2), (b"CATCH_GET_CHILD", 16)],
    ),
    (
        &[b"RecursiveTreeIterator"],
        &[
            (b"BYPASS_CURRENT", 4),
            (b"BYPASS_KEY", 8),
            (b"PREFIX_LEFT", 0),
            (b"PREFIX_MID_HAS_NEXT", 1),
            (b"PREFIX_MID_LAST", 2),
            (b"PREFIX_END_HAS_NEXT", 3),
            (b"PREFIX_END_LAST", 4),
            (b"PREFIX_RIGHT", 5),
        ],
    ),
    (
        &[b"RegexIterator", b"RecursiveRegexIterator"],
        &[
            (b"USE_KEY", 1),
            (b"INVERT_MATCH", 2),
            (b"MATCH", 0),
            (b"GET_MATCH", 1),
            (b"ALL_MATCHES", 2),
            (b"SPLIT", 3),
            (b"REPLACE", 4),
        ],
    ),
    (
        &[b"Attribute"],
        &[
            (b"TARGET_CLASS", 1),
            (b"TARGET_FUNCTION", 2),
            (b"TARGET_METHOD", 4),
            (b"TARGET_PROPERTY", 8),
            (b"TARGET_CLASS_CONSTANT", 16),
            (b"TARGET_PARAMETER", 32),
            (b"TARGET_CONSTANT", 64),
            (b"TARGET_ALL", 127),
            (b"IS_REPEATABLE", 128),
        ],
    ),
    (&[b"ReflectionAttribute"], &[(b"IS_INSTANCEOF", 2)]),
    (
        &[b"DateTimeZone"],
        &[
            (b"AFRICA", 1),
            (b"AMERICA", 2),
            (b"ANTARCTICA", 4),
            (b"ARCTIC", 8),
            (b"ASIA", 16),
            (b"ATLANTIC", 32),
            (b"AUSTRALIA", 64),
            (b"EUROPE", 128),
            (b"INDIAN", 256),
            (b"PACIFIC", 512),
            (b"UTC", 1024),
            (b"ALL", 2047),
            (b"ALL_WITH_BC", 0x0FFF),
            (b"PER_COUNTRY", 4096),
        ],
    ),
];

/// Classes, then the string constants each of them has.
type TextHeld = (&'static [&'static [u8]], &'static [(&'static [u8], &'static str)]);

pub(crate) const CLASS_TEXT_CONSTANTS: &[TextHeld] = &[(
    &[b"DateTimeInterface", b"DateTime", b"DateTimeImmutable"],
    &[
        (b"ATOM", "Y-m-d\\TH:i:sP"),
        (b"COOKIE", "l, d-M-Y H:i:s T"),
        (b"ISO8601", "Y-m-d\\TH:i:sO"),
        (b"ISO8601_EXPANDED", "X-m-d\\TH:i:sP"),
        (b"RFC822", "D, d M y H:i:s O"),
        (b"RFC850", "l, d-M-y H:i:s T"),
        (b"RFC1036", "D, d M y H:i:s O"),
        (b"RFC1123", "D, d M Y H:i:s O"),
        (b"RFC7231", "D, d M Y H:i:s \\G\\M\\T"),
        (b"RFC2822", "D, d M Y H:i:s O"),
        (b"RFC3339", "Y-m-d\\TH:i:sP"),
        (b"RFC3339_EXTENDED", "Y-m-d\\TH:i:s.vP"),
        (b"RSS", "D, d M Y H:i:s O"),
        (b"W3C", "Y-m-d\\TH:i:sP"),
    ],
)];
