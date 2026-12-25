use serde_json::Value;
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{oneshot, Mutex as AsyncMutex};
use tracing::{debug, error, info};

use crate::error::DispatchError;
use crate::stdio_child::{read_bounded_line, MAX_LINE_BYTES};

pub(crate) const PASSTHROUGH_ENV_VARS: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "LC_ALL",
    "TERM",
    "TMPDIR",
    "USER",
    "NODE_PATH",
    "PYTHONPATH",
];

pub(crate) type PendingMap = Arc<StdMutex<HashMap<i64, oneshot::Sender<Value>>>>;

pub(crate) struct PooledWorker {
    pub(crate) pid: Option<u32>,
    pub(crate) stdin: AsyncMutex<ChildStdin>,
    pub(crate) child: AsyncMutex<Child>,
    pub(crate) pending: PendingMap,
    pub(crate) next_id: AtomicI64,
    pub(crate) alive: Arc<AtomicBool>,
    pub(crate) last_used: StdMutex<Instant>,
}

impl PooledWorker {
    pub(crate) async fn spawn_and_init(
        tool_id: &str,
        command: &str,
        args: &[String],
        envs: &[(String, String)],
    ) -> Result<Arc<Self>, DispatchError> {
        info!(tool_id = %tool_id, command = %command, "Spawning pooled Stdio MCP child process");

        let mut cmd = Command::new(command);
        cmd.args(args);
        cmd.kill_on_drop(true);
        cmd.env_clear();
        for &key in PASSTHROUGH_ENV_VARS {
            if let Ok(val) = std::env::var(key) {
                cmd.env(key, val);
            }
        }
        for (k, v) in envs {
            cmd.env(k, v);
        }
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(target_os = "linux")]
        unsafe {
            cmd.pre_exec(|| {
                extern "C" {
                    fn prctl(
                        option: i32,
                        arg2: usize,
                        arg3: usize,
                        arg4: usize,
                        arg5: usize,
                    ) -> i32;
                }
                const PR_SET_PDEATHSIG: i32 = 1;
                const SIGKILL: usize = 9;
                let _ = prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0);
                Ok(())
            });
        }

        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            error!(error = %e, "Failed to spawn MCP child process");
            DispatchError::ExecutionFailed(tool_id.to_string(), e.to_string())
        })?;
        let pid = child.id();

        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut err_reader = BufReader::new(stderr).lines();
                while let Ok(Some(_)) = err_reader.next_line().await {}
            });
        }

        let stdin = child.stdin.take().ok_or_else(|| {
            DispatchError::ExecutionFailed(tool_id.to_string(), "Failed to open child stdin".into())
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            DispatchError::ExecutionFailed(
                tool_id.to_string(),
                "Failed to open child stdout".into(),
            )
        })?;

        let pending: PendingMap = Arc::new(StdMutex::new(HashMap::new()));
        let alive = Arc::new(AtomicBool::new(true));

        let pending_reader = Arc::clone(&pending);
        let alive_reader = Arc::clone(&alive);
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(line)) = read_bounded_line(&mut reader, MAX_LINE_BYTES).await {
                if let Ok(val) = serde_json::from_str::<Value>(&line) {
                    if let Some(id) = val.get("id").and_then(Value::as_i64) {
                        let tx = pending_reader
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .remove(&id);
                        if let Some(sender) = tx {
                            let _ = sender.send(val);
                        }
                    }
                }
            }
            alive_reader.store(false, Ordering::SeqCst);
            pending_reader
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clear();
        });

        let worker = Arc::new(Self {
            pid,
            stdin: AsyncMutex::new(stdin),
            child: AsyncMutex::new(child),
            pending,
            next_id: AtomicI64::new(2),
            alive,
            last_used: StdMutex::new(Instant::now()),
        });

        worker.initialize(tool_id).await?;
        Ok(worker)
    }

    async fn initialize(&self, tool_id: &str) -> Result<(), DispatchError> {
        let init_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "edge-mcp-proxy", "version": env!("CARGO_PKG_VERSION")}
            }
        });
        let init_res = self.send_request(tool_id, 1, &init_req).await?;
        if let Some(err) = init_res.get("error") {
            self.terminate().await;
            return Err(DispatchError::ExecutionFailed(
                tool_id.to_string(),
                format!("MCP initialize returned error: {}", err),
            ));
        }
        let init_result = init_res.get("result").ok_or_else(|| {
            DispatchError::ExecutionFailed(
                tool_id.to_string(),
                "MCP initialize missing result".into(),
            )
        })?;
        let proto = init_result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        debug!(tool_id = %tool_id, protocol_version = %proto, "Pooled MCP child initialized");

        let init_notif = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        });
        self.write_line(tool_id, &init_notif).await
    }

    async fn write_line(&self, tool_id: &str, payload: &Value) -> Result<(), DispatchError> {
        let line = format!("{}\n", serde_json::to_string(payload)?);
        let mut stdin = self.stdin.lock().await;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| DispatchError::ExecutionFailed(tool_id.to_string(), e.to_string()))?;
        stdin
            .flush()
            .await
            .map_err(|e| DispatchError::ExecutionFailed(tool_id.to_string(), e.to_string()))
    }

    pub(crate) async fn send_request(
        &self,
        tool_id: &str,
        id: i64,
        req: &Value,
    ) -> Result<Value, DispatchError> {
        struct PendingGuard<'a> {
            pending: &'a PendingMap,
            id: i64,
            disarmed: bool,
        }
        impl<'a> Drop for PendingGuard<'a> {
            fn drop(&mut self) {
                if !self.disarmed {
                    self.pending
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .remove(&self.id);
                }
            }
        }

        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id, tx);
        let mut guard = PendingGuard {
            pending: &self.pending,
            id,
            disarmed: false,
        };

        if let Err(e) = self.write_line(tool_id, req).await {
            self.alive.store(false, Ordering::SeqCst);
            return Err(e);
        }

        match rx.await {
            Ok(val) => {
                guard.disarmed = true;
                *self.last_used.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now();
                Ok(val)
            }
            Err(_) => {
                self.alive.store(false, Ordering::SeqCst);
                Err(DispatchError::ExecutionFailed(
                    tool_id.to_string(),
                    "Child closed stdout before replying".into(),
                ))
            }
        }
    }

    pub(crate) async fn terminate(&self) {
        self.alive.store(false, Ordering::SeqCst);
        let mut child = self.child.lock().await;
        #[cfg(unix)]
        if let Some(pid) = child.id() {
            kill_process_group(pid);
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

#[cfg(unix)]
fn kill_process_group(pid: u32) {
    if let Ok(pgid) = i32::try_from(pid) {
        if pgid > 1 {
            extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            const SIGKILL: i32 = 9;
            // Safe: each worker was spawned with `process_group(0)` so `pgid == pid`,
            // and `child.id()` only returns `Some` before the child has been reaped.
            unsafe {
                let _ = kill(-pgid, SIGKILL);
            }
        }
    }
}

impl Drop for PooledWorker {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Ok(child) = self.child.try_lock() {
            if let Some(pid) = child.id() {
                kill_process_group(pid);
            }
        }
    }
}
