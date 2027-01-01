//! Runs an extension host that was compiled to a program of its own.
//!
//! mago starts the program with the host's name and file, and talks with it over two pipes, its descriptors 3 and 4, so
//! whatever the host's code prints reaches mago's stderr. Each message is its length in bytes on a line of its own, then
//! the value as PHP's `serialize` writes it. A program that serves one request is busy until it answers, so mago starts
//! another for a second thread, which receives every bootstrap first.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::io;
use std::io::BufRead;
use std::io::BufReader;
use std::path::PathBuf;
use std::process::Child;
use std::process::ChildStdin;
use std::process::ChildStdout;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use mago_extension_api::ExtensionHost;
use mago_extension_api::Value;
use mago_extension_api::WorkerError;
use mago_extension_api::WorkerRequestHandler;

use crate::reduction;

/// Moves the pipes mago writes and reads to descriptors 3 and 4, then runs the program with no input and its output on
/// stderr.
const START: &str = "exec \"$0\" \"$@\" 3<&0 4>&1 </dev/null 1>&2";
/// The longest message a host may send.
const MAXIMUM_MESSAGE: usize = 1 << 30;
/// How deeply a message's lists may nest.
const MAXIMUM_DEPTH: usize = 512;

/// How mago starts one host's program.
#[derive(Debug, Clone)]
pub struct HostProgram {
    /// The host's name, as `[extension-hosts.<name>]` gives it.
    pub name: String,
    /// The compiled program.
    pub executable: PathBuf,
    /// The file that registers the host's worker, which the program runs.
    pub file: PathBuf,
    /// The configuration's directory, which the program starts in.
    pub directory: PathBuf,
    /// The environment variables the host's worker reads.
    pub environment: BTreeMap<String, String>,
}

/// One extension host whose program mago runs.
#[derive(Debug, Clone)]
pub struct ProcessHost(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    program: HostProgram,
    /// The requests every program receives before it serves another, each with its group.
    bootstraps: Mutex<Bootstraps>,
    /// The programs serving no request now.
    idle: Mutex<Vec<Running>>,
    reducing: AtomicBool,
}

#[derive(Debug, Default)]
struct Bootstraps {
    last: u64,
    requests: Vec<(u64, Option<u64>, Vec<Value>)>,
}

/// One started program.
#[derive(Debug)]
struct Running {
    child: Child,
    /// Dropped before the wait, so the program reads the end of its requests and exits.
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    /// The last bootstrap it received.
    replayed: u64,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.input = None;
        if let Err(error) = self.child.wait() {
            tracing::debug!("An extension host's program could not be waited for: {error}.");
        }
    }
}

impl ProcessHost {
    #[must_use]
    pub fn new(program: HostProgram) -> Self {
        Self(Arc::new(Inner {
            program,
            bootstraps: Mutex::default(),
            idle: Mutex::default(),
            reducing: AtomicBool::new(false),
        }))
    }
}

impl Inner {
    fn start(&self) -> Result<Running, WorkerError> {
        let program = &self.program;
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", START])
            .arg(&program.executable)
            .arg(&program.name)
            .arg(&program.file)
            .current_dir(&program.directory)
            .envs(&program.environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let started = mago_database::process::spawn(&mut command);
        let mut child = started.map_err(|error| self.unloaded(error.to_string()))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(self.unloaded("its program has no pipes".to_owned()));
        };
        let mut running = Running { child, input: Some(input), output: BufReader::new(output), replayed: 0 };
        match receive(&mut running.output) {
            Ok(message) if message == Value::List(vec![text("ready")]) => Ok(running),
            Ok(message) => Err(self.unloaded(format!("its program sent {message:?} before it was ready"))),
            Err(error) => Err(self.unloaded(ended(&mut running, &error))),
        }
    }

    fn unloaded(&self, message: String) -> WorkerError {
        WorkerError::Load { host: self.program.name.clone(), message, thrown: None }
    }

    fn failed(&self, message: String) -> WorkerError {
        WorkerError::Failed { host: self.program.name.clone(), message }
    }

    /// A program that has every bootstrap and serves nothing.
    fn take(&self) -> Result<Running, WorkerError> {
        let idle = lock(&self.idle).pop();
        let mut running = match idle {
            Some(running) => running,
            None => self.start()?,
        };
        let pending: Vec<(u64, Vec<Value>)> = lock(&self.bootstraps)
            .requests
            .iter()
            .filter(|(sequence, _, _)| *sequence > running.replayed)
            .map(|(sequence, _, request)| (*sequence, request.clone()))
            .collect();
        for (sequence, request) in pending {
            self.serve(&mut running, request, &mut no_queries)?;
            running.replayed = sequence;
        }

        Ok(running)
    }

    fn give_back(&self, running: Running) {
        lock(&self.idle).push(running);
    }

    /// Serves `request` with `running`, answering its codebase queries with `handler`.
    fn serve(
        &self,
        running: &mut Running,
        request: Vec<Value>,
        handler: &mut dyn WorkerRequestHandler,
    ) -> Result<Vec<Value>, WorkerError> {
        let mut message = Value::List(request);
        loop {
            let sent = running
                .input
                .as_mut()
                .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))
                .and_then(|input| send(input, &message));
            let asked = match sent.and_then(|()| next_question(&mut running.output)) {
                Ok(asked) => asked,
                Err(error) => return Err(self.failed(ended(running, &error))),
            };
            let Value::List(asked) = asked else {
                return Err(self.failed("its program sent no list".to_owned()));
            };
            message = match asked.as_slice() {
                [kind, Value::List(query)] if *kind == text("query") => Value::List(match handler.handle(query) {
                    Ok(answer) => vec![Value::Bool(true), Value::List(answer)],
                    Err(error) => vec![Value::Bool(false), Value::String(error)],
                }),
                [kind, Value::Bool(true), Value::List(response)] if *kind == text("done") => {
                    return Ok(response.clone());
                }
                [kind, Value::Bool(false), Value::String(why)] if *kind == text("done") => {
                    let message = String::from_utf8_lossy(why).into();

                    return Err(WorkerError::Remote { host: self.program.name.clone(), message });
                }
                _ => return Err(self.failed("its worker answered with no response".to_owned())),
            };
        }
    }

    /// Serves one request with a program that is free, which stays for the next one unless it broke off.
    fn run(&self, request: Vec<Value>, handler: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
        let mut running = self.take()?;
        let response = self.serve(&mut running, request, handler);
        if !matches!(response, Err(WorkerError::Failed { .. })) {
            self.give_back(running);
        }

        response
    }

    /// Collects the state of every program that served, and reduces it all in one of them.
    fn reduce(&self) -> Result<Vec<Value>, WorkerError> {
        let mut collected = std::mem::take(&mut *lock(&self.idle));
        let mut responses = Vec::with_capacity(collected.len());
        let mut reducers = false;
        for running in &mut collected {
            let response = self.serve(running, reduction::collect_request(), &mut no_queries)?;
            reducers |= reduction::decode_collect_response(&response)?;
            responses.push(response);
        }
        lock(&self.idle).append(&mut collected);
        if !reducers {
            return Ok(Vec::new());
        }

        let answer = self.run(reduction::reduce_request(&responses)?, &mut no_queries)?;

        reduction::decode_reduce_response(&answer)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if self.reducing.load(Ordering::Acquire)
            && let Err(error) = self.reduce()
        {
            tracing::warn!(host = %self.program.name, error = %error, "Extension worker reduction failed.");
        }
    }
}

impl ExtensionHost for ProcessHost {
    fn broadcast(&self, request: &[Value]) -> Result<Vec<Value>, WorkerError> {
        Ok(self.broadcast_sequence(None, &[request.to_vec()])?.pop().unwrap_or_default())
    }

    fn broadcast_sequence(&self, group: Option<u64>, requests: &[Vec<Value>]) -> Result<Vec<Vec<Value>>, WorkerError> {
        let mut running = self.0.take()?;
        let responses = requests
            .iter()
            .map(|request| self.0.serve(&mut running, request.clone(), &mut no_queries))
            .collect::<Result<Vec<_>, _>>()?;

        let mut bootstraps = lock(&self.0.bootstraps);
        if group.is_some() {
            bootstraps.requests.retain(|(_, of, _)| *of != group);
        }
        for request in requests {
            bootstraps.last += 1;
            let sequence = bootstraps.last;
            bootstraps.requests.push((sequence, group, request.clone()));
        }
        running.replayed = bootstraps.last;
        drop(bootstraps);
        self.0.give_back(running);

        Ok(responses)
    }

    fn request(
        &self,
        request: Vec<Value>,
        _running: Option<&dyn Display>,
        handler: &mut dyn WorkerRequestHandler,
    ) -> Result<Vec<Value>, WorkerError> {
        self.0.run(request, handler)
    }

    fn enable_worker_reduction(&self) {
        self.0.reducing.store(true, Ordering::Release);
    }

    fn reduce(&self) -> Result<Vec<Value>, WorkerError> {
        self.0.reduce()
    }
}

/// Why a program that broke off its messages did, with how it exited.
fn ended(running: &mut Running, error: &io::Error) -> String {
    running.input = None;
    match running.child.wait() {
        Ok(status) => format!("its program ended with {status}: {error}"),
        Err(_) => error.to_string(),
    }
}

/// The next message that waits for an answer or ends the request, passing over the units the worker says it started.
fn next_question(output: &mut impl BufRead) -> io::Result<Value> {
    loop {
        let message = receive(output)?;
        if !matches!(&message, Value::List(parts) if parts.first() == Some(&text("progress"))) {
            return Ok(message);
        }
    }
}

fn send(input: &mut impl io::Write, message: &Value) -> io::Result<()> {
    let mut written = Vec::new();
    write_value(message, &mut written);
    writeln!(input, "{}", written.len())?;
    input.write_all(&written)?;
    input.flush()
}

fn receive(output: &mut impl BufRead) -> io::Result<Value> {
    let mut line = String::new();
    if output.read_line(&mut line)? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "it sent no more messages"));
    }
    let length = line.trim_end().parse::<usize>().ok().filter(|&length| length <= MAXIMUM_MESSAGE);
    let Some(length) = length else {
        return Err(unreadable());
    };
    let mut written = vec![0; length];
    output.read_exact(&mut written)?;
    let mut rest = written.as_slice();

    match read_value(&mut rest, 0) {
        Some(message) if rest.is_empty() => Ok(message),
        _ => Err(unreadable()),
    }
}

fn unreadable() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "it sent a message mago can't read")
}

fn write_value(value: &Value, written: &mut Vec<u8>) {
    match value {
        Value::Null => written.extend_from_slice(b"N;"),
        Value::Bool(bool) => written.extend_from_slice(if *bool { b"b:1;" } else { b"b:0;" }),
        Value::Int(int) => written.extend(format!("i:{int};").into_bytes()),
        Value::Float(float) => {
            let digits = if float.is_nan() {
                "NAN".to_owned()
            } else if float.is_infinite() {
                if *float > 0.0 { "INF" } else { "-INF" }.to_owned()
            } else {
                float.to_string()
            };
            written.extend(format!("d:{digits};").into_bytes());
        }
        Value::String(bytes) => write_string(bytes, written),
        Value::List(values) => {
            written.extend(format!("a:{}:{{", values.len()).into_bytes());
            for (index, value) in values.iter().enumerate() {
                written.extend(format!("i:{index};").into_bytes());
                write_value(value, written);
            }
            written.push(b'}');
        }
        Value::Map(entries) => {
            written.extend(format!("a:{}:{{", entries.len()).into_bytes());
            for (key, value) in entries {
                write_string(key, written);
                write_value(value, written);
            }
            written.push(b'}');
        }
        Value::Object { class, properties } => {
            written.extend(format!("O:{}:\"{class}\":{}:{{", class.len(), properties.len()).into_bytes());
            for (name, value) in properties {
                write_string(name.as_bytes(), written);
                write_value(value, written);
            }
            written.push(b'}');
        }
        Value::Case { enumeration, case } => {
            let length = enumeration.len() + case.len() + 1;
            written.extend(format!("E:{length}:\"{enumeration}:{case}\";").into_bytes());
        }
        Value::Shared(shared) => write_value(shared, written),
    }
}

fn write_string(bytes: &[u8], written: &mut Vec<u8>) {
    written.extend(format!("s:{}:\"", bytes.len()).into_bytes());
    written.extend_from_slice(bytes);
    written.extend_from_slice(b"\";");
}

/// The value `rest` starts with, leaving what follows it. It reads what mago takes from a host, which is every value but
/// an object and an enum's case.
fn read_value(rest: &mut &[u8], depth: usize) -> Option<Value> {
    if let Some(after) = rest.strip_prefix(b"N;") {
        *rest = after;

        return Some(Value::Null);
    }
    let (&kind, after) = rest.split_first()?;
    *rest = after.strip_prefix(b":")?;
    match kind {
        b'b' => match until(rest, b';')? {
            "0" => Some(Value::Bool(false)),
            "1" => Some(Value::Bool(true)),
            _ => None,
        },
        b'i' => until(rest, b';')?.parse().ok().map(Value::Int),
        b'd' => until(rest, b';')?.parse().ok().map(Value::Float),
        b's' => {
            let length: usize = until(rest, b':')?.parse().ok()?;
            let quoted = rest.strip_prefix(b"\"")?;
            let bytes = quoted.get(..length)?.to_vec();
            *rest = quoted.get(length..)?.strip_prefix(b"\";")?;

            Some(Value::String(bytes))
        }
        b'a' if depth < MAXIMUM_DEPTH => {
            let count: usize = until(rest, b':')?.parse().ok()?;
            *rest = rest.strip_prefix(b"{")?;
            let mut entries = Vec::new();
            let mut list = true;
            for index in 0..count {
                let key = match read_value(rest, depth + 1)? {
                    Value::Int(key) => {
                        list &= usize::try_from(key) == Ok(index);
                        key.to_string().into_bytes()
                    }
                    Value::String(key) => {
                        list = false;
                        key
                    }
                    _ => return None,
                };
                entries.push((key, read_value(rest, depth + 1)?));
            }
            *rest = rest.strip_prefix(b"}")?;

            Some(if list {
                Value::List(entries.into_iter().map(|(_, value)| value).collect())
            } else {
                Value::Map(entries)
            })
        }
        _ => None,
    }
}

/// The text before the next `end`, which is read too.
fn until<'text>(rest: &mut &'text [u8], end: u8) -> Option<&'text str> {
    let length = rest.iter().position(|&byte| byte == end)?;
    let text = std::str::from_utf8(&rest[..length]).ok()?;
    *rest = &rest[length + 1..];

    Some(text)
}

fn text(word: &str) -> Value {
    Value::String(word.as_bytes().to_vec())
}

/// Answers a worker that asks a codebase query during a request that takes none.
fn no_queries(_: &[Value]) -> Result<Vec<Value>, Vec<u8>> {
    Err(b"mago answers no codebase query during this request".to_vec())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::borrow::Cow;

    use super::*;

    #[test]
    fn a_message_is_written_as_serialize_writes_it() {
        let message = Value::List(vec![
            Value::Null,
            Value::Float(1.5),
            Value::Map(vec![(b"name".to_vec(), Value::Bool(true))]),
            Value::Object {
                class: Cow::Borrowed("App\\Span"),
                properties: vec![(Cow::Borrowed("start"), Value::Int(3))],
            },
            Value::Case { enumeration: Cow::Borrowed("App\\Level"), case: Cow::Borrowed("High") },
        ]);

        let mut written = Vec::new();
        write_value(&message, &mut written);

        assert_eq!(
            String::from_utf8(written).unwrap(),
            "a:5:{i:0;N;i:1;d:1.5;i:2;a:1:{s:4:\"name\";b:1;}i:3;O:8:\"App\\Span\":1:{s:5:\"start\";i:3;}\
             i:4;E:14:\"App\\Level:High\";}"
        );
    }

    /// A host's program, here a shell script, which reads its descriptor 3 and writes its descriptor 4.
    fn host(name: &str, script: &str) -> ProcessHost {
        use std::os::unix::fs::PermissionsExt;

        let directory = std::env::temp_dir().join(format!("mago-process-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let executable = directory.join("host");
        let say = "say() { printf '%s\\n%s' \"${#1}\" \"$1\" >&4; }\n\
                   hear() { read -r length <&3 && dd bs=1 count=\"$length\" <&3 2>/dev/null; }";
        std::fs::write(&executable, format!("#!/bin/sh\n{say}\n{script}\n")).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();

        ProcessHost::new(HostProgram {
            name: name.to_owned(),
            executable,
            file: PathBuf::from("app/host.php"),
            directory,
            environment: BTreeMap::new(),
        })
    }

    #[test]
    fn a_program_answers_a_request_after_it_asks_a_query() {
        let script = r#"echo "printed by the host"
say 'a:1:{i:0;s:5:"ready";}'
hear >/dev/null
say 'a:2:{i:0;s:5:"query";i:1;a:1:{i:0;i:7;}}'
answer=$(hear)
say "a:3:{i:0;s:4:\"done\";i:1;b:1;i:2;a:1:{i:0;$answer}}""#;
        let host = host("asks", script);

        let response = host.request(vec![text("describe")], None, &mut |query: &[Value]| Ok(query.to_vec())).unwrap();

        let answer = Value::List(vec![Value::Bool(true), Value::List(vec![Value::Int(7)])]);
        assert_eq!(response, vec![answer]);
    }

    #[test]
    fn a_program_that_ends_before_it_is_ready_is_refused_naming_its_host() {
        let host = host("silent", "exit 3");

        let error = host.broadcast(&[text("describe")]).unwrap_err().to_string();

        assert!(error.starts_with("extension host `silent` could not load: "), "{error}");
        assert!(error.contains("exit status: 3"), "{error}");
    }
}
