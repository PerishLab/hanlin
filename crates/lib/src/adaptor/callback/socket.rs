use std::fmt::Display;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const LIMIT: Duration = Duration::from_secs(5);

trait Stream: Read + Write {
    fn timeout(&self, limit: Duration) -> io::Result<()>;
}
impl Stream for TcpStream {
    fn timeout(&self, limit: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(limit))?;
        self.set_write_timeout(Some(limit))
    }
}
#[cfg(unix)]
impl Stream for std::os::unix::net::UnixStream {
    fn timeout(&self, limit: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(limit))?;
        self.set_write_timeout(Some(limit))
    }
}

pub struct Link(WebSocket<Box<dyn Stream>>);
impl Link {
    pub fn open(endpoint: &str) -> io::Result<Self> {
        let (stream, url): (Box<dyn Stream>, &str) =
            if let Some(path) = endpoint.strip_prefix("unix://") {
                (unix(path)?, "ws://localhost/")
            } else if let Some(addr) = endpoint.strip_prefix("ws://") {
                let normalized = addr
                    .strip_prefix("localhost:")
                    .map(|port| format!("127.0.0.1:{port}"));
                let addr: SocketAddr = normalized
                    .as_deref()
                    .unwrap_or(addr)
                    .parse()
                    .map_err(io::Error::other)?;
                if !addr.ip().is_loopback() {
                    return Err(io::Error::other(
                        "unsupported: non-loopback callback endpoint",
                    ));
                }
                (
                    Box::new(TcpStream::connect_timeout(&addr, LIMIT)?),
                    endpoint,
                )
            } else {
                return Err(io::Error::other(
                    "unsupported endpoint: expected unix:// or loopback ws://",
                ));
            };
        stream.timeout(LIMIT)?;
        let (socket, _) = tungstenite::client(url, stream).map_err(other)?;
        Ok(Self(socket))
    }
    pub fn send(&mut self, text: String) -> io::Result<()> {
        self.0.send(Message::text(text)).map_err(other)
    }
    pub fn read(&mut self, deadline: Instant) -> io::Result<String> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "callback timed out",
                ));
            }
            self.0.get_ref().timeout(remaining)?;
            match self.0.read().map_err(other)? {
                Message::Text(data) => return Ok(data.to_string()),
                Message::Ping(_) => self.0.flush().map_err(other)?,
                Message::Close(_) => return Err(io::Error::other("callback endpoint closed")),
                _ => continue,
            }
        }
    }
}
#[cfg(unix)]
fn unix(path: &str) -> io::Result<Box<dyn Stream>> {
    if !std::path::Path::new(path).is_absolute() {
        return Err(io::Error::other("unix callback endpoint must be absolute"));
    }
    Ok(Box::new(std::os::unix::net::UnixStream::connect(path)?))
}
#[cfg(not(unix))]
fn unix(_: &str) -> io::Result<Box<dyn Stream>> {
    Err(io::Error::other(
        "Unix callback endpoint unsupported on this host",
    ))
}
fn other(error: impl Display) -> io::Error {
    io::Error::other(error.to_string())
}
