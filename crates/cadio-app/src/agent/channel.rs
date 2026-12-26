//! The local IPC endpoint, the token, and one request per line.
//!
//! A request is a line of JSON, an answer is a line of JSON, and nothing else is on the wire. The
//! token is checked here, before a handler ever sees the request, so "may this client call" and "what
//! does the call do" cannot be confused.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::transport::{
    DirPolicy, LocalListener, LocalStream, default_run_dir, fresh_token, same_token,
    write_private_file,
};
use super::{Request, Response};

/// One request is one line; a longer line is refused and the connection closed.
pub const MAX_LINE: usize = 1 << 20;

/// One server answer is one line; large registry listings (`system.commands`) and PNG captures
/// exceed the 1 MiB inbound request cap while staying bounded against unbounded reads.
pub const MAX_RESPONSE_LINE: usize = 8 << 20;

/// The channel as the window or a headless host owns it.
pub struct Channel {
    socket: PathBuf,
    token_path: PathBuf,
    token: String,
    listener: LocalListener,
    clients: Arc<AtomicUsize>,
}

impl Channel {
    /// Open the default private runtime location (`$XDG_RUNTIME_DIR/cadio/` or
    /// `$XDG_CACHE_HOME/cadio/run` on Unix; `%LOCALAPPDATA%\cadio\run` on Windows). Never a
    /// world-writable shared temp directory.
    pub fn open() -> std::io::Result<Self> {
        Self::open_in(&run_dir()?)
    }

    /// Open in a stated directory, which is what a test uses.
    pub fn open_in(dir: &Path) -> std::io::Result<Self> {
        let socket = dir.join("agent.sock");
        let listener = LocalListener::bind(&socket, DirPolicy::EnsurePrivate, false)?;

        let token = fresh_token()?;
        let token_path = dir.join("agent.token");
        if let Err(err) = write_private_file(&token_path, token.as_bytes()) {
            listener.close();
            return Err(err);
        }

        Ok(Self {
            socket,
            token_path,
            token,
            listener,
            clients: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn token_path(&self) -> &Path {
        &self.token_path
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// How many clients are connected. Shared with the status surface.
    pub fn clients(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.clients)
    }

    /// Wait for one client. The caller decides what thread the work runs on, which is what lets a
    /// window keep its document on the thread that paints it.
    pub fn accept(&self) -> std::io::Result<Connection> {
        let stream = self.listener.accept()?;
        self.clients.fetch_add(1, Ordering::Relaxed);
        Ok(Connection {
            reader: BufReader::new(stream.try_clone()?),
            stream,
            token: self.token.clone(),
            clients: Arc::clone(&self.clients),
        })
    }

    /// Answer requests until the listener fails, on this thread.
    pub fn serve<H>(self, mut handler: H) -> std::io::Result<()>
    where
        H: FnMut(Request) -> Response,
    {
        loop {
            let mut connection = self.accept()?;
            loop {
                match connection.next_request() {
                    None => break,
                    Some(Err(error)) => return Err(error),
                    Some(Ok(Next::Closed)) => break,
                    Some(Ok(Next::Refused { response, close })) => {
                        connection.answer(&response)?;
                        if close {
                            break;
                        }
                    }
                    Some(Ok(Next::Request(request))) => {
                        let response = handler(request);
                        connection.answer(&response)?;
                    }
                }
            }
        }
    }

    /// Remove the endpoint and the token: closing the channel leaves nothing to connect to.
    pub fn close(&self) {
        self.listener.close();
        let _ = std::fs::remove_file(&self.token_path);
    }
}

/// What came off the wire.
pub enum Next {
    /// A request to run.
    Request(Request),
    /// A refusal the channel decided itself — a line that is not JSON, or a token that does not
    /// match. `close` says whether the connection ends after the answer.
    Refused { response: Response, close: bool },
    /// The client closed its end.
    Closed,
}

/// One client, one request at a time.
///
/// The reader is kept across requests on purpose: a client may send two lines in one write, and a
/// buffer made per request would swallow the second line — the first request answered, the second
/// silently dropped.
pub struct Connection {
    stream: LocalStream,
    reader: BufReader<LocalStream>,
    token: String,
    clients: Arc<AtomicUsize>,
}

impl Connection {
    /// A shutdown handle for a window that stops listening while a client is idle.
    #[cfg(feature = "nsh-workbench")]
    pub(crate) fn socket_handle(&self) -> std::io::Result<LocalStream> {
        self.stream.try_clone()
    }

    /// The next thing the client said, if anything.
    pub fn next_request(&mut self) -> Option<std::io::Result<Next>> {
        let mut line = Vec::new();
        match read_line(&mut self.reader, &mut line, MAX_LINE) {
            Ok(Read::Eof) => Some(Ok(Next::Closed)),
            Ok(Read::TooLong) => Some(Ok(Next::Refused {
                response: Response::refused(
                    "too_large",
                    format!("a request is one line of at most {MAX_LINE} bytes"),
                ),
                // Nothing can be trusted about the rest of a line this long.
                close: true,
            })),
            Ok(Read::Line) => {
                let request: Request = match serde_json::from_slice(&line) {
                    Ok(request) => request,
                    Err(error) => {
                        return Some(Ok(Next::Refused {
                            response: Response::refused(
                                "bad_request",
                                format!(
                                    "a request is a JSON object with `id` and `params`: {error}"
                                ),
                            ),
                            // The line was consumed, so the next one may be well formed.
                            close: false,
                        }));
                    }
                };
                if !same_token(&request.token, &self.token) {
                    return Some(Ok(Next::Refused {
                        response: Response::refused(
                            "unauthorized",
                            "this request does not carry the token of the running Cadio; read it \
                             from the token file the status surface names",
                        ),
                        // A client that does not hold the token is not served further.
                        close: true,
                    }));
                }
                Some(Ok(Next::Request(request)))
            }
            Err(error) => Some(Err(error)),
        }
    }

    /// Answer what was just read, or the refusal the channel decided.
    pub fn answer(&mut self, response: &Response) -> std::io::Result<()> {
        write_line(&mut self.stream, response)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.clients.fetch_sub(1, Ordering::Relaxed);
    }
}

enum Read {
    Line,
    TooLong,
    Eof,
}

fn read_line(
    reader: &mut BufReader<LocalStream>,
    into: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<Read> {
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(if into.is_empty() {
                Read::Eof
            } else {
                Read::Line
            });
        }
        match available.iter().position(|byte| *byte == b'\n') {
            Some(index) => {
                // The cap counts the line, not the buffer: a line that ends under the newline is
                // still too long, and JSON allows trailing whitespace, so a padded request is a
                // valid request that must not slip past the limit.
                let too_long = into.len() + index > max_bytes;
                into.extend_from_slice(&available[..index]);
                reader.consume(index + 1);
                return Ok(if too_long { Read::TooLong } else { Read::Line });
            }
            None => {
                if into.len() + available.len() > max_bytes {
                    return Ok(Read::TooLong);
                }
                into.extend_from_slice(available);
                let taken = available.len();
                reader.consume(taken);
            }
        }
    }
}

fn write_line(writer: &mut LocalStream, response: &Response) -> std::io::Result<()> {
    let text = serde_json::to_string(response).unwrap_or_else(|_| {
        r#"{"ok":false,"error":{"kind":"internal","message":"the answer did not serialize"}}"#
            .to_owned()
    });
    writer.write_all(text.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Send one request and read one answer.
pub fn call(socket: &Path, request: &Request) -> std::io::Result<Response> {
    let mut stream = LocalStream::connect(socket)?;
    let text = serde_json::to_string(request)
        .map_err(|error| std::io::Error::other(format!("a request serializes: {error}")))?;
    stream.write_all(text.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    match read_line(&mut reader, &mut line, MAX_RESPONSE_LINE)? {
        Read::Line => serde_json::from_slice(&line)
            .map_err(|error| std::io::Error::other(format!("an answer is JSON: {error}"))),
        Read::TooLong => Err(std::io::Error::other(format!(
            "the channel answer exceeded the {MAX_RESPONSE_LINE}-byte response limit"
        ))),
        Read::Eof => Err(std::io::Error::other(
            "the channel closed without answering",
        )),
    }
}

/// Whether a local IPC listener answers at this endpoint path.
pub fn listening(socket: &Path) -> bool {
    LocalStream::is_listening(socket)
}

/// Where the channel lives. `CADIO_AGENT_DIR` overrides it, which is how two windows and the tests
/// keep their own endpoints.
pub fn run_dir() -> std::io::Result<PathBuf> {
    default_run_dir()
}
