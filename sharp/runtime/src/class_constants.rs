// PHP's integer constants of the built-in classes: the classes that have them, then each name and value. The
// runtime declares them by name, and the compiler reads this file to write each value where it is read.

/// Classes, then the constants each of them has.
pub(crate) const CLASS_CONSTANTS: &[(&[&[u8]], &[(&[u8], i64)])] = &[
    (
        &[b"ReflectionClass", b"ReflectionObject"],
        &[
            (b"IS_IMPLICIT_ABSTRACT", 16),
            (b"IS_EXPLICIT_ABSTRACT", 64),
            (b"IS_FINAL", 32),
            (b"IS_READONLY", 65536),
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
    (
        &[b"ReflectionFunction"],
        &[
            (b"IS_DEPRECATED", 2048),
        ],
    ),
    (
        &[b"ArrayObject", b"ArrayIterator", b"RecursiveArrayIterator"],
        &[
            (b"STD_PROP_LIST", 1),
            (b"ARRAY_AS_PROPS", 2),
        ],
    ),
    (
        &[b"RecursiveArrayIterator"],
        &[
            (b"CHILD_ARRAYS_ONLY", 4),
        ],
    ),
    (
        &[b"SplDoublyLinkedList", b"SplQueue", b"SplStack"],
        &[
            (b"IT_MODE_LIFO", 2),
            (b"IT_MODE_FIFO", 0),
            (b"IT_MODE_DELETE", 1),
            (b"IT_MODE_KEEP", 0),
        ],
    ),
    (
        &[b"SplPriorityQueue"],
        &[
            (b"EXTR_BOTH", 3),
            (b"EXTR_PRIORITY", 2),
            (b"EXTR_DATA", 1),
        ],
    ),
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
            (b"FOLLOW_SYMLINKS", 16384),
            (b"KEY_AS_FILENAME", 256),
            (b"NEW_CURRENT_AND_KEY", 256),
            (b"OTHER_MODE_MASK", 28672),
            (b"SKIP_DOTS", 4096),
            (b"UNIX_PATHS", 8192),
        ],
    ),
    (
        &[b"RecursiveIteratorIterator", b"RecursiveTreeIterator"],
        &[
            (b"LEAVES_ONLY", 0),
            (b"SELF_FIRST", 1),
            (b"CHILD_FIRST", 2),
            (b"CATCH_GET_CHILD", 16),
        ],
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
];
