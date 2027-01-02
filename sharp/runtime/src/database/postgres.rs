//! One connection to PostgreSQL, whose statements are sent without a wait for the answers of those before them.
//!
//! [`Wire`] writes the messages and reads the answers, and [`drive`] carries both over the socket, in one write and one
//! read for all that is there. A statement ends in a `Sync`, so one that fails leaves those after it alone. Those of a
//! save are tied: one `Sync` follows all of them, and PostgreSQL sends their answers together.

#![expect(clippy::big_endian_bytes, reason = "PostgreSQL's binary format is big-endian")]

use std::collections::VecDeque;
use std::io;
use std::io::Write as _;
use std::pin::Pin;
use std::rc::Rc;
use std::task::Context;
use std::task::Poll;
use std::task::Waker;

use hashbrown::HashTable;
use tokio::io::AsyncRead as _;
use tokio::io::AsyncWrite as _;
use tokio::io::ReadBuf;

use super::answer::Answer;
use super::answer::Builder;
use super::answer::Column;
use super::answer::Columns;
use super::answer::Failure;
use super::answer::Rows;
use super::calls;
use super::connect::Socket;
use super::lanes;
use crate::mixed::Mixed;
use crate::value::Held;
use crate::value::Text;

/// How many prepared statements a connection keeps.
const KEPT: usize = 100;
/// How many bytes a connection keeps room for, to read into and to write from.
const ROOM: usize = 16 * 1024;
/// The bytes of a message's type and length.
const HEAD: usize = 5;

/// A statement the connection keeps prepared.
struct Kept {
    sql: Text,
    /// The number its name in PostgreSQL ends in.
    name: u64,
    parameters: Option<usize>,
    /// What it gives, once PostgreSQL said so.
    columns: Option<Columns>,
    used: u64,
}

/// A statement as it was written, and how it is sent.
enum Way {
    Prepared(u64, Columns),
    /// Prepared under the name, or for this one call.
    New(Option<u64>, String),
}

/// An answer that is on its way.
enum Expected {
    Statement {
        call: i64,
        columns: Columns,
        /// The statement that is kept once its columns arrive.
        kept: Option<Text>,
        /// Whether its own end is the end of its answer, since its `Sync` comes after others.
        tied: bool,
        /// Whether the one that begins its transaction went out before it.
        begins: bool,
    },
    Batch {
        call: i64,
        /// Whether it was sent as one message, which needs no `Sync`.
        simple: bool,
    },
    /// One that nobody waits for.
    Silent,
}

#[derive(Default)]
pub(super) struct Wire {
    out: Vec<u8>,
    sent: usize,
    driver: Option<Waker>,
    expected: VecDeque<Expected>,
    statements: HashTable<Kept>,
    named: u64,
    uses: u64,
    /// The statement that begins a transaction, which goes out with the one after it.
    beginning: Option<Text>,
    /// Whether the last answer said that a transaction is open.
    in_transaction: bool,
    builder: Builder,
    described: Option<Columns>,
    affected: u64,
    failure: Option<Failure>,
    closing: bool,
    lost: bool,
}

impl Wire {
    /// How many statements wait for their answer.
    pub(super) fn load(&self) -> usize {
        self.expected.len()
    }

    pub(super) fn is_lost(&self) -> bool {
        self.lost
    }

    /// Sends the statement with its parameters, whose answer ends the call. Gives whether the connection did not have it
    /// prepared. A `tied` one waits for [`Self::sync`].
    pub(super) fn statement(&mut self, call: i64, sql: &Text, parameters: &[Held], tied: bool) -> bool {
        if self.refuses(call) {
            return false;
        }
        if u16::try_from(parameters.len()).is_err() {
            calls::end(
                call,
                Err(Failure::lost("error encoding message to server: value too large to transmit".into())),
            );
            return false;
        }
        let way = match self.way(sql, parameters.len()) {
            Ok(way) => way,
            Err(failure) => {
                calls::end(call, Err(failure));
                return false;
            }
        };
        let begins = self.begin();
        let is_new = matches!(way, Way::New(..));
        let (columns, kept) = match way {
            Way::Prepared(name, columns) => {
                bind(&mut self.out, Some(name), parameters);

                (columns, None)
            }
            Way::New(name, text) => {
                parse(&mut self.out, name, text.as_bytes());
                message(&mut self.out, b'D', |out| {
                    out.push(b'S');
                    named(out, name);
                });
                bind(&mut self.out, name, parameters);

                (Columns::from([]), name.map(|_| sql.clone()))
            }
        };
        self.out.extend_from_slice(EXECUTE);
        if !tied {
            self.out.extend_from_slice(SYNC);
        }
        self.expect(Expected::Statement { call, columns, kept, tied, begins });

        is_new
    }

    /// Ends the statements that were tied. Where one of them fails, PostgreSQL runs none after it.
    pub(super) fn sync(&mut self) {
        if !self.lost && !self.closing {
            self.out.extend_from_slice(SYNC);
            self.expect(Expected::Silent);
        }
    }

    /// Sends statements with no parameters, which run as one. One that begins a transaction waits for the next.
    pub(super) fn batch(&mut self, call: i64, sql: &Text) {
        if self.refuses(call) {
            return;
        }
        if sql.starts_with(b"BEGIN") && !sql.contains(&b';') {
            self.beginning = Some(sql.clone());
            return calls::end(call, Ok(Answer::Done));
        }
        let simple = sql.contains(&b';');
        if simple {
            if self.beginning.is_some() {
                self.begin();
                self.out.extend_from_slice(SYNC);
                self.expect(Expected::Silent);
            }
            query(&mut self.out, sql);
        } else {
            self.begin();
            parse(&mut self.out, None, sql);
            bind(&mut self.out, None, &[]);
            self.out.extend_from_slice(EXECUTE);
            self.out.extend_from_slice(SYNC);
        }
        self.expect(Expected::Batch { call, simple });
    }

    /// Ends the transaction a holder of the connection left open, if it did.
    pub(super) fn settle(&mut self) {
        self.beginning = None;
        if !self.lost && !self.closing && (self.in_transaction || !self.expected.is_empty()) {
            query(&mut self.out, b"ROLLBACK");
            self.expect(Expected::Silent);
        }
    }

    /// Closes the connection once each statement before it was answered.
    pub(super) fn close(&mut self) {
        self.closing = true;
        message(&mut self.out, b'X', |_| {});
        self.wake();
    }

    fn refuses(&self, call: i64) -> bool {
        let refused = self.lost || self.closing;
        if refused {
            calls::end(call, Err(Failure::lost("connection closed".to_owned())));
        }

        refused
    }

    fn expect(&mut self, answer: Expected) {
        self.expected.push_back(answer);
        self.wake();
    }

    /// Has the connection's task write what is there, once the code that runs now is done with the thread.
    fn wake(&mut self) {
        if let Some(driver) = self.driver.take() {
            driver.wake();
        }
    }

    /// Sends the statement that begins a transaction. With no `Sync` after it, the statement that follows is not run
    /// where this one fails. Gives whether there was one.
    fn begin(&mut self) -> bool {
        let Some(sql) = self.beginning.take() else { return false };
        parse(&mut self.out, None, &sql);
        bind(&mut self.out, None, &[]);
        self.out.extend_from_slice(EXECUTE);

        true
    }

    fn way(&mut self, sql: &Text, given: usize) -> Result<Way, Failure> {
        self.uses += 1;
        let hash = sql.key_hash();
        let counted = |wanted: Option<usize>| match wanted {
            Some(wanted) if wanted != given => {
                Err(Failure::lost(format!("expected {wanted} parameters but got {given}")))
            }
            _ => Ok(()),
        };
        if let Some(kept) = self.statements.find_mut(hash, |kept| kept.sql.same(sql)) {
            counted(kept.parameters)?;
            kept.used = self.uses;
            if let Some(columns) = &kept.columns {
                return Ok(Way::Prepared(kept.name, Rc::clone(columns)));
            }

            // Another call prepares it right now, and nobody knows yet whether that works.
            return Ok(Way::New(None, numbered(sql).0));
        }
        let (text, parameters) = numbered(sql);
        counted(parameters)?;
        if self.statements.len() >= KEPT && !self.forget() {
            return Ok(Way::New(None, text));
        }
        self.named += 1;
        let kept = Kept { sql: Text::of(sql), name: self.named, parameters, columns: None, used: self.uses };
        self.statements.insert_unique(hash, kept, |kept| kept.sql.key_hash());

        Ok(Way::New(Some(self.named), text))
    }

    /// Closes the statement that was used longest ago.
    fn forget(&mut self) -> bool {
        let known = self.statements.iter().filter(|kept| kept.columns.is_some());
        let Some((hash, name)) = known.min_by_key(|kept| kept.used).map(|kept| (kept.sql.key_hash(), kept.name)) else {
            return false;
        };
        if let Ok(kept) = self.statements.find_entry(hash, |kept| kept.name == name) {
            kept.remove();
        }
        message(&mut self.out, b'C', |out| {
            out.push(b'S');
            named(out, Some(name));
        });

        true
    }

    /// Reads the messages that arrived whole, and gives how many bytes they have.
    fn receive(&mut self, input: &[u8]) -> usize {
        let mut read = 0;
        while let Some(length) = whole(&input[read..]).filter(|length| input.len() - read >= *length) {
            self.message(input[read], &input[read + HEAD..read + length]);
            read += length;
        }

        read
    }

    fn message(&mut self, kind: u8, body: &[u8]) {
        match kind {
            b'D' => {
                self.builder.row();
                let mut left = body.get(2..).unwrap_or_default();
                while let Some((length, rest)) = left.split_first_chunk() {
                    let length = usize::try_from(i32::from_be_bytes(*length)).ok();
                    let (value, rest) = rest.split_at(length.unwrap_or(0).min(rest.len()));
                    self.builder.value(length.map(|_| value));
                    left = rest;
                }
            }
            // The answer of a statement starts, which ends that of one that began its transaction.
            b'2' => self.builder.clear(),
            b'C' => {
                let digits = body.iter().rev().skip(1).take_while(|byte| byte.is_ascii_digit());
                let value = |(sum, place): (u64, u64), digit: &u8| {
                    (u64::from(digit - b'0').wrapping_mul(place).wrapping_add(sum), place.wrapping_mul(10))
                };
                self.affected = digits.fold((0, 1), value).0;
                self.tied_ended();
            }
            b'I' => self.tied_ended(),
            b'T' => self.described = Some(columns(body)),
            b'n' => self.described = Some(Columns::from([])),
            b'E' => {
                self.failure.get_or_insert_with(|| refusal(body));
                while let Some(Expected::Statement { tied: true, .. }) = self.expected.front() {
                    self.ended();
                    self.failure = Some(Failure::stated("25P02", NOT_RUN));
                }
            }
            // A `COPY` reads what no statement here sends.
            b'G' => {
                message(&mut self.out, b'f', |out| out.extend_from_slice(b"a statement sends no data\0"));
                if !matches!(self.expected.front(), Some(Expected::Batch { simple: true, .. })) {
                    self.out.extend_from_slice(SYNC);
                }
            }
            b'Z' => {
                self.in_transaction = body != b"I";
                self.ended();
            }
            _ => {}
        }
    }

    /// A statement came to its end, which ends the call of a tied one.
    fn tied_ended(&mut self) {
        match self.expected.front_mut() {
            Some(Expected::Statement { begins: begins @ true, .. }) => *begins = false,
            Some(Expected::Statement { tied: true, .. }) => self.ended(),
            _ => {}
        }
    }

    /// Ends the call whose answer arrived whole.
    fn ended(&mut self) {
        let (failure, described) = (self.failure.take(), self.described.take());
        let affected = std::mem::take(&mut self.affected);
        match self.expected.pop_front() {
            Some(Expected::Statement { call, columns, kept, .. }) => {
                if let Some(sql) = kept {
                    self.learn(&sql, described.as_ref());
                }
                let columns = described.unwrap_or(columns);
                let answer = match failure {
                    Some(failure) => Err(failure),
                    None => Ok(Answer::Rows(Rows { held: self.builder.finish(&columns), columns, affected })),
                };
                calls::end(call, answer);
            }
            Some(Expected::Batch { call, .. }) => calls::end(call, failure.map_or(Ok(Answer::Done), Err)),
            Some(Expected::Silent) | None => {}
        }
        self.builder.clear();
    }

    /// Keeps the statement with its columns, or forgets it where PostgreSQL refused it.
    fn learn(&mut self, sql: &Text, described: Option<&Columns>) {
        let Ok(mut entry) = self.statements.find_entry(sql.key_hash(), |kept| kept.sql.same(sql)) else {
            return;
        };
        match described {
            Some(columns) => entry.get_mut().columns = Some(Rc::clone(columns)),
            None => drop(entry.remove()),
        }
    }

    /// Ends each call that waits, since the connection is gone.
    pub(super) fn lose(&mut self, failure: &Failure) {
        self.lost = true;
        for expected in std::mem::take(&mut self.expected) {
            if let Expected::Statement { call, .. } | Expected::Batch { call, .. } = expected {
                calls::end(call, Err(self.failure.take().unwrap_or_else(|| failure.again())));
            }
        }
    }
}

/// What PostgreSQL says of a statement after one that failed.
const NOT_RUN: &str = "current transaction is aborted, commands ignored until end of transaction block";

const EXECUTE: &[u8] = b"E\0\0\0\x09\0\0\0\0\0";
const SYNC: &[u8] = b"S\0\0\0\x04";

/// How long the message at the start of the bytes is, once its length is there.
fn whole(input: &[u8]) -> Option<usize> {
    let length = input.get(1..HEAD)?.try_into().map(u32::from_be_bytes).ok()?;

    Some(1 + length as usize)
}

fn message(out: &mut Vec<u8>, kind: u8, write: impl FnOnce(&mut Vec<u8>)) {
    out.push(kind);
    length_before(out, 4, write);
}

/// What `write` writes, after its length, which counts `itself` more bytes.
fn length_before(out: &mut Vec<u8>, itself: usize, write: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    write(out);
    let length = u32::try_from(out.len() - start - 4 + itself).unwrap_or(u32::MAX);
    out[start..start + 4].copy_from_slice(&length.to_be_bytes());
}

/// A statement's name, or that of the one that is prepared for one call.
fn named(out: &mut Vec<u8>, name: Option<u64>) {
    if let Some(name) = name {
        out.push(b's');
        out.extend_from_slice(itoa::Buffer::new().format(name).as_bytes());
    }
    out.push(0);
}

fn query(out: &mut Vec<u8>, sql: &[u8]) {
    message(out, b'Q', |out| {
        out.extend_from_slice(sql);
        out.push(0);
    });
}

fn parse(out: &mut Vec<u8>, name: Option<u64>, sql: &[u8]) {
    message(out, b'P', |out| {
        named(out, name);
        out.extend_from_slice(sql);
        // No parameter's type is named, so PostgreSQL takes that of its column.
        out.extend_from_slice(&[0; 3]);
    });
}

/// Gives the statement its parameters in text, as PDO's pgsql driver sends them, and asks for each column in binary.
fn bind(out: &mut Vec<u8>, name: Option<u64>, parameters: &[Held]) {
    message(out, b'B', |out| {
        out.push(0);
        named(out, name);
        out.extend_from_slice(&[0; 2]);
        out.extend_from_slice(&u16::try_from(parameters.len()).unwrap_or(u16::MAX).to_be_bytes());
        for parameter in parameters {
            match Mixed::of_slot(parameter.slot()) {
                Mixed::Null => out.extend_from_slice(&(-1i32).to_be_bytes()),
                value => length_before(out, 0, |out| text(out, &value)),
            }
        }
        out.extend_from_slice(&[0, 1, 0, 1]);
    });
}

fn text(out: &mut Vec<u8>, value: &Mixed) {
    match value {
        Mixed::Bool(flag) => out.push(if *flag { b't' } else { b'f' }),
        Mixed::Int(number) => out.extend_from_slice(itoa::Buffer::new().format(*number).as_bytes()),
        Mixed::Float(real) => drop(write!(out, "{real}")),
        Mixed::String(text) => out.extend_from_slice(text),
        _ => {}
    }
}

/// The columns a `RowDescription` names.
fn columns(body: &[u8]) -> Columns {
    let mut columns = Vec::new();
    let mut left = body.get(2..).unwrap_or_default();
    while let Some(end) = memchr::memchr(0, left) {
        let Some(facts) = left.get(end + 1..end + 19) else { break };
        let kind = facts[6..10].try_into().map_or(0, u32::from_be_bytes);
        columns.push(Column { name: Text::of(&left[..end]), kind });
        left = &left[end + 19..];
    }

    columns.into()
}

/// What an `ErrorResponse` says.
fn refusal(body: &[u8]) -> Failure {
    let field = |wanted: u8| {
        let written = body.split(|byte| *byte == 0).find(|field| field.first() == Some(&wanted));

        written.map_or_else(String::new, |field| String::from_utf8_lossy(&field[1..]).into_owned())
    };

    Failure::stated(&field(b'C'), &field(b'M'))
}

/// The statement with each `?` placeholder PDO reads written as PostgreSQL's `$n`, outside quotes and comments, and how
/// many there are. A statement that writes `$n` itself has a count only PostgreSQL knows.
fn numbered(sql: &[u8]) -> (String, Option<usize>) {
    let sql = String::from_utf8_lossy(sql);
    let mut out = String::with_capacity(sql.len() + 8);
    let mut count = 0;
    let mut counts = true;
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
                out.push('$');
                out.push_str(itoa::Buffer::new().format(count));
            }
            _ => {
                counts &= character != '$';
                out.push(character);
            }
        }
    }

    (out, counts.then_some(count))
}

/// Carries the messages of the lane's connection until it closes.
pub(super) async fn drive(lane: i64, mut socket: Socket) {
    let mut input = Vec::with_capacity(ROOM);
    std::future::poll_fn(|context| {
        let carried = lanes::with_wire(lane, |wire| {
            let Some(wire) = wire else { return Poll::Ready(()) };
            let Err(failure) = carry(wire, &mut input, Pin::new(&mut socket), context) else {
                wire.driver = Some(context.waker().clone());
                return Poll::Pending;
            };
            wire.lose(&failure);

            Poll::Ready(())
        });
        if carried.is_pending() {
            lanes::answered(lane);
        }

        carried
    })
    .await;
    lanes::lost(lane);
}

/// Writes and reads all the socket takes and has now.
fn carry(
    wire: &mut Wire,
    input: &mut Vec<u8>,
    mut socket: Pin<&mut Socket>,
    context: &mut Context<'_>,
) -> Result<(), Failure> {
    let broken = |error: io::Error| Failure::lost(format!("error communicating with the server: {error}"));
    loop {
        while wire.sent < wire.out.len() {
            match socket.as_mut().poll_write(context, &wire.out[wire.sent..]) {
                Poll::Ready(Ok(written)) => wire.sent += written,
                Poll::Ready(Err(error)) => return Err(broken(error)),
                Poll::Pending => break,
            }
        }
        if wire.sent == wire.out.len() && wire.sent > 0 {
            wire.out.clear();
            wire.out.shrink_to(ROOM);
            wire.sent = 0;
        }
        let missing = whole(input).unwrap_or(HEAD).saturating_sub(input.len());
        if input.capacity() - input.len() < missing.max(1) {
            input.reserve(missing.max(ROOM));
        }
        let mut room = ReadBuf::uninit(input.spare_capacity_mut());
        match socket.as_mut().poll_read(context, &mut room) {
            Poll::Ready(Ok(())) => {
                let read = room.filled().len();
                if read == 0 {
                    return Err(Failure::lost("connection closed".to_owned()));
                }
                // SAFETY: the read filled so many of the bytes after the length.
                unsafe { input.set_len(input.len() + read) };
            }
            Poll::Ready(Err(error)) => return Err(broken(error)),
            Poll::Pending => return Ok(()),
        }
        let read = wire.receive(input);
        input.drain(..read);
        if input.is_empty() {
            input.shrink_to(ROOM);
        }
    }
}
