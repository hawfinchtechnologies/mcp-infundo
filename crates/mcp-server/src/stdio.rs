use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, Semaphore};
use tracing::{debug, error, info};

use mcp_core::read_bounded_line;

use crate::handler::Handler;
use crate::protocol::{JsonRpcRequest, JsonRpcResponse};

/// Max requests processed at once; the reader applies backpressure beyond this.
pub const MAX_INFLIGHT_REQUESTS: usize = 64;
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024; // 16 MB max frame limit

pub async fn run_transport<R, W>(
    mut reader: R,
    mut writer: W,
    handler: Arc<Handler>,
) -> Result<(), Box<dyn std::error::Error>>
where
    R: AsyncBufReadExt + Unpin + Send + 'static,
    W: AsyncWriteExt + Unpin + Send + 'static,
{
    info!("Starting MCP transport loop with concurrent request execution");

    let (tx, mut rx) = mpsc::channel::<String>(128);

    // Dedicated stdout writer task ensures non-blocking sequential output
    let writer_handle = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if let Err(e) = writer.write_all(msg.as_bytes()).await {
                error!(error = %e, "Failed to write response to transport output");
                break;
            }
            if let Err(e) = writer.flush().await {
                error!(error = %e, "Failed to flush transport output");
                break;
            }
        }
    });

    let inflight = Arc::new(Semaphore::new(MAX_INFLIGHT_REQUESTS));

    loop {
        let line_opt = match read_bounded_line(&mut reader, MAX_FRAME_BYTES).await {
            Ok(line) => line,
            Err(e) => {
                error!(error = %e, "Transport read error or frame limit exceeded");
                let resp = JsonRpcResponse::error(None, -32700, format!("Transport error: {}", e));
                if let Ok(resp_str) = serde_json::to_string(&resp) {
                    let _ = tx.send(resp_str + "\n").await;
                }
                break;
            }
        };

        let line = match line_opt {
            Some(l) => l,
            None => break, // EOF reached
        };

        if line.trim().is_empty() {
            continue;
        }

        debug!(bytes = line.len(), "Received transport line");

        let request: JsonRpcRequest = match serde_json::from_str(&line) {
            Ok(req) => req,
            Err(e) => {
                error!(error = %e, "Invalid JSON-RPC request syntax");
                let resp = JsonRpcResponse::error(None, -32700, format!("Parse error: {}", e));
                if let Ok(resp_str) = serde_json::to_string(&resp) {
                    let _ = tx.send(resp_str + "\n").await;
                }
                continue;
            }
        };

        let is_notification = request.id.is_none();
        let h = Arc::clone(&handler);
        let resp_tx = tx.clone();

        let permit = match Arc::clone(&inflight).acquire_owned().await {
            Ok(p) => p,
            Err(_) => break,
        };

        // Spawn request processing concurrently to prevent head-of-line blocking
        tokio::spawn(async move {
            let _permit = permit;
            let response = h.handle_request(request).await;

            // Spec compliance: Notifications must NEVER receive a response
            if !is_notification {
                if let Ok(resp_str) = serde_json::to_string(&response) {
                    let _ = resp_tx.send(resp_str + "\n").await;
                }
            }
        });
    }

    drop(tx);
    let _ = writer_handle.await;
    info!("Transport loop finished, cleanly shutdown");
    Ok(())
}

pub async fn run_stdio_server(handler: Arc<Handler>) -> Result<(), Box<dyn std::error::Error>> {
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    run_transport(stdin, stdout, handler).await
}
