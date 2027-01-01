//! What a test and the browser say to each other, over one socket: a message is its size, the size of its bytes, a line of
//! JSON and the bytes. The test sends one command at a time. The browser answers it with a `done`, and until then asks the
//! test for each request of the page, which the test's app answers.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

use serde::{Deserialize, Serialize};

use crate::locate::Step;

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Command {
    /// Starts a visitor: what the browser knows of the test's app, its clock and its chance.
    Visit { origin: String, public: Option<String>, seed: i64, width: u32, height: u32 },
    /// Opens an address, as typed into the browser.
    Open { url: String },
    Reload,
    Back,
    Forward,
    /// Lets the page do what is due at the test's time.
    Rest,
    Resize { width: u32, height: u32 },
    Click { at: Vec<Step>, button: u8, count: u32, held: Vec<String>, force: bool },
    Hover { at: Vec<Step> },
    Fill { at: Vec<Step>, text: String },
    Type { at: Vec<Step>, text: String },
    Press { at: Option<Vec<Step>>, key: String },
    Check { at: Vec<Step>, on: bool },
    Select { at: Vec<Step>, values: Vec<String> },
    Files { at: Vec<Step>, names: Vec<String>, types: Vec<String>, sizes: Vec<usize> },
    Drag { at: Vec<Step>, to: Vec<Step> },
    Scroll { at: Option<Vec<Step>>, x: f64, y: f64 },
    Focus { at: Vec<Step> },
    /// Reads a fact of one element, such as its text.
    Read { at: Vec<Step>, what: String, name: Option<String> },
    /// Reads a fact of every element that fits.
    All { at: Vec<Step>, what: String, name: Option<String> },
    /// Waits, on the page's own time, until the element is in a state.
    Wait { at: Vec<Step>, state: String, limit: f64 },
    WaitUrl { url: String, limit: f64 },
    Evaluate { script: String },
    /// The page's title, address, HTML, or what it printed.
    Page { what: String },
    /// How the next dialogs of the page are answered.
    Dialogs { accept: bool, text: Option<String> },
    Screenshot { at: Option<Vec<Step>>, full: bool },
}

/// A command, and the test's time as it gives it.
#[derive(Debug, Deserialize)]
pub struct Call {
    pub now: f64,
    #[serde(flatten)]
    pub command: Command,
}

/// What the app answered to a request of the page.
#[derive(Debug, Deserialize)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// The test's time once the app had answered.
    pub now: f64,
    /// Why the test refused the request, in place of an answer.
    pub refused: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "is", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Reply<'a> {
    Request { method: &'a str, url: &'a str, headers: &'a [(String, String)], kind: &'a str, now: f64 },
    Done { now: f64, url: &'a str, value: serde_json::Value },
    Failed { now: f64, url: &'a str, error: String },
}

/// One message as it came.
pub struct Message {
    pub json: Vec<u8>,
    pub bytes: Vec<u8>,
}

pub struct Wire {
    stream: UnixStream,
    out: Vec<u8>,
}

impl Wire {
    pub fn new(stream: UnixStream) -> Self {
        Self { stream, out: Vec::new() }
    }

    /// Reads the next message, or `None` once the test is gone.
    pub fn read(&mut self) -> io::Result<Option<Message>> {
        let mut head = [0; 8];
        if let Err(error) = self.stream.read_exact(&mut head) {
            return if error.kind() == io::ErrorKind::UnexpectedEof { Ok(None) } else { Err(error) };
        }
        let size = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]) as usize;
        let mut json = vec![0; size(0)];
        self.stream.read_exact(&mut json)?;
        let mut bytes = vec![0; size(4)];
        self.stream.read_exact(&mut bytes)?;

        Ok(Some(Message { json, bytes }))
    }

    pub fn send(&mut self, reply: &Reply, bytes: &[u8]) -> io::Result<()> {
        self.out.clear();
        self.out.extend_from_slice(&[0; 8]);
        serde_json::to_writer(&mut self.out, reply)?;
        let json = u32::try_from(self.out.len() - 8).map_err(io::Error::other)?;
        let size = u32::try_from(bytes.len()).map_err(io::Error::other)?;
        self.out[..4].copy_from_slice(&json.to_le_bytes());
        self.out[4..8].copy_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(bytes);

        self.stream.write_all(&self.out)
    }
}
