use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

pub const DEFAULT_SOCKET_PATH: &str = "/run/veloarch/bridge.sock";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BridgeRequest {
    ClipSet { text: String },
    ClipGet,
    OpenUrl { url: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BridgeResponse {
    pub ok: bool,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

pub fn send_request(socket_path: &Path, req: &BridgeRequest) -> Result<BridgeResponse, String> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|e| format!("bridge socket {} unavailable: {e}", socket_path.display()))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut line = serde_json::to_string(req).map_err(|e| format!("serialize error: {e}"))?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("write error: {e}"))?;
    stream.flush().map_err(|e| format!("flush error: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .map_err(|e| format!("read error: {e}"))?;
    serde_json::from_str(resp_line.trim()).map_err(|e| format!("invalid bridge response: {e}"))
}

pub fn cmd_clip(args: &[String]) -> Result<(), String> {
    let mut mode_get = false;
    let mut mode_set = false;
    let mut sock = DEFAULT_SOCKET_PATH.to_string();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--get" | "-o" | "-g" => mode_get = true,
            "--set" | "-i" | "-s" => mode_set = true,
            "--socket" => {
                i += 1;
                sock = args.get(i).cloned().ok_or("missing --socket value")?;
            }
            _ => {}
        }
        i += 1;
    }

    let is_tty = unsafe { libc::isatty(0) == 1 };
    let should_get = if mode_get {
        true
    } else if mode_set {
        false
    } else {
        is_tty
    };

    if should_get {
        let resp = send_request(Path::new(&sock), &BridgeRequest::ClipGet)?;
        if !resp.ok {
            return Err(resp.error.unwrap_or_else(|| "clipboard get failed".into()));
        }
        if let Some(text) = resp.text {
            print!("{text}");
            let _ = io::stdout().flush();
        }
        Ok(())
    } else {
        let mut text = String::new();
        io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| format!("stdin read failed: {e}"))?;
        let resp = send_request(Path::new(&sock), &BridgeRequest::ClipSet { text })?;
        if !resp.ok {
            return Err(resp.error.unwrap_or_else(|| "clipboard set failed".into()));
        }
        Ok(())
    }
}

pub fn cmd_open(args: &[String]) -> Result<(), String> {
    let mut sock = DEFAULT_SOCKET_PATH.to_string();
    let mut url: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                sock = args.get(i).cloned().ok_or("missing --socket value")?;
            }
            v => {
                if url.is_none() {
                    url = Some(v.to_string());
                }
            }
        }
        i += 1;
    }

    let target = url.ok_or("usage: velo-open <url>")?;
    let resp = send_request(Path::new(&sock), &BridgeRequest::OpenUrl { url: target })?;
    if !resp.ok {
        return Err(resp.error.unwrap_or_else(|| "open url failed".into()));
    }
    Ok(())
}
