use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const WS_MAGIC: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const DEFAULT_PORT: u16 = 47820;

pub struct TogetherState {
    host: Mutex<Option<HostHandle>>,
    client: Mutex<Option<ClientHandle>>,
    last_state: Mutex<Option<Value>>,
}

struct HostHandle {
    port: u16,
    stop: Arc<AtomicBool>,
    clients: Arc<Mutex<Vec<TcpStream>>>,
}

struct ClientHandle {
    url: String,
    stop: Arc<AtomicBool>,
    remote_state: Arc<Mutex<Option<Value>>>,
    error: Arc<Mutex<Option<String>>>,
}

impl Default for TogetherState {
    fn default() -> Self {
        Self::new()
    }
}

impl TogetherState {
    pub fn new() -> Self {
        Self {
            host: Mutex::new(None),
            client: Mutex::new(None),
            last_state: Mutex::new(None),
        }
    }

    pub fn start_host(&self, port: u16) -> Result<Value, String> {
        self.stop_host();
        let port = if port == 0 { DEFAULT_PORT } else { port };
        let listener = TcpListener::bind(("0.0.0.0", port))
            .map_err(|error| format!("Could not start Together Mode host on port {port}: {error}"))?;
        let actual_port = listener
            .local_addr()
            .map(|address| address.port())
            .unwrap_or(port);
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("Could not configure Together Mode host: {error}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let clients: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        {
            let stop = Arc::clone(&stop);
            let clients = Arc::clone(&clients);
            let last_state = {
                let guard = self
                    .last_state
                    .lock()
                    .map_err(|_| "Together Mode state lock was poisoned".to_string())?;
                guard.clone()
            };
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            let clients = Arc::clone(&clients);
                            let stop = Arc::clone(&stop);
                            let last_state = last_state.clone();
                            thread::spawn(move || {
                                handle_connection(stream, clients, stop, last_state)
                            });
                        }
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(80));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(150)),
                    }
                }
            });
        }
        let handle = HostHandle {
            port: actual_port,
            stop,
            clients,
        };
        let url = format!("ws://{}:{actual_port}", local_ipv4());
        *self
            .host
            .lock()
            .map_err(|_| "Together Mode host lock was poisoned".to_string())? = Some(handle);
        Ok(json!({"ok": true, "url": url, "port": actual_port, "clients": 0}))
    }

    pub fn stop_host(&self) {
        if let Ok(mut host) = self.host.lock() {
            if let Some(handle) = host.take() {
                handle.stop.store(true, Ordering::Relaxed);
                if let Ok(mut clients) = handle.clients.lock() {
                    for stream in clients.iter() {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    }
                    clients.clear();
                }
            }
        }
    }

    pub fn broadcast(&self, state: &Value) -> Value {
        if let Ok(mut last) = self.last_state.lock() {
            *last = Some(state.clone());
        }
        let payload = json!({"type": "state", "state": state});
        let mut count = 0;
        if let Ok(host) = self.host.lock() {
            if let Some(handle) = host.as_ref() {
                if let Ok(mut clients) = handle.clients.lock() {
                    let frame = encode_ws_text_frame(&payload.to_string());
                    clients.retain_mut(|stream| {
                        let alive = stream
                            .write_all(&frame)
                            .and_then(|_| stream.flush())
                            .is_ok();
                        if alive {
                            count += 1;
                        }
                        alive
                    });
                }
            }
        }
        json!({"ok": true, "clients": count})
    }

    pub fn join(&self, url: &str) -> Result<Value, String> {
        self.leave();
        let url = url.trim();
        if !url.starts_with("ws://") {
            return Err("Enter a Together Mode address such as ws://192.168.1.20:47820".to_string());
        }
        let authority = url
            .trim_start_matches("ws://")
            .split('/')
            .next()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "The Together Mode address is missing a host and port.".to_string())?;
        let address: SocketAddr = authority
            .to_socket_addrs()
            .map_err(|error| format!("Could not resolve Together Mode host: {error}"))?
            .next()
            .ok_or_else(|| "The Together Mode host did not resolve to an address.".to_string())?;
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(6))
            .map_err(|error| format!("Could not connect to Together Mode host: {error}"))?;
        let _ = stream.set_nodelay(true);
        let key = STANDARD.encode(Uuid::new_v4().as_bytes());
        let host_header = authority.to_string();
        let request = format!(
            "GET / HTTP/1.1\r\nHost: {host_header}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|error| format!("Could not send Together Mode handshake: {error}"))?;
        let response = read_http_headers(&mut stream)?;
        if !response.starts_with("HTTP/1.1 101") && !response.starts_with("HTTP/1.0 101") {
            return Err("Together Mode host rejected the WebSocket handshake.".to_string());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let remote_state = Arc::new(Mutex::new(None));
        let error_cell = Arc::new(Mutex::new(None));
        {
            let stop = Arc::clone(&stop);
            let remote_state = Arc::clone(&remote_state);
            let error_cell = Arc::clone(&error_cell);
            thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    match read_ws_frame(&mut stream) {
                        Ok(Some(text)) => {
                            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                                if value["type"] == "state" {
                                    let state = value.get("state").cloned().unwrap_or(value);
                                    if let Ok(mut guard) = remote_state.lock() {
                                        *guard = Some(state);
                                    }
                                }
                            }
                        }
                        Ok(None) => {
                            if let Ok(mut guard) = error_cell.lock() {
                                *guard = Some("Together Mode host closed the connection.".to_string());
                            }
                            break;
                        }
                        Err(error) if error.kind() == ErrorKind::WouldBlock || error.kind() == ErrorKind::TimedOut => continue,
                        Err(error) => {
                            if let Ok(mut guard) = error_cell.lock() {
                                *guard = Some(format!("Together Mode connection ended: {error}"));
                            }
                            break;
                        }
                    }
                }
            });
        }
        let handle = ClientHandle {
            url: url.to_string(),
            stop,
            remote_state,
            error: error_cell,
        };
        *self
            .client
            .lock()
            .map_err(|_| "Together Mode client lock was poisoned".to_string())? = Some(handle);
        Ok(json!({"ok": true, "url": url}))
    }

    pub fn leave(&self) {
        if let Ok(mut client) = self.client.lock() {
            if let Some(handle) = client.take() {
                handle.stop.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn status(&self) -> Value {
        let mut hosting = false;
        let mut host_url = Value::Null;
        let mut clients = 0;
        if let Ok(host) = self.host.lock() {
            if let Some(handle) = host.as_ref() {
                hosting = true;
                host_url = Value::String(format!("ws://{}:{}", local_ipv4(), handle.port));
                clients = handle
                    .clients
                    .lock()
                    .map(|clients| clients.len())
                    .unwrap_or(0);
            }
        }
        let mut connected_url = Value::Null;
        let mut remote_state = Value::Null;
        let mut error = Value::Null;
        if let Ok(client) = self.client.lock() {
            if let Some(handle) = client.as_ref() {
                if let Ok(last_error) = handle.error.lock() {
                    if let Some(message) = last_error.as_ref() {
                        error = Value::String(message.clone());
                    }
                }
                if error.is_null() {
                    connected_url = Value::String(handle.url.clone());
                    if let Ok(state) = handle.remote_state.lock() {
                        if let Some(state) = state.as_ref() {
                            remote_state = state.clone();
                        }
                    }
                }
            }
        }
        json!({
            "hosting": hosting,
            "hostUrl": host_url,
            "clients": clients,
            "connectedUrl": connected_url,
            "remoteState": remote_state,
            "error": error
        })
    }
}

fn local_ipv4() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("8.8.8.8:80")?;
            socket.local_addr()
        })
        .ok()
        .map(|address| address.ip().to_string())
        .filter(|ip| ip != "0.0.0.0" && !ip.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string())
}

fn handle_connection(
    mut stream: TcpStream,
    clients: Arc<Mutex<Vec<TcpStream>>>,
    stop: Arc<AtomicBool>,
    last_state: Option<Value>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let headers = match read_http_headers(&mut stream) {
        Ok(headers) => headers,
        Err(_) => return,
    };
    let mut key = None;
    let mut upgrade = false;
    for line in headers.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            if name == "sec-websocket-key" {
                key = Some(value.to_string());
            } else if name == "upgrade" && value.eq_ignore_ascii_case("websocket") {
                upgrade = true;
            }
        }
    }
    let Some(key) = key.filter(|_| upgrade) else {
        let _ = stream.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\n\r\nTuneRust Together Mode requires WebSocket.",
        );
        return;
    };
    let accept = websocket_accept(&key);
    if let Ok(writer) = stream.try_clone() {
        if let Ok(mut clients) = clients.lock() {
            clients.push(writer);
        }
    }
    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(response.as_bytes()).is_err() {
        return;
    }
    if let Some(state) = last_state {
        let frame = encode_ws_text_frame(&json!({"type": "state", "state": state}).to_string());
        if stream.write_all(&frame).is_err() {
            return;
        }
    }
    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
    while !stop.load(Ordering::Relaxed) {
        let mut header = [0u8; 2];
        match stream.read_exact(&mut header) {
            Ok(()) => {
                let opcode = header[0] & 0x0F;
                let masked = header[1] & 0x80 != 0;
                let mut len = u64::from(header[1] & 0x7F);
                if len == 126 {
                    let mut extended = [0u8; 2];
                    if stream.read_exact(&mut extended).is_err() {
                        break;
                    }
                    len = u64::from(u16::from_be_bytes(extended));
                } else if len == 127 {
                    let mut extended = [0u8; 8];
                    if stream.read_exact(&mut extended).is_err() {
                        break;
                    }
                    len = u64::from_be_bytes(extended);
                }
                if len > 1_048_576 {
                    break;
                }
                let mut mask = [0u8; 4];
                if masked && stream.read_exact(&mut mask).is_err() {
                    break;
                }
                let mut payload = vec![0u8; len as usize];
                if len > 0 && stream.read_exact(&mut payload).is_err() {
                    break;
                }
                if masked {
                    for (index, byte) in payload.iter_mut().enumerate() {
                        *byte ^= mask[index % 4];
                    }
                }
                if opcode == 0x8 {
                    break;
                }
                if opcode == 0x9 {
                    let pong = encode_ws_frame(0xA, &payload);
                    let _ = stream.write_all(&pong);
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock || error.kind() == ErrorKind::TimedOut => continue,
            Err(_) => break,
        }
    }
    if let Ok(mut clients) = clients.lock() {
        clients.retain(|client| {
            client
                .take_error()
                .ok()
                .flatten()
                .is_none()
                && client.peer_addr().is_ok()
        });
    }
}

fn read_http_headers(stream: &mut TcpStream) -> Result<String, String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = stream
            .read(&mut chunk)
            .map_err(|error| format!("Could not read WebSocket handshake: {error}"))?;
        if read == 0 {
            return Err("Connection closed during WebSocket handshake.".to_string());
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if buffer.len() > 32_768 {
            return Err("WebSocket handshake headers are too large.".to_string());
        }
    }
    String::from_utf8(buffer).map_err(|_| "WebSocket handshake headers are invalid.".to_string())
}

fn read_ws_frame(stream: &mut TcpStream) -> std::io::Result<Option<String>> {
    let mut header = [0u8; 2];
    stream.read_exact(&mut header)?;
    let opcode = header[0] & 0x0F;
    let masked = header[1] & 0x80 != 0;
    let mut len = u64::from(header[1] & 0x7F);
    if len == 126 {
        let mut extended = [0u8; 2];
        stream.read_exact(&mut extended)?;
        len = u64::from(u16::from_be_bytes(extended));
    } else if len == 127 {
        let mut extended = [0u8; 8];
        stream.read_exact(&mut extended)?;
        len = u64::from_be_bytes(extended);
    }
    if len > 1_048_576 {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "WebSocket frame too large",
        ));
    }
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask)?;
    }
    let mut payload = vec![0u8; len as usize];
    if len > 0 {
        stream.read_exact(&mut payload)?;
    }
    if masked {
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
    }
    match opcode {
        0x1 => Ok(Some(String::from_utf8_lossy(&payload).to_string())),
        0x8 => Ok(None),
        0x9 => {
            let pong = encode_ws_frame(0xA, &payload);
            stream.write_all(&pong)?;
            Ok(Some(String::new()))
        }
        _ => Ok(Some(String::new())),
    }
}

fn websocket_accept(key: &str) -> String {
    let digest = Sha1::digest(format!("{key}{WS_MAGIC}").as_bytes());
    STANDARD.encode(digest)
}

fn encode_ws_text_frame(text: &str) -> Vec<u8> {
    encode_ws_frame(0x81, text.as_bytes())
}

fn encode_ws_frame(first_byte: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len();
    let mut frame = Vec::with_capacity(len + 10);
    frame.push(first_byte);
    if len < 126 {
        frame.push(len as u8);
    } else if len < 65_536 {
        frame.push(126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    frame
}

#[allow(dead_code)]
fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

#[cfg(test)]
mod tests {
    use super::{encode_ws_text_frame, websocket_accept, TogetherState};
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn websocket_accept_matches_rfc_example() {
        assert_eq!(
            websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn encodes_small_and_extended_frames() {
        let small = encode_ws_text_frame("hello");
        assert_eq!(small, b"\x81\x05hello");
        let medium = encode_ws_text_frame(&"x".repeat(130));
        assert_eq!(medium[0], 0x81);
        assert_eq!(medium[1], 126);
        assert_eq!(u16::from_be_bytes([medium[2], medium[3]]), 130);
    }

    #[test]
    fn host_broadcasts_state_to_joined_client() {
        let host = TogetherState::new();
        let started = host.start_host(0).unwrap();
        let port = started["port"].as_u64().unwrap();
        let client = TogetherState::new();
        client.join(&format!("ws://127.0.0.1:{port}")).unwrap();
        let state = json!({
            "track": {"id": "abc", "title": "Song", "artist": "Artist"},
            "isPlaying": true,
            "position": 12.5,
            "updatedAt": 1
        });
        let broadcast = host.broadcast(&state);
        assert_eq!(broadcast["clients"], 1);
        let mut received = false;
        for _ in 0..50 {
            let status = client.status();
            if status["remoteState"]["track"]["id"] == "abc" {
                received = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(received, "client did not receive broadcast state");
        client.leave();
        host.stop_host();
    }
}
