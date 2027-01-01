//! What a thread knows of each SQL text it ran.

use std::cell::Cell;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::time::Duration;

use hashbrown::HashMap;

/// How many texts a thread keeps.
const MOST: usize = 1000;

/// A statement this fast shares a connection's queue with others.
const QUICK: Duration = Duration::from_millis(2);

/// And one this slow no longer does.
const SLOW: Duration = Duration::from_millis(20);

/// An SQL text.
pub(super) struct Sql {
    /// A number no other text of the thread has.
    pub id: u32,
    /// The text as the app gave it.
    pub given: std::sync::Arc<[u8]>,
    /// The text, with each `?` placeholder written as PostgreSQL's `$n`.
    pub text: String,
    /// How many placeholders it has.
    pub parameters: u16,
    /// Whether it only reads rows, and locks none.
    pub reads: bool,
    /// Whether nothing of it stays on its connection but what it wrote to tables.
    pub leaves_nothing: bool,
    quick: Cell<bool>,
    used: Cell<u64>,
}

impl Sql {
    fn new(id: u32, given: &[u8]) -> Self {
        let sql = &String::from_utf8_lossy(given);
        let (text, parameters) = numbered(sql);
        let Effects { reads, leaves_nothing } = effects(sql);

        Self {
            id,
            given: given.into(),
            text,
            parameters,
            reads,
            leaves_nothing,
            quick: Cell::new(false),
            used: Cell::new(0),
        }
    }

    /// Whether others may wait behind it on one connection.
    pub fn is_quick(&self) -> bool {
        self.reads && self.quick.get()
    }

    /// Whether it took little time so far.
    pub fn is_fast(&self) -> bool {
        self.quick.get()
    }

    /// Keeps how long the statement took, and gives whether that changes [`Self::is_quick`].
    pub fn took(&self, time: Duration) -> bool {
        let was = self.quick.replace(time < if self.quick.get() { SLOW } else { QUICK });

        self.reads && was != self.quick.get()
    }
}

#[derive(Default)]
struct Texts {
    all: HashMap<Box<[u8]>, Rc<Sql>, foldhash::fast::RandomState>,
    last: u32,
    clock: u64,
    /// The one asked for last, which the next question is often about again.
    recent: Option<Rc<Sql>>,
}

thread_local! {
    static TEXTS: RefCell<Texts> = RefCell::default();
}

/// What the thread knows of the text.
pub(super) fn of(sql: &[u8]) -> Rc<Sql> {
    TEXTS.with_borrow_mut(|texts| {
        if let Some(recent) = &texts.recent
            && *recent.given == *sql
        {
            return Rc::clone(recent);
        }
        texts.clock += 1;
        let now = texts.clock;
        if let Some(known) = texts.all.get(sql) {
            known.used.set(now);
            let known = Rc::clone(known);
            texts.recent = Some(Rc::clone(&known));

            return known;
        }
        if texts.all.len() >= MOST {
            let mut uses: Vec<u64> = texts.all.values().map(|known| known.used.get()).collect();
            let (_, middle, _) = uses.select_nth_unstable(MOST / 2);
            let middle = *middle;
            texts.all.retain(|_, known| known.used.get() > middle);
        }
        texts.last += 1;
        let made = Rc::new(Sql::new(texts.last, sql));
        made.used.set(now);
        texts.all.insert(sql.into(), Rc::clone(&made));
        texts.recent = Some(Rc::clone(&made));

        made
    })
}

/// The statement with each `?` placeholder PDO reads written as PostgreSQL's `$n`, outside quotes and comments, and how
/// many there are.
fn numbered(sql: &str) -> (String, u16) {
    let mut out = String::with_capacity(sql.len() + 8);
    let mut count = 0;
    let mut characters = sql.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\'' | '"' => {
                out.push(character);
                for inner in characters.by_ref() {
                    out.push(inner);
                    if inner == character {
                        break;
                    }
                }
            }
            '-' if characters.peek() == Some(&'-') => {
                out.push(character);
                for inner in characters.by_ref() {
                    out.push(inner);
                    if inner == '\n' {
                        break;
                    }
                }
            }
            '?' if characters.peek() == Some(&'?') => {
                characters.next();
                out.push('?');
            }
            '?' => {
                count += 1;
                let _ = write!(out, "${count}");
            }
            _ => out.push(character),
        }
    }

    (out, count)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Effects {
    reads: bool,
    leaves_nothing: bool,
}

/// One word, name or sign of an SQL text. What a string or a comment holds is left out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Piece<'sql> {
    Word(&'sql str),
    /// A name in quotes.
    Name,
    Sign(u8),
}

/// The words SQL writes before a `(` that calls no function, and the functions that change nothing of a connection.
const HARMLESS: &[&str] = &[
    "abs",
    "all",
    "and",
    "any",
    "array",
    "array_agg",
    "array_length",
    "as",
    "avg",
    "between",
    "bigint",
    "bit_length",
    "bool_and",
    "bool_or",
    "btrim",
    "by",
    "cardinality",
    "case",
    "cast",
    "ceil",
    "ceiling",
    "char",
    "char_length",
    "coalesce",
    "concat",
    "concat_ws",
    "count",
    "date",
    "date_part",
    "date_trunc",
    "datetime",
    "dense_rank",
    "distinct",
    "else",
    "every",
    "except",
    "exists",
    "extract",
    "filter",
    "first_value",
    "floor",
    "format",
    "from",
    "gen_random_uuid",
    "greatest",
    "group_concat",
    "having",
    "ifnull",
    "in",
    "initcap",
    "instr",
    "intersect",
    "is",
    "join",
    "json_agg",
    "json_array",
    "json_array_length",
    "json_build_array",
    "json_build_object",
    "json_each",
    "json_extract",
    "json_object",
    "jsonb_agg",
    "jsonb_array_elements",
    "jsonb_array_length",
    "jsonb_build_object",
    "lag",
    "last_value",
    "lateral",
    "lead",
    "least",
    "left",
    "length",
    "like",
    "limit",
    "lower",
    "lpad",
    "ltrim",
    "materialized",
    "max",
    "min",
    "mod",
    "not",
    "now",
    "ntile",
    "nullif",
    "numeric",
    "octet_length",
    "offset",
    "on",
    "or",
    "over",
    "overlay",
    "position",
    "power",
    "random",
    "rank",
    "regexp_replace",
    "replace",
    "returning",
    "reverse",
    "right",
    "round",
    "row",
    "row_number",
    "rpad",
    "rtrim",
    "select",
    "set",
    "sign",
    "similar",
    "some",
    "split_part",
    "sqrt",
    "starts_with",
    "strftime",
    "string_agg",
    "strpos",
    "substr",
    "substring",
    "sum",
    "then",
    "timestamp",
    "timestamptz",
    "to_char",
    "to_date",
    "to_json",
    "to_jsonb",
    "to_timestamp",
    "total",
    "trim",
    "trunc",
    "union",
    "unnest",
    "upper",
    "using",
    "values",
    "varchar",
    "when",
    "where",
    "within",
];

/// What a statement may leave, as its words show. A text this doesn't know the whole of reads nothing alone and may leave
/// something, which costs its connection a reset and no more.
fn effects(sql: &str) -> Effects {
    let unknown = Effects { reads: false, leaves_nothing: false };
    let lower = sql.to_ascii_lowercase();
    let Some(pieces) = pieces(&lower) else { return unknown };
    let Some(Piece::Word(first)) = pieces.first() else { return unknown };
    let has = |word: &str| pieces.contains(&Piece::Word(word));
    let writes = ["insert", "update", "delete", "merge"].into_iter().any(has);
    let starts = matches!(*first, "select" | "values" | "with" | "insert" | "update" | "delete" | "merge");
    // An `INTO` that names no table to write is a `SELECT`'s, which makes a table, also one of the connection's own.
    let makes = pieces
        .windows(2)
        .any(|pair| pair[1] == Piece::Word("into") && !matches!(pair[0], Piece::Word("insert" | "merge")));
    if !starts || makes {
        return unknown;
    }
    let end = pieces.iter().position(|piece| *piece == Piece::Sign(b';')).unwrap_or(pieces.len());
    if end + 1 < pieces.len() {
        return unknown;
    }
    for (at, pair) in pieces.windows(2).enumerate() {
        if pair[1] != Piece::Sign(b'(') {
            continue;
        }
        // `INSERT INTO table (`, `WITH name (` and `ON CONFLICT (` list columns.
        let before = at.checked_sub(1).map(|before| pieces[before]);
        let lists = match before {
            Some(Piece::Word("into" | "with" | "recursive" | "as")) => true,
            Some(Piece::Sign(b'.')) => at >= 3 && pieces[at - 3] == Piece::Word("into"),
            _ => false,
        };
        let harmless = match pair[0] {
            // A function of a named schema is the app's own.
            _ if before == Some(Piece::Sign(b'.')) => false,
            Piece::Word(word) => word == "conflict" || HARMLESS.binary_search(&word).is_ok(),
            Piece::Name => false,
            Piece::Sign(_) => true,
        };
        if !lists && !harmless {
            return unknown;
        }
    }
    let locks = has("for") && !has("substring");

    Effects { reads: !writes && !locks, leaves_nothing: true }
}

/// The pieces of an SQL text in lower case, or none where a quote or a comment has no end.
fn pieces(sql: &str) -> Option<Vec<Piece<'_>>> {
    let bytes = sql.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        let rest = &bytes[at..];
        match byte {
            b' ' | b'\t' | b'\r' | b'\n' => at += 1,
            b'-' if rest.get(1) == Some(&b'-') => at += memchr::memchr(b'\n', rest).unwrap_or(rest.len()),
            b'/' if rest.get(1) == Some(&b'*') => at += memchr::memmem::find(rest, b"*/")? + 2,
            b'\'' | b'"' | b'`' => {
                at += memchr::memchr(*byte, &rest[1..])? + 2;
                if *byte != b'\'' {
                    found.push(Piece::Name);
                }
            }
            // Text between `$tag$` and `$tag$` is no string this reads, where `$1` is a parameter.
            b'$' if !rest.get(1).is_some_and(u8::is_ascii_digit) => return None,
            // `E'\''` and its like end elsewhere.
            b'\\' => return None,
            _ if byte.is_ascii_alphanumeric() || *byte == b'_' || !byte.is_ascii() => {
                let end = rest.iter().position(|byte| {
                    !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || !byte.is_ascii())
                });
                let end = at + end.unwrap_or(rest.len());
                found.push(Piece::Word(sql.get(at..end)?));
                at = end;
            }
            _ => {
                found.push(Piece::Sign(*byte));
                at += 1;
            }
        }
    }

    Some(found)
}

#[cfg(test)]
mod tests {
    use super::Effects;
    use super::HARMLESS;
    use super::effects;
    use super::numbered;

    #[test]
    fn a_placeholder_becomes_its_number_outside_quotes_and_comments() {
        let (text, count) = numbered("SELECT '?', \"?\", ?? FROM t -- ?\nWHERE a = ? AND b = ?");

        assert_eq!(text, "SELECT '?', \"?\", ? FROM t -- ?\nWHERE a = $1 AND b = $2");
        assert_eq!(count, 2);
    }

    #[test]
    fn the_harmless_words_are_in_order() {
        assert!(HARMLESS.is_sorted());
    }

    #[test]
    fn a_statement_says_whether_it_only_reads() {
        let reads = Effects { reads: true, leaves_nothing: true };
        let writes = Effects { reads: false, leaves_nothing: true };
        let unknown = Effects { reads: false, leaves_nothing: false };
        for (sql, expected) in [
            ("SELECT \"id\", lower(name) FROM \"world\" WHERE id IN (?, ?) AND (a = ?)", reads),
            ("SELECT count(*) FROM (SELECT 1) AS page;", reads),
            ("WITH top (id) AS (SELECT id FROM t) SELECT * FROM top", reads),
            ("SELECT 'set_config(1)' -- pg_sleep(1)", reads),
            ("SELECT * FROM t WHERE id = ? FOR UPDATE", writes),
            ("INSERT INTO \"orders\" (\"id\") VALUES (?) RETURNING \"id\"", writes),
            ("INSERT INTO shop.orders (id) VALUES (?) ON CONFLICT (id) DO NOTHING", writes),
            ("UPDATE t SET a = ? WHERE b = ?", writes),
            ("WITH gone AS (DELETE FROM t RETURNING id) SELECT count(*) FROM gone", writes),
            ("SELECT set_config('app.user', ?, false)", unknown),
            ("SELECT pg_advisory_lock(?)", unknown),
            ("SELECT \"set_config\"('a', 'b', false)", unknown),
            ("SELECT pg_catalog.set_config('a', 'b', false)", unknown),
            ("SELECT app.count(1)", unknown),
            ("SET search_path = shop", unknown),
            ("SELECT 1; SET a = 1", unknown),
            ("SELECT * INTO copy FROM t", unknown),
            ("SELECT * INTO copy FROM t FOR UPDATE", unknown),
            ("WITH a AS (INSERT INTO t (id) VALUES (?) RETURNING id) SELECT * INTO TEMP copy FROM a", unknown),
            ("SELECT E'\\'' || set_config('a', 'b', false)", unknown),
            ("CREATE TEMP TABLE t (id int)", unknown),
            ("", unknown),
        ] {
            assert_eq!(effects(sql), expected, "{sql}");
        }
    }
}
