//! 极简本地 CDP（Chrome DevTools Protocol）WebSocket 客户端：读取运行中 Chromium 浏览器的 Cookie。
//!
//! 只连接 127.0.0.1 上由浏览器“允许远程调试”开关打开的本地端口（Chrome 打开 chrome://inspect/#remote-debugging，
//! Edge 打开 edge://inspect/#remote-debugging），端口与浏览器 WebSocket 路径从用户数据目录的 DevToolsActivePort 文件读取。

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static RAND_STATE: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub port: u16,
    /// 浏览器级 WebSocket 路径，如 /devtools/browser/<uuid>
    pub path: String,
}

/// 从用户数据目录的 DevToolsActivePort 文件读取端点（第一行端口，第二行 WebSocket 路径）
pub fn read_active_port(user_data_dir: &Path) -> Option<Endpoint> {
    let text = std::fs::read_to_string(user_data_dir.join("DevToolsActivePort")).ok()?;
    let mut lines = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty());
    let port: u16 = lines.next()?.parse().ok()?;
    let path = lines.next().unwrap_or("").to_string();
    if port == 0 || !path.starts_with('/') {
        return None;
    }
    Some(Endpoint { port, path })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookieEntry {
    pub domain: String,
    pub name: String,
    pub value: String,
}

#[derive(Debug)]
pub enum CdpError {
    /// 端口未监听：远程调试未开启或 DevToolsActivePort 已过期
    Connect(String),
    Other(String),
}

impl std::fmt::Display for CdpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CdpError::Connect(e) | CdpError::Other(e) => f.write_str(e),
        }
    }
}

/// 连接本机浏览器的 CDP 浏览器级 WebSocket，执行 Storage.getCookies 返回全部 Cookie
pub fn fetch_all_cookies(ep: &Endpoint) -> Result<Vec<CookieEntry>, CdpError> {
    let addr: SocketAddr = ([127, 0, 0, 1], ep.port).into();
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(800))
        .map_err(|e| CdpError::Connect(format!("连接本地调试端口失败：{e}")))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    // 1. WebSocket 握手（首次连接浏览器会弹出授权提示，需等待用户点“允许”）
    let key = ws_key();
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        ep.path, ep.port, key
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| CdpError::Other(format!("发送握手请求失败：{e}")))?;
    let mut header = Vec::new();
    let mut byte = [0u8; 1];
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() > 16 * 1024 {
            return Err(CdpError::Other("浏览器握手响应异常".into()));
        }
        match stream.read(&mut byte) {
            Ok(0) => return Err(CdpError::Other("握手阶段连接被浏览器关闭".into())),
            Ok(_) => header.push(byte[0]),
            Err(e) => return Err(CdpError::Other(read_error_text(&e))),
        }
    }
    let head = String::from_utf8_lossy(&header).to_string();
    if !head.starts_with("HTTP/1.1 101") && !head.starts_with("HTTP/1.0 101") {
        return Err(CdpError::Other(format!(
            "浏览器未接受调试连接：{}",
            head.lines().next().unwrap_or("")
        )));
    }

    // 2. 发送 Storage.getCookies 并等待同 id 响应
    let cmd = r#"{"id":1,"method":"Storage.getCookies","params":{}}"#;
    ws_send(&mut stream, 0x1, cmd.as_bytes())?;
    let mut text_buf: Vec<u8> = Vec::new();
    loop {
        let (op, fin, payload) = ws_read_frame(&mut stream)?;
        match op {
            0x9 => ws_send(&mut stream, 0xA, &payload)?,
            0xA => {}
            0x8 => {
                return Err(CdpError::Other(
                    "浏览器关闭了远程调试连接（可能拒绝了授权）".into(),
                ))
            }
            0x1 | 0x2 | 0x0 => {
                text_buf.extend_from_slice(&payload);
                if !fin {
                    continue;
                }
                let text = String::from_utf8_lossy(&text_buf).to_string();
                text_buf.clear();
                let Ok(v) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                if v.get("id").and_then(|x| x.as_i64()) != Some(1) {
                    continue;
                }
                if let Some(err) = v.get("error") {
                    let msg = err
                        .get("message")
                        .and_then(|m| m.as_str())
                        .unwrap_or("未知错误");
                    return Err(CdpError::Other(format!("浏览器返回错误：{msg}")));
                }
                return parse_cookies(&v).map_err(CdpError::Other);
            }
            _ => {}
        }
    }
}

fn parse_cookies(resp: &Value) -> Result<Vec<CookieEntry>, String> {
    let arr = resp
        .pointer("/result/cookies")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "浏览器响应中没有 cookies".to_string())?;
    Ok(arr
        .iter()
        .filter_map(|c| {
            Some(CookieEntry {
                domain: c.get("domain")?.as_str()?.to_string(),
                name: c.get("name")?.as_str()?.to_string(),
                value: c.get("value")?.as_str()?.to_string(),
            })
        })
        .collect())
}

fn read_error_text(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => {
            "等待浏览器授权超时：如浏览器弹出“允许远程调试”提示请点“允许”后重试".to_string()
        }
        _ => format!("读取浏览器响应失败：{e}"),
    }
}

fn next_rand() -> u64 {
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = RAND_STATE.fetch_add(1, Ordering::Relaxed) ^ t ^ ((std::process::id() as u64) << 32);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    RAND_STATE.store(x, Ordering::Relaxed);
    x
}

fn ws_key() -> String {
    let mut b = [0u8; 16];
    for (i, slot) in b.iter_mut().enumerate() {
        *slot = (next_rand() >> ((i % 8) * 8)) as u8;
    }
    STANDARD.encode(b)
}

fn ws_mask() -> [u8; 4] {
    let r = next_rand();
    r.to_le_bytes()[..4].try_into().unwrap_or([1, 2, 3, 4])
}

/// 发送一个客户端帧（客户端→服务端必须加掩码）
fn ws_send(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> Result<(), CdpError> {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len < 126 {
        frame.push(0x80 | len as u8);
    } else if len <= u16::MAX as usize {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let mask = ws_mask();
    frame.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream
        .write_all(&frame)
        .map_err(|e| CdpError::Other(format!("发送调试命令失败：{e}")))
}

/// 读取一个服务端帧（服务端→客户端不加掩码），返回 (opcode, fin, payload)
fn ws_read_frame(stream: &mut TcpStream) -> Result<(u8, bool, Vec<u8>), CdpError> {
    let mut h = [0u8; 2];
    stream
        .read_exact(&mut h)
        .map_err(|e| CdpError::Other(read_error_text(&e)))?;
    let fin = h[0] & 0x80 != 0;
    let op = h[0] & 0x0f;
    let masked = h[1] & 0x80 != 0;
    let mut len = (h[1] & 0x7f) as usize;
    if len == 126 {
        let mut b = [0u8; 2];
        stream
            .read_exact(&mut b)
            .map_err(|e| CdpError::Other(read_error_text(&e)))?;
        len = u16::from_be_bytes(b) as usize;
    } else if len == 127 {
        let mut b = [0u8; 8];
        stream
            .read_exact(&mut b)
            .map_err(|e| CdpError::Other(read_error_text(&e)))?;
        len = u64::from_be_bytes(b) as usize;
    }
    let mut mask = [0u8; 4];
    if masked {
        stream
            .read_exact(&mut mask)
            .map_err(|e| CdpError::Other(read_error_text(&e)))?;
    }
    let mut payload = vec![0u8; len];
    if len > 0 {
        stream
            .read_exact(&mut payload)
            .map_err(|e| CdpError::Other(read_error_text(&e)))?;
    }
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok((op, fin, payload))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn write_server_frame(s: &mut TcpStream, op: u8, fin: bool, payload: &[u8]) {
        let mut f = Vec::new();
        f.push(if fin { 0x80 | op } else { op });
        let len = payload.len();
        if len < 126 {
            f.push(len as u8);
        } else {
            f.push(126);
            f.extend_from_slice(&(len as u16).to_be_bytes());
        }
        f.extend_from_slice(payload);
        s.write_all(&f).unwrap();
    }

    #[test]
    fn active_port_file_parse() {
        let dir = std::env::temp_dir().join(format!("av_cdp_port_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(
            dir.join("DevToolsActivePort"),
            "9222\n/devtools/browser/abc-123\n",
        )
        .unwrap();
        let ep = read_active_port(&dir).unwrap();
        assert_eq!(
            ep,
            Endpoint {
                port: 9222,
                path: "/devtools/browser/abc-123".into()
            }
        );
        assert!(read_active_port(&dir.join("no_such_dir")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetch_all_cookies_over_mock_websocket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut b = [0u8; 1];
            while !buf.ends_with(b"\r\n\r\n") {
                s.read_exact(&mut b).unwrap();
                buf.push(b[0]);
            }
            let req = String::from_utf8_lossy(&buf).to_string();
            assert!(req.starts_with("GET /devtools/browser/test HTTP/1.1"));
            assert!(req.contains("Sec-WebSocket-Key:"));
            s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: dummy\r\n\r\n")
                .unwrap();
            // 读取客户端带掩码的命令帧
            let mut h = [0u8; 2];
            s.read_exact(&mut h).unwrap();
            assert_eq!(h[0], 0x81);
            assert!(h[1] & 0x80 != 0);
            let mut len = (h[1] & 0x7f) as usize;
            if len == 126 {
                let mut e = [0u8; 2];
                s.read_exact(&mut e).unwrap();
                len = u16::from_be_bytes(e) as usize;
            }
            let mut mask = [0u8; 4];
            s.read_exact(&mut mask).unwrap();
            let mut payload = vec![0u8; len];
            s.read_exact(&mut payload).unwrap();
            for (i, c) in payload.iter_mut().enumerate() {
                *c ^= mask[i % 4];
            }
            let text = String::from_utf8(payload).unwrap();
            assert!(text.contains("Storage.getCookies"));
            // 分两片回包，覆盖分片重组
            let body = r#"{"id":1,"result":{"cookies":[{"domain":".bilibili.com","name":"SESSDATA","value":"abc"},{"domain":".bilibili.com","name":"bili_jct","value":"xyz"},{"domain":".example.com","name":"other","value":"v"}]}}"#;
            let (a, bp) = body.split_at(body.len() / 2);
            write_server_frame(&mut s, 0x1, false, a.as_bytes());
            write_server_frame(&mut s, 0x0, true, bp.as_bytes());
        });
        let cookies = fetch_all_cookies(&Endpoint {
            port,
            path: "/devtools/browser/test".into(),
        })
        .unwrap();
        handle.join().unwrap();
        assert_eq!(cookies.len(), 3);
        assert_eq!(cookies[0].name, "SESSDATA");
        assert_eq!(cookies[1].value, "xyz");
    }

    #[test]
    fn connect_failure_is_classified() {
        // 绑定后立即释放，得到一个未监听的端口
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let err = fetch_all_cookies(&Endpoint {
            port,
            path: "/devtools/browser/x".into(),
        })
        .unwrap_err();
        assert!(matches!(err, CdpError::Connect(_)));
    }
}