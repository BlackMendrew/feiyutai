//! Standalone lightweight console binary for Chrome/Edge Native Messaging.
//! Intentionally has NO `windows_subsystem = "windows"` attribute so Windows
//! Chrome/Edge can pipe stdin/stdout directly without a `.cmd` wrapper or console flash.

use serde_json::json;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const MAX_NM_MESSAGE_BYTES: usize = 8 * 1024 * 1024; // 8 MB

fn feiyutai_user_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        base.join("Feiyutai")
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        home.join("Library")
            .join("Application Support")
            .join("Feiyutai")
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        home.join(".local").join("share").join("feiyutai")
    }
}

fn bridge_ipc_address() -> String {
    #[cfg(unix)]
    {
        feiyutai_user_root()
            .join("bridge.sock")
            .display()
            .to_string()
    }
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
        let safe_user: String = user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        format!(r"\\.\pipe\feiyutai-bridge-{safe_user}")
    }
}

fn read_bridge_token() -> io::Result<String> {
    let token_path = feiyutai_user_root().join("bridge.token");
    let token = fs::read_to_string(token_path)?;
    Ok(token.trim().to_string())
}

pub fn read_nm_frame<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_NM_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Invalid Native Messaging frame length: {len}"),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

pub fn write_nm_frame<W: Write>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    let len = payload.len() as u32;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()
}

fn main() {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(_) => return,
    };
    rt.block_on(async move {
        let _ = bridge_stdio_to_local_ipc().await;
    });
}

async fn bridge_stdio_to_local_ipc() -> io::Result<()> {
    let addr = bridge_ipc_address();
    let token = read_bridge_token()?;

    #[cfg(unix)]
    let stream = tokio::net::UnixStream::connect(&addr).await?;

    #[cfg(windows)]
    let stream = {
        use tokio::net::windows::named_pipe::ClientOptions;
        ClientOptions::new().open(&addr)?
    };

    let (read_half, mut write_half) = tokio::io::split(stream);

    // Authenticated handshake as browser extension channel
    let handshake = format!("{}\n", json!({ "role": "extension", "token": token }));
    write_half.write_all(handshake.as_bytes()).await?;
    write_half.flush().await?;

    // Task 1: Chrome/Edge stdin (4-byte LE frame) -> Host local IPC (NDJSON)
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    std::thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        while let Ok(Some(bytes)) = read_nm_frame(&mut stdin) {
            if let Ok(text) = String::from_utf8(bytes) {
                let compact = text.replace(['\r', '\n'], " ");
                if tx.send(compact).is_err() {
                    break;
                }
            }
        }
    });

    let writer_task = tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            if write_half.write_all(line.as_bytes()).await.is_err() {
                break;
            }
            if write_half.write_all(b"\n").await.is_err() {
                break;
            }
            if write_half.flush().await.is_err() {
                break;
            }
        }
    });

    // Task 2: Host local IPC (NDJSON) -> Chrome/Edge stdout (4-byte LE frame)
    let mut lines = BufReader::new(read_half).lines();
    let mut stdout = io::stdout().lock();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        if write_nm_frame(&mut stdout, line.as_bytes()).is_err() {
            break;
        }
    }

    writer_task.abort();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn roundtrips_native_messaging_length_prefixed_frames() {
        let msg = br#"{"type":"hello","extensionVersion":"0.3.0"}"#;
        let mut buf = Vec::new();
        write_nm_frame(&mut buf, msg).unwrap();
        assert_eq!(&buf[..4], &(msg.len() as u32).to_le_bytes());

        let mut cursor = Cursor::new(buf);
        let decoded = read_nm_frame(&mut cursor).unwrap().unwrap();
        assert_eq!(decoded, msg);
        assert!(read_nm_frame(&mut cursor).unwrap().is_none());
    }
}
