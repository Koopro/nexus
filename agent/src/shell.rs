//! Interactive shell on the host itself, through a pseudo-terminal.

use std::io::{Read, Write};

use axum::{
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::{
    AppState,
    docker::TermControl,
    error::{AppError, AppResult},
};

#[derive(Deserialize)]
pub struct ShellQuery {
    cols: Option<u16>,
    rows: Option<u16>,
}

pub async fn host_shell(
    State(state): State<AppState>,
    Query(q): Query<ShellQuery>,
    ws: WebSocketUpgrade,
) -> AppResult<Response> {
    if !state.cfg.features.host_shell {
        return Err(AppError::forbidden(
            "The host shell is disabled on this node. Set features.host_shell = true to allow it.",
        ));
    }
    let size = PtySize {
        cols: q.cols.unwrap_or(120),
        rows: q.rows.unwrap_or(32),
        pixel_width: 0,
        pixel_height: 0,
    };
    tracing::info!("host shell opened");
    Ok(ws.on_upgrade(move |socket| async move {
        if let Err(e) = run_shell(socket, size).await {
            tracing::warn!("host shell ended with error: {e:#}");
        }
    }))
}

fn default_shell() -> String {
    #[cfg(windows)]
    {
        "powershell.exe".into()
    }
    #[cfg(not(windows))]
    {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if std::path::Path::new("/bin/bash").exists() {
                    "/bin/bash".into()
                } else {
                    "/bin/sh".into()
                }
            })
    }
}

async fn run_shell(socket: WebSocket, size: PtySize) -> anyhow::Result<()> {
    let pair = native_pty_system().openpty(size)?;
    let mut cmd = CommandBuilder::new(default_shell());
    cmd.env("TERM", "xterm-256color");
    if let Some(home) = std::env::var_os("HOME") {
        cmd.cwd(home);
    }
    let mut child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let master = pair.master;

    // PTY reads and writes block, so they live on their own threads.
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let (in_tx, mut in_rx) = mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        while let Some(data) = in_rx.blocking_recv() {
            if writer.write_all(&data).and_then(|_| writer.flush()).is_err() {
                break;
            }
        }
    });

    let (mut tx, mut rx) = socket.split();
    loop {
        tokio::select! {
            out = out_rx.recv() => match out {
                Some(data) => tx.send(Message::Binary(data.into())).await?,
                None => {
                    let _ = tx.send(Message::Text("\r\n[nexus] shell exited\r\n".into())).await;
                    let _ = tx.send(Message::Close(None)).await;
                    break;
                }
            },
            msg = rx.next() => match msg {
                Some(Ok(Message::Binary(b))) => { let _ = in_tx.send(b.to_vec()).await; }
                Some(Ok(Message::Text(t))) => {
                    if let Ok(TermControl::Resize { cols, rows }) = serde_json::from_str(t.as_str()) {
                        let _ = master.resize(PtySize { cols, rows, pixel_width: 0, pixel_height: 0 });
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
        }
    }
    let _ = child.kill();
    let _ = tokio::task::spawn_blocking(move || child.wait()).await;
    Ok(())
}
