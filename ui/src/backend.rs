//! OmniDown 无界面后端（`src/main/backend.js`）的进程管理与 JSON Lines 协议客户端。
//!
//! 协议：
//! - 请求（stdin）：`{"id": 1, "method": "add-magnet", "params": [...]}`
//! - 响应（stdout）：`{"id": 1, "ok": true, "result": ...}` / `{"id": 1, "ok": false, "error": "..."}`
//! - 事件（stdout）：`{"event": "state" | "notice" | "ready", "payload": ...}`

use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Deserialize)]
pub struct Limits {
    #[serde(default = "unlimited")]
    pub down: f64,
    #[serde(default = "unlimited")]
    pub up: f64,
}

fn unlimited() -> f64 {
    -1.0
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            down: -1.0,
            up: -1.0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Default)]
#[allow(dead_code)]
pub struct Stats {
    #[serde(rename = "downloadSpeed", default)]
    pub download_speed: f64,
    #[serde(rename = "uploadSpeed", default)]
    pub upload_speed: f64,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub done: usize,
    #[serde(default)]
    pub limits: Limits,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct FileDetail {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: f64,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub selected: bool,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct Task {
    #[serde(rename = "infoHash", default)]
    pub info_hash: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "magnetURI", default)]
    pub magnet_uri: String,
    #[serde(default)]
    pub progress: f64,
    #[serde(rename = "downloadSpeed", default)]
    pub download_speed: f64,
    #[serde(rename = "uploadSpeed", default)]
    pub upload_speed: f64,
    #[serde(default)]
    pub downloaded: f64,
    #[serde(default)]
    pub uploaded: f64,
    #[serde(default)]
    pub length: f64,
    #[serde(rename = "numPeers", default)]
    pub num_peers: u32,
    /// 秒；`None` 表示未知（后端把 Infinity 序列化成了 null）
    #[serde(rename = "timeRemaining", default)]
    pub time_remaining: Option<f64>,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub files: u32,
    #[serde(rename = "addedAt", default)]
    pub added_at: f64,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(rename = "fileDetails", default)]
    pub file_details: Vec<FileDetail>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Done,
    Paused,
    Error,
    Meta,
    Active,
}

impl Task {
    pub fn is_http(&self) -> bool {
        self.kind.as_deref() == Some("http")
    }

    pub fn is_queued(&self) -> bool {
        self.is_http() && self.status.as_deref() == Some("queued")
    }

    pub fn status(&self) -> TaskStatus {
        if self.is_http() {
            match self.status.as_deref() {
                Some("done") => TaskStatus::Done,
                Some("error") => TaskStatus::Error,
                Some("paused") | Some("queued") => TaskStatus::Paused,
                Some("probing") => TaskStatus::Meta,
                _ => TaskStatus::Active,
            }
        } else if self.done {
            TaskStatus::Done
        } else if self.paused {
            TaskStatus::Paused
        } else if !self.ready {
            TaskStatus::Meta
        } else {
            TaskStatus::Active
        }
    }

    /// 是否算「下载中」：失败的 HTTP 任务既没完成也没暂停，但不应计入
    pub fn is_active(&self) -> bool {
        matches!(self.status(), TaskStatus::Active | TaskStatus::Meta)
    }

    pub fn display_name(&self) -> String {
        if !self.name.is_empty() {
            self.name.clone()
        } else {
            let short: String = self.info_hash.chars().take(10).collect();
            format!("获取元数据中… {short}")
        }
    }

    pub fn has_files(&self) -> bool {
        if self.is_http() {
            self.status.as_deref() == Some("done")
        } else {
            !self.file_details.is_empty()
        }
    }
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct AppState {
    #[serde(rename = "downloadDir", default)]
    pub download_dir: String,
    #[serde(default)]
    pub torrents: Vec<Task>,
    #[serde(default)]
    pub stats: Stats,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct SpeedPoint {
    #[serde(default)]
    pub t: f64,
    #[serde(default)]
    pub down: f64,
    #[serde(default)]
    pub up: f64,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct SpeedWindow {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Clone, Debug)]
pub enum BackendMsg {
    Ready(AppState),
    State(AppState),
    Notice { kind: String, text: String },
    Response {
        id: u64,
        ok: bool,
        result: Value,
        error: Option<String>,
    },
    Exited,
}

pub struct Backend {
    child: Child,
    stdin: Option<ChildStdin>,
    next_id: u64,
    pub rx: async_channel::Receiver<BackendMsg>,
}

fn find_node() -> String {
    if let Ok(p) = std::env::var("OMNIDOWN_NODE") {
        if !p.trim().is_empty() {
            return p;
        }
    }
    // Finder / 桌面环境启动时 PATH 往往不包含 Homebrew 等目录，按常见位置兜底
    for cand in [
        "/opt/homebrew/bin/node",
        "/usr/local/bin/node",
        "/usr/bin/node",
    ] {
        if std::path::Path::new(cand).exists() {
            return cand.to_string();
        }
    }
    "node".to_string()
}

fn find_backend_script() -> PathBuf {
    if let Ok(p) = std::env::var("OMNIDOWN_BACKEND") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    // 1) 从可执行文件位置向上找仓库根（开发时：ui/target/debug/omnidown）
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..8 {
            let Some(d) = dir else { break };
            let cand = d.join("src/main/backend.js");
            if cand.exists() {
                return cand;
            }
            dir = d.parent().map(|p| p.to_path_buf());
        }
    }
    // 2) 编译期记录的源码目录
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/main/backend.js")
}

impl Backend {
    pub fn spawn() -> Result<Self, String> {
        let node = find_node();
        let script = find_backend_script();
        if !script.exists() {
            return Err(format!("找不到后端脚本：{}", script.display()));
        }
        let mut child = Command::new(&node)
            .arg(&script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("无法启动后端（{node}）：{e}"))?;
        let stdin = child.stdin.take().ok_or("无法获取后端 stdin")?;
        let stdout = child.stdout.take().ok_or("无法获取后端 stdout")?;
        let (tx, rx) = async_channel::unbounded::<BackendMsg>();

        std::thread::Builder::new()
            .name("omnidown-backend-reader".into())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let Ok(v) = serde_json::from_str::<Value>(line) else {
                        continue;
                    };
                    let _ = tx.try_send(parse_message(v));
                }
                let _ = tx.try_send(BackendMsg::Exited);
            })
            .map_err(|e| format!("无法创建后端读取线程：{e}"))?;

        Ok(Self {
            child,
            stdin: Some(stdin),
            next_id: 1,
            rx,
        })
    }

    pub fn request(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let line = json!({ "id": id, "method": method, "params": params }).to_string();
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = stdin.write_all(line.as_bytes());
            let _ = stdin.write_all(b"\n");
            let _ = stdin.flush();
        }
        id
    }

    /// 关闭 stdin 让后端保存状态并退出；超时后强杀。
    pub fn shutdown(&mut self) {
        self.stdin.take();
        let deadline = Instant::now() + Duration::from_millis(2500);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                _ => {}
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn parse_state(payload: Option<&Value>) -> AppState {
    payload
        .cloned()
        .and_then(|v| serde_json::from_value::<AppState>(v).ok())
        .unwrap_or_default()
}

fn parse_message(v: Value) -> BackendMsg {
    if let Some(ev) = v.get("event").and_then(|e| e.as_str()) {
        return match ev {
            "ready" => BackendMsg::Ready(parse_state(v.get("payload"))),
            "state" => BackendMsg::State(parse_state(v.get("payload"))),
            "notice" => {
                let p = v.get("payload");
                let kind = p
                    .and_then(|p| p.get("type"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("info")
                    .to_string();
                let text = p
                    .and_then(|p| p.get("text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                BackendMsg::Notice { kind, text }
            }
            _ => BackendMsg::Notice {
                kind: "info".into(),
                text: String::new(),
            },
        };
    }
    if let Some(id) = v.get("id").and_then(|i| i.as_u64()) {
        return BackendMsg::Response {
            id,
            ok: v.get("ok").and_then(|o| o.as_bool()).unwrap_or(false),
            result: v.get("result").cloned().unwrap_or(Value::Null),
            error: v
                .get("error")
                .and_then(|e| e.as_str())
                .map(|s| s.to_string()),
        };
    }
    BackendMsg::Notice {
        kind: "info".into(),
        text: String::new(),
    }
}
