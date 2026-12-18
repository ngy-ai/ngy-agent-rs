//! A minimal RFC 6455 client for the browser's local DevTools socket.
//!
//! Only what CDP needs: one text request at a time, text/continuation frames,
//! ping/pong and close. No extensions are negotiated, so frames are plain.
//! Reads are bounded by a caller deadline; a partial frame stays in the buffer
//! when the deadline passes, so no bytes are lost across calls.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use base64::Engine as _;
use sha1::{Digest, Sha1};

const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const HANDSHAKE_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

#[derive(Debug)]
pub enum WsError {
    Io(io::Error),
    Timeout,
    Closed,
    Protocol(String),
}

impl std::fmt::Display for WsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WsError::Io(error) => write!(formatter, "{error}"),
            WsError::Timeout => write!(formatter, "timed out"),
            WsError::Closed => write!(formatter, "connection closed"),
            WsError::Protocol(detail) => write!(formatter, "{detail}"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Frame {
    pub fin: bool,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

fn encode_frame(opcode: u8, fin: bool, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push((if fin { 0x80 } else { 0 }) | (opcode & 0x0f));
    let length = payload.len();
    if length < 126 {
        out.push(0x80 | length as u8);
    } else if length <= 0xffff {
        out.push(0x80 | 126);
        out.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(length as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (index, byte) in payload.iter().enumerate() {
        out.push(byte ^ mask[index % 4]);
    }
    out
}

fn parse_frame(buffer: &[u8]) -> Result<Option<(Frame, usize)>, WsError> {
    if buffer.len() < 2 {
        return Ok(None);
    }
    if buffer[0] & 0x70 != 0 {
        return Err(WsError::Protocol(
            "WebSocket frame uses unsupported reserved bits".to_string(),
        ));
    }
    let fin = buffer[0] & 0x80 != 0;
    let opcode = buffer[0] & 0x0f;
    let masked = buffer[1] & 0x80 != 0;
    let length7 = usize::from(buffer[1] & 0x7f);
    let mut offset = 2;
    let payload_len = match length7 {
        126 => {
            if buffer.len() < offset + 2 {
                return Ok(None);
            }
            let length = usize::from(u16::from_be_bytes([buffer[2], buffer[3]]));
            offset += 2;
            length
        }
        127 => {
            if buffer.len() < offset + 8 {
                return Ok(None);
            }
            let length = u64::from_be_bytes(buffer[2..10].try_into().expect("eight-byte length"));
            if length > MAX_MESSAGE_BYTES as u64 {
                return Err(WsError::Protocol(
                    "WebSocket frame is larger than the limit".to_string(),
                ));
            }
            offset += 8;
            length as usize
        }
        other => other,
    };
    let mask = if masked {
        if buffer.len() < offset + 4 {
            return Ok(None);
        }
        let mask = [
            buffer[offset],
            buffer[offset + 1],
            buffer[offset + 2],
            buffer[offset + 3],
        ];
        offset += 4;
        Some(mask)
    } else {
        None
    };
    let end = offset.saturating_add(payload_len);
    if buffer.len() < end {
        return Ok(None);
    }
    let mut payload = buffer[offset..end].to_vec();
    if let Some(mask) = mask {
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
    }
    Ok(Some((
        Frame {
            fin,
            opcode,
            payload,
        },
        end,
    )))
}

fn remaining_until(deadline: Instant) -> Result<Duration, WsError> {
    let now = Instant::now();
    if deadline <= now {
        return Err(WsError::Timeout);
    }
    Ok(deadline - now)
}

pub struct WebSocket {
    stream: TcpStream,
    buffer: Vec<u8>,
    fragments: Vec<u8>,
    fragment_opcode: Option<u8>,
}

impl WebSocket {
    pub fn connect(url: &str, deadline: Instant) -> Result<Self, WsError> {
        let parsed = url::Url::parse(url)
            .map_err(|error| WsError::Protocol(format!("invalid WebSocket URL: {error}")))?;
        if parsed.scheme() != "ws" {
            return Err(WsError::Protocol(format!(
                "unsupported WebSocket scheme '{}'",
                parsed.scheme()
            )));
        }
        let host = parsed
            .host_str()
            .ok_or_else(|| WsError::Protocol("WebSocket URL has no host".to_string()))?;
        let port = parsed.port().unwrap_or(80);
        let mut path = parsed.path().to_string();
        if path.is_empty() {
            path.push('/');
        }
        if let Some(query) = parsed.query() {
            path.push('?');
            path.push_str(query);
        }

        let addresses: Vec<_> = (host, port)
            .to_socket_addrs()
            .map_err(WsError::Io)?
            .collect();
        if addresses.is_empty() {
            return Err(WsError::Protocol(format!("no address for {host}:{port}")));
        }
        let mut last_error = None;
        let mut stream = None;
        for address in addresses {
            let remaining = remaining_until(deadline)?;
            match TcpStream::connect_timeout(&address, remaining) {
                Ok(connected) => {
                    stream = Some(connected);
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        let mut stream = match stream {
            Some(stream) => stream,
            None => return Err(WsError::Io(last_error.expect("at least one address"))),
        };
        let _ = stream.set_nodelay(true);

        let key = base64::engine::general_purpose::STANDARD
            .encode(&uuid::Uuid::new_v4().into_bytes()[..]);
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\n\
Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.set_write_timeout(Some(Duration::from_secs(10))).ok();
        stream.write_all(request.as_bytes()).map_err(WsError::Io)?;
        stream.flush().map_err(WsError::Io)?;

        let mut raw = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            if let Some(position) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
                break position + 4;
            }
            if raw.len() > 64 * 1024 {
                return Err(WsError::Protocol(
                    "WebSocket handshake response is too large".to_string(),
                ));
            }
            let remaining = remaining_until(deadline)?;
            stream
                .set_read_timeout(Some(
                    remaining
                        .min(Duration::from_millis(500))
                        .max(Duration::from_millis(1)),
                ))
                .map_err(WsError::Io)?;
            match stream.read(&mut chunk) {
                Ok(0) => return Err(WsError::Closed),
                Ok(count) => raw.extend_from_slice(&chunk[..count]),
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        || error.kind() == io::ErrorKind::TimedOut =>
                {
                    if Instant::now() >= deadline {
                        return Err(WsError::Timeout);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(WsError::Io(error)),
            }
        };
        let header_text = String::from_utf8_lossy(&raw[..header_end]);
        let status_ok = header_text
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            == Some("101");
        if !status_ok {
            let first_line = header_text.lines().next().unwrap_or_default();
            return Err(WsError::Protocol(format!(
                "WebSocket handshake failed: {first_line}"
            )));
        }
        let mut hasher = Sha1::new();
        hasher.update(key.as_bytes());
        hasher.update(HANDSHAKE_GUID.as_bytes());
        let expected_accept = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
        let accept = header_text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("sec-websocket-accept")
                .then(|| value.trim().to_string())
        });
        if accept.as_deref() != Some(expected_accept.as_str()) {
            return Err(WsError::Protocol(
                "WebSocket handshake returned an unexpected accept key".to_string(),
            ));
        }
        let leftover = raw[header_end..].to_vec();
        Ok(Self {
            stream,
            buffer: leftover,
            fragments: Vec::new(),
            fragment_opcode: None,
        })
    }

    pub fn send_text(&mut self, text: &str) -> Result<(), WsError> {
        self.write_frame(0x1, text.as_bytes())
    }

    fn write_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), WsError> {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        let frame = encode_frame(
            opcode,
            true,
            payload,
            [bytes[0], bytes[1], bytes[2], bytes[3]],
        );
        self.stream.write_all(&frame).map_err(WsError::Io)?;
        self.stream.flush().map_err(WsError::Io)
    }

    fn take_frame(&mut self) -> Result<Option<Frame>, WsError> {
        let Some((frame, consumed)) = parse_frame(&self.buffer)? else {
            return Ok(None);
        };
        self.buffer.drain(..consumed);
        Ok(Some(frame))
    }

    fn read_more(&mut self, deadline: Instant) -> Result<Option<usize>, WsError> {
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let remaining = match remaining_until(deadline) {
                Ok(remaining) => remaining,
                Err(_) => return Ok(None),
            };
            self.stream
                .set_read_timeout(Some(
                    remaining
                        .min(Duration::from_millis(500))
                        .max(Duration::from_millis(1)),
                ))
                .map_err(WsError::Io)?;
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(WsError::Closed),
                Ok(count) => {
                    if self.buffer.len() + count > MAX_MESSAGE_BYTES {
                        return Err(WsError::Protocol(
                            "WebSocket message is larger than the limit".to_string(),
                        ));
                    }
                    self.buffer.extend_from_slice(&chunk[..count]);
                    return Ok(Some(count));
                }
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        || error.kind() == io::ErrorKind::TimedOut =>
                {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(WsError::Io(error)),
            }
        }
    }

    /// One complete text message, or `None` when `deadline` passes first.
    pub fn recv_text(&mut self, deadline: Instant) -> Result<Option<String>, WsError> {
        loop {
            if let Some(frame) = self.take_frame()? {
                match frame.opcode {
                    0x9 => {
                        self.write_frame(0xA, &frame.payload)?;
                        continue;
                    }
                    0xA => continue,
                    0x8 => return Err(WsError::Closed),
                    0x1 | 0x2 => {
                        if self.fragment_opcode.is_some() {
                            return Err(WsError::Protocol(
                                "unexpected data frame inside a fragmented message".to_string(),
                            ));
                        }
                        if frame.fin {
                            if frame.opcode == 0x1 {
                                return Ok(Some(
                                    String::from_utf8_lossy(&frame.payload).into_owned(),
                                ));
                            }
                            continue;
                        }
                        self.fragment_opcode = Some(frame.opcode);
                        self.fragments = frame.payload;
                        if self.fragments.len() > MAX_MESSAGE_BYTES {
                            return Err(WsError::Protocol(
                                "WebSocket message is larger than the limit".to_string(),
                            ));
                        }
                    }
                    0x0 => {
                        let Some(opcode) = self.fragment_opcode else {
                            return Err(WsError::Protocol(
                                "unexpected continuation frame".to_string(),
                            ));
                        };
                        if self.fragments.len() + frame.payload.len() > MAX_MESSAGE_BYTES {
                            return Err(WsError::Protocol(
                                "WebSocket message is larger than the limit".to_string(),
                            ));
                        }
                        self.fragments.extend_from_slice(&frame.payload);
                        if frame.fin {
                            self.fragment_opcode = None;
                            let payload = std::mem::take(&mut self.fragments);
                            if opcode == 0x1 {
                                return Ok(Some(String::from_utf8_lossy(&payload).into_owned()));
                            }
                        }
                    }
                    opcode => {
                        return Err(WsError::Protocol(format!(
                            "unsupported WebSocket opcode {opcode}"
                        )));
                    }
                }
            }
            match self.read_more(deadline)? {
                Some(_) => continue,
                None => return Ok(None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_lengths_round_trip() {
        for length in [0usize, 5, 125, 126, 1_000, 65_535, 70_000] {
            let payload: Vec<u8> = (0..length).map(|index| (index % 251) as u8).collect();
            let encoded = encode_frame(0x1, true, &payload, [1, 2, 3, 4]);
            let (frame, consumed) = parse_frame(&encoded).unwrap().expect("complete frame");
            assert_eq!(consumed, encoded.len());
            assert!(frame.fin);
            assert_eq!(frame.opcode, 0x1);
            assert_eq!(frame.payload, payload, "length {length}");
        }
    }

    #[test]
    fn unmasked_server_frames_parse() {
        let mut encoded = vec![0x81, 5];
        encoded.extend_from_slice(b"hello");
        let (frame, consumed) = parse_frame(&encoded).unwrap().expect("complete frame");
        assert_eq!(consumed, encoded.len());
        assert_eq!(frame.payload, b"hello");
        assert!(parse_frame(&encoded[..3]).unwrap().is_none());
    }

    fn encode_unmasked(opcode: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![(if fin { 0x80 } else { 0 }) | opcode];
        let length = payload.len();
        if length < 126 {
            out.push(length as u8);
        } else if length <= 0xffff {
            out.push(126);
            out.extend_from_slice(&(length as u16).to_be_bytes());
        } else {
            out.push(127);
            out.extend_from_slice(&(length as u64).to_be_bytes());
        }
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn fragmented_ping_and_large_frames_are_handled() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let count = stream.read(&mut byte).unwrap();
                if count == 0 {
                    break;
                }
                request.push(byte[0]);
            }
            let text = String::from_utf8_lossy(&request);
            let key = text
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("sec-websocket-key")
                        .then(|| value.trim().to_string())
                })
                .unwrap();
            let mut hasher = Sha1::new();
            hasher.update(key.as_bytes());
            hasher.update(HANDSHAKE_GUID.as_bytes());
            let accept = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\
Connection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .unwrap();
            stream
                .write_all(&encode_unmasked(0x9, true, b"hi"))
                .unwrap();
            stream
                .write_all(&encode_unmasked(0x1, false, b"hel"))
                .unwrap();
            stream
                .write_all(&encode_unmasked(0x0, true, b"lo"))
                .unwrap();
            let large: Vec<u8> = (0..70_001).map(|index| b'a' + (index % 26) as u8).collect();
            stream
                .write_all(&encode_unmasked(0x1, true, &large))
                .unwrap();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut pong = [0u8; 32];
            let _ = stream.read(&mut pong);
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut ws =
            WebSocket::connect(&format!("ws://{address}/devtools/browser/test"), deadline).unwrap();
        assert_eq!(ws.recv_text(deadline).unwrap().as_deref(), Some("hello"));
        let large = ws.recv_text(deadline).unwrap().unwrap();
        assert_eq!(large.len(), 70_001);
        server.join().unwrap();
    }
}
