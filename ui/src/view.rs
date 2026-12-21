//! OmniDown 主界面：用 GPUI 复刻原 Electron 渲染层（`src/renderer/*`）的布局与交互，
//! 通过 `backend.rs` 的 stdio JSON Lines 协议驱动 Node 引擎。

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use gpui::{
    Anchor, Animation, AnimationExt, App, Bounds, BoxShadow, Canvas, ClickEvent, ClipboardItem, Context, Div, Entity,
    ExternalPaths, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement, LineCap,
    LineJoin, MouseButton, MouseDownEvent, PathBuilder, PathPromptOptions, PathStyle, Pixels,
    Point, Render, ScrollHandle, SharedString, StatefulInteractiveElement, StrokeOptions, Subscription, TextAlign, TextRun,
    Window, anchored, canvas, deferred, div, linear_color_stop, linear_gradient, point, prelude::*,
    px, quad, relative, size,
};
use serde_json::{Value, json};

use crate::backend::{
    AppState, Backend, BackendMsg, FileDetail, Limits, SpeedPoint, SpeedWindow, Task, TaskStatus,
};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{
    ACCENT, ACCENT_2, AMBER, BG, CYAN, DIM, GREEN, LINE, MENU_BG, MENU_LINE, MODAL_BG, MUTED,
    PANEL, PANEL_2, PURPLE_LIGHT, RED, TEXT, c, fmt_bytes, fmt_eta, fmt_speed, fmt_waited, now_ms,
};
use crate::{Escape, PasteLink};

// ---------------------------------------------------------------- 颜色小工具

/// 十六进制颜色 + 透明度（0..1）
fn a(hex: u32, alpha: f32) -> Hsla {
    c(hex).opacity(alpha)
}

// ---------------------------------------------------------------- 状态类型

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Active,
    Done,
    Paused,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilesMode {
    Select,
    Play,
}

struct FilesModalState {
    hash: String,
    mode: FilesMode,
    selections: HashMap<usize, bool>,
    picked: Option<usize>,
}

enum Modal {
    None,
    Speed,
    Files(FilesModalState),
    Chart,
}

#[derive(Clone)]
struct MenuState {
    hash: String,
    x: Pixels,
    y: Pixels,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Info,
    Success,
    Warn,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    expires_at: f64,
}

enum Pending {
    Ignore,
    AddMagnet,
    AddPaths,
    SetLimits { down: f64, up: f64 },
    SetFileSelection,
    Play,
    OpenFolder,
    Reveal,
    Remove { delete_files: bool },
    SetDir,
    SpeedSeries { key: String },
    DiskInfo,
}

// ---------------------------------------------------------------- 图标

#[derive(Clone, Copy)]
enum Icon {
    Play,
    Pause,
    Files,
    Folder,
    More,
    Chart,
}

fn stroke_style(width: Pixels) -> PathStyle {
    PathStyle::Stroke(StrokeOptions {
        line_width: width.as_f32(),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    })
}

/// 用 canvas 画 16x16 线性图标（坐标取自原 index.html 里的内联 SVG）
fn icon(kind: Icon, size_px: f32, color: Hsla) -> Canvas<()> {
    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            let s = bounds.size.width / 16.0; // Pixels / 16
            let ox = bounds.origin.x;
            let oy = bounds.origin.y;
            let pt = move |x: f32, y: f32| point(ox + s * x, oy + s * y);
            match kind {
                Icon::Play => {
                    let mut b = PathBuilder::fill();
                    b.add_polygon(&[pt(4.5, 2.8), pt(13.0, 8.0), pt(4.5, 13.2)], true);
                    if let Ok(p) = b.build() {
                        window.paint_path(p, color);
                    }
                }
                Icon::Pause => {
                    for x in [4.0f32, 9.4] {
                        let quad_bounds = Bounds::new(pt(x, 3.0), size(s * 2.6, s * 10.0));
                        window.paint_quad(quad(
                            quad_bounds,
                            px(1.0 * s.as_f32()),
                            color,
                            px(0.),
                            gpui::transparent_black(),
                            Default::default(),
                        ));
                    }
                }
                Icon::More => {
                    for y in [3.0f32, 8.0, 13.0] {
                        let r = s * 1.4;
                        let c0 = pt(8.0, y);
                        let mut b = PathBuilder::fill();
                        b.move_to(point(c0.x + r, c0.y));
                        b.arc_to(point(r, r), px(0.), false, true, point(c0.x - r, c0.y));
                        b.arc_to(point(r, r), px(0.), false, true, point(c0.x + r, c0.y));
                        b.close();
                        if let Ok(p) = b.build() {
                            window.paint_path(p, color);
                        }
                    }
                }
                Icon::Folder => {
                    let w = px(1.3 * s.as_f32());
                    let mut b = PathBuilder::stroke(w).with_style(stroke_style(w));
                    b.move_to(pt(1.5, 3.5));
                    b.line_to(pt(5.5, 3.5));
                    b.line_to(pt(6.7, 5.0));
                    b.line_to(pt(14.5, 5.0));
                    b.line_to(pt(14.5, 12.5));
                    b.line_to(pt(1.5, 12.5));
                    b.close();
                    if let Ok(p) = b.build() {
                        window.paint_path(p, color);
                    }
                }
                Icon::Files => {
                    let w = px(1.3 * s.as_f32());
                    let mut b = PathBuilder::stroke(w).with_style(stroke_style(w));
                    b.move_to(pt(3.0, 1.5));
                    b.line_to(pt(10.0, 1.5));
                    b.line_to(pt(13.0, 4.5));
                    b.line_to(pt(13.0, 14.5));
                    b.line_to(pt(3.0, 14.5));
                    b.close();
                    b.move_to(pt(5.5, 7.0));
                    b.line_to(pt(10.5, 7.0));
                    b.move_to(pt(5.5, 9.5));
                    b.line_to(pt(10.5, 9.5));
                    b.move_to(pt(5.5, 12.0));
                    b.line_to(pt(8.5, 12.0));
                    if let Ok(p) = b.build() {
                        window.paint_path(p, color);
                    }
                }
                Icon::Chart => {
                    let w = px(1.4 * s.as_f32());
                    let mut b = PathBuilder::stroke(w).with_style(stroke_style(w));
                    b.move_to(pt(1.5, 13.0));
                    b.line_to(pt(5.5, 8.0));
                    b.line_to(pt(8.5, 11.0));
                    b.line_to(pt(14.0, 4.5));
                    b.line_to(pt(14.0, 13.0));
                    b.close();
                    if let Ok(p) = b.build() {
                        window.paint_path(p, color);
                    }
                }
            }
        },
    )
    .size(px(size_px))
}

// ---------------------------------------------------------------- 空状态螺旋

/// 原 index.html 里的单臂阿基米德螺线（viewBox 0 0 64 64）
const SPIRAL: [(f32, f32); 64] = [
    (12.58, 46.11),
    (16.15, 49.39),
    (20.21, 51.87),
    (22.38, 52.79),
    (24.73, 53.50),
    (27.00, 53.93),
    (29.40, 54.14),
    (31.79, 54.09),
    (34.14, 53.78),
    (36.42, 53.23),
    (38.61, 52.44),
    (40.69, 51.44),
    (42.62, 50.22),
    (44.40, 48.82),
    (46.08, 47.16),
    (48.32, 44.19),
    (50.00, 40.80),
    (51.00, 37.22),
    (51.32, 33.58),
    (50.93, 29.90),
    (49.86, 26.42),
    (48.17, 23.27),
    (45.88, 20.47),
    (42.79, 18.01),
    (39.22, 16.30),
    (35.34, 15.44),
    (31.46, 15.51),
    (27.70, 16.48),
    (24.29, 18.32),
    (22.78, 19.55),
    (21.44, 20.94),
    (19.39, 24.10),
    (18.64, 25.97),
    (18.15, 27.98),
    (17.95, 30.00),
    (18.04, 32.00),
    (18.41, 33.93),
    (19.07, 35.84),
    (19.99, 37.59),
    (21.18, 39.21),
    (22.59, 40.61),
    (24.16, 41.75),
    (25.92, 42.64),
    (27.77, 43.23),
    (29.71, 43.51),
    (31.63, 43.46),
    (33.47, 43.11),
    (35.24, 42.45),
    (36.98, 41.40),
    (38.46, 40.08),
    (39.65, 38.50),
    (40.48, 36.77),
    (40.96, 34.91),
    (41.04, 33.00),
    (40.72, 31.14),
    (40.02, 29.40),
    (38.86, 27.78),
    (37.34, 26.50),
    (35.59, 25.68),
    (33.70, 25.36),
    (31.83, 25.58),
    (30.15, 26.32),
    (28.80, 27.53),
    (27.95, 29.06),
];

fn spiral(angle: f32) -> Canvas<()> {
    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            let s = bounds.size.width / 64.0;
            let ox = bounds.origin.x;
            let oy = bounds.origin.y;
            let (sin, cos) = angle.sin_cos();
            let w = px(7.5 * s.as_f32());
            let mut b = PathBuilder::stroke(w).with_style(stroke_style(w));
            for (i, (x, y)) in SPIRAL.iter().enumerate() {
                let dx = *x - 32.0;
                let dy = *y - 32.0;
                let rx = 32.0 + dx * cos - dy * sin;
                let ry = 32.0 + dx * sin + dy * cos;
                let p = point(ox + s * rx, oy + s * ry);
                if i == 0 {
                    b.move_to(p);
                } else {
                    b.line_to(p);
                }
            }
            if let Ok(path) = b.build() {
                window.paint_path(path, a(ACCENT, 0.92));
            }
        },
    )
    .size(px(72.))
}

// ---------------------------------------------------------------- 视图

pub struct OmniDownView {
    backend: Option<Backend>,
    state: AppState,
    filter: Filter,
    toasts: Vec<Toast>,
    input: Entity<TextInput>,
    limit_down: Entity<TextInput>,
    limit_up: Entity<TextInput>,
    modal: Modal,
    menu: Option<MenuState>,
    disk_text: String,
    disk_ticks: u32,
    pending: HashMap<u64, Pending>,
    chart_points: Vec<SpeedPoint>,
    chart_windows: Vec<SpeedWindow>,
    chart_key: String,
    scroll: ScrollHandle,
    root_focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl OmniDownView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(
                "粘贴下载链接：HTTP/HTTPS 直链、磁力链接或 40 位 info hash，回车添加（支持多个）",
                px(12.5),
                c(TEXT),
                c(DIM),
                cx,
            )
        });
        let limit_down = cx.new(|cx| TextInput::new("0 = 不限", px(13.), c(TEXT), c(DIM), cx));
        let limit_up = cx.new(|cx| TextInput::new("0 = 不限", px(13.), c(TEXT), c(DIM), cx));

        let mut subs = Vec::new();
        subs.push(cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Enter) {
                this.submit_add(cx);
            }
        }));
        subs.push(cx.subscribe(&limit_down, |this, _, event, cx| {
            if matches!(event, InputEvent::Enter) {
                this.save_limits(cx);
            }
        }));
        subs.push(cx.subscribe(&limit_up, |this, _, event, cx| {
            if matches!(event, InputEvent::Enter) {
                this.save_limits(cx);
            }
        }));
        let input_focus = input.focus_handle(cx);
        subs.push(cx.on_focus_in(&input_focus, window, |_, _, cx| cx.notify()));
        subs.push(cx.on_focus_out(&input_focus, window, |_, _, _, cx| cx.notify()));

        let mut spawn_error = None;
        let backend = match Backend::spawn() {
            Ok(b) => Some(b),
            Err(e) => {
                spawn_error = Some(e);
                None
            }
        };
        let rx = backend.as_ref().map(|b| b.rx.clone());

        let mut view = Self {
            backend,
            state: AppState::default(),
            filter: Filter::All,
            toasts: Vec::new(),
            input,
            limit_down,
            limit_up,
            modal: Modal::None,
            menu: None,
            disk_text: String::new(),
            disk_ticks: 0,
            pending: HashMap::new(),
            chart_points: Vec::new(),
            chart_windows: Vec::new(),
            chart_key: "5m".to_string(),
            scroll: ScrollHandle::new(),
            root_focus: cx.focus_handle(),
            _subs: subs,
        };

        if let Some(err) = spawn_error {
            view.push_toast(format!("后端启动失败：{err}"), ToastKind::Error, 6000.);
        }

        if let Some(rx) = rx {
            cx.spawn(async move |this, cx| {
                while let Ok(msg) = rx.recv().await {
                    if this
                        .update(cx, |this, cx| this.handle_msg(msg, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1000))
                    .await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        view
    }

    // ------------------------------------------------------------ 工具方法

    fn request(&mut self, method: &str, params: Value, pending: Pending) {
        if let Some(backend) = self.backend.as_mut() {
            let id = backend.request(method, params);
            self.pending.insert(id, pending);
        }
    }

    fn push_toast(&mut self, text: impl Into<String>, kind: ToastKind, ms: f64) {
        let text = text.into();
        if text.is_empty() {
            return;
        }
        self.toasts.push(Toast {
            text,
            kind,
            expires_at: now_ms() + ms,
        });
        // 最多保留 6 条，避免无限堆积
        if self.toasts.len() > 6 {
            let drop_n = self.toasts.len() - 6;
            self.toasts.drain(0..drop_n);
        }
    }

    fn find_task(&self, hash: &str) -> Option<&Task> {
        self.state.torrents.iter().find(|t| t.info_hash == hash)
    }

    fn visible_tasks(&self) -> Vec<&Task> {
        let mut list: Vec<&Task> = self
            .state
            .torrents
            .iter()
            .filter(|t| match self.filter {
                Filter::All => true,
                Filter::Active => t.is_active(),
                Filter::Done => t.done,
                Filter::Paused => t.paused,
            })
            .collect();
        list.sort_by(|x, y| {
            if x.done != y.done {
                if x.done {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                }
            } else {
                y.added_at
                    .partial_cmp(&x.added_at)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }
        });
        list
    }

    // ------------------------------------------------------------ 后端消息

    fn handle_msg(&mut self, msg: BackendMsg, cx: &mut Context<Self>) {
        match msg {
            BackendMsg::Ready(state) => {
                self.state = state;
                self.request("disk-info", json!([]), Pending::DiskInfo);
            }
            BackendMsg::State(state) => {
                self.state = state;
            }
            BackendMsg::Notice { kind, text } => {
                let k = match kind.as_str() {
                    "warn" => ToastKind::Warn,
                    "success" => ToastKind::Success,
                    "error" => ToastKind::Error,
                    _ => ToastKind::Info,
                };
                self.push_toast(text, k, 4200.);
            }
            BackendMsg::Response {
                id,
                ok,
                result,
                error,
            } => {
                self.handle_response(id, ok, result, error, cx);
            }
            BackendMsg::Exited => {
                self.push_toast("后端进程已退出", ToastKind::Error, 5000.);
            }
        }
        cx.notify();
    }

    fn handle_response(
        &mut self,
        id: u64,
        ok: bool,
        result: Value,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        let outer_err = if ok {
            None
        } else {
            Some(error.unwrap_or_else(|| "请求失败".to_string()))
        };
        let res_ok = result.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        let res_err = |fallback: &str| -> String {
            result
                .get("error")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback)
                .to_string()
        };

        match pending {
            Pending::Ignore => {}
            Pending::AddMagnet => {
                if let Some(err) = outer_err {
                    self.push_toast(err, ToastKind::Error, 4200.);
                } else if res_ok {
                    let added = result.get("added").and_then(|v| v.as_u64()).unwrap_or(0);
                    self.input.update(cx, |input, cx| input.set_text("", cx));
                    self.push_toast(
                        format!("已添加 {added} 个任务"),
                        ToastKind::Success,
                        3200.,
                    );
                    if let Some(err) = result
                        .get("error")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        self.push_toast(err.to_string(), ToastKind::Warn, 4200.);
                    }
                } else {
                    self.push_toast(res_err("添加失败"), ToastKind::Error, 4200.);
                }
            }
            Pending::AddPaths => {
                if let Some(err) = outer_err {
                    self.push_toast(err, ToastKind::Error, 3200.);
                } else if res_ok {
                    let added = result.get("added").and_then(|v| v.as_u64()).unwrap_or(0);
                    self.push_toast(
                        format!("已添加 {added} 个下载任务"),
                        ToastKind::Success,
                        3200.,
                    );
                    if let Some(err) = result
                        .get("error")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        self.push_toast(err.to_string(), ToastKind::Warn, 4200.);
                    }
                } else {
                    self.push_toast(res_err("添加失败"), ToastKind::Error, 3200.);
                }
            }
            Pending::SetLimits { down, up } => {
                if let Some(err) = outer_err {
                    self.push_toast(err, ToastKind::Error, 3200.);
                } else if res_ok {
                    self.state.stats.limits = Limits { down, up };
                    if matches!(self.modal, Modal::Speed) {
                        self.modal = Modal::None;
                    }
                } else {
                    self.push_toast("限速设置失败", ToastKind::Error, 3200.);
                }
            }
            Pending::SetFileSelection => {
                if outer_err.is_none() && res_ok {
                    self.push_toast("文件选择已更新", ToastKind::Success, 3200.);
                } else {
                    self.push_toast("更新失败", ToastKind::Error, 3200.);
                }
            }
            Pending::Play => {
                if let Some(err) = outer_err {
                    self.push_toast(err, ToastKind::Error, 3200.);
                } else if res_ok {
                    if result.get("local").and_then(|v| v.as_bool()).unwrap_or(false) {
                        if let Some(path) = result.get("path").and_then(|v| v.as_str()) {
                            cx.open_with_system(Path::new(path));
                            self.push_toast(
                                "已用系统播放器打开本地文件",
                                ToastKind::Success,
                                3200.,
                            );
                        }
                    } else if let Some(url) = result.get("url").and_then(|v| v.as_str()) {
                        cx.open_url(url);
                        self.push_toast(
                            "已启动边下边播（用系统播放器打开）",
                            ToastKind::Success,
                            3200.,
                        );
                    }
                } else {
                    self.push_toast(res_err("播放失败"), ToastKind::Error, 3200.);
                }
            }
            Pending::OpenFolder => {
                if let Some(err) = outer_err {
                    self.push_toast(err, ToastKind::Error, 3200.);
                } else if res_ok {
                    if let Some(dir) = result.get("dir").and_then(|v| v.as_str()) {
                        cx.open_with_system(Path::new(dir));
                    }
                } else {
                    self.push_toast(res_err("打开文件夹失败"), ToastKind::Error, 3200.);
                }
            }
            Pending::Reveal => {
                if let Some(err) = outer_err {
                    self.push_toast(err, ToastKind::Error, 3200.);
                } else if res_ok {
                    if let Some(path) = result.get("path").and_then(|v| v.as_str()) {
                        cx.reveal_path(Path::new(path));
                    } else if let Some(dir) = result.get("dir").and_then(|v| v.as_str()) {
                        cx.open_with_system(Path::new(dir));
                    }
                } else {
                    self.push_toast(res_err("无法打开文件位置"), ToastKind::Error, 3200.);
                }
            }
            Pending::Remove { delete_files } => {
                if let Some(err) = outer_err {
                    self.push_toast(err, ToastKind::Error, 3200.);
                } else if res_ok {
                    if delete_files {
                        self.push_toast("已移除任务并删除文件", ToastKind::Warn, 3200.);
                    } else {
                        self.push_toast("已移除任务（文件保留）", ToastKind::Info, 3200.);
                    }
                } else {
                    self.push_toast(res_err("移除失败"), ToastKind::Error, 3200.);
                }
            }
            Pending::SetDir => {
                if let Some(err) = outer_err {
                    self.push_toast(err, ToastKind::Error, 3200.);
                } else if res_ok {
                    if let Some(dir) = result.get("dir").and_then(|v| v.as_str()) {
                        self.state.download_dir = dir.to_string();
                    }
                    self.push_toast(
                        "下载目录已更新（仅对新任务生效）",
                        ToastKind::Success,
                        3200.,
                    );
                } else {
                    self.push_toast(res_err("设置下载目录失败"), ToastKind::Error, 3200.);
                }
            }
            Pending::SpeedSeries { key } => {
                if outer_err.is_none() && res_ok {
                    if let Ok(windows) = serde_json::from_value::<Vec<SpeedWindow>>(
                        result.get("windows").cloned().unwrap_or(Value::Null),
                    ) {
                        if !windows.is_empty() {
                            self.chart_windows = windows;
                        }
                    }
                    if key == self.chart_key {
                        self.chart_points = serde_json::from_value::<Vec<SpeedPoint>>(
                            result.get("points").cloned().unwrap_or(Value::Null),
                        )
                        .unwrap_or_default();
                    }
                }
            }
            Pending::DiskInfo => {
                if outer_err.is_none() && res_ok {
                    self.disk_text = result
                        .get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                }
            }
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = now_ms();
        self.toasts.retain(|t| t.expires_at > now);
        self.disk_ticks = self.disk_ticks.wrapping_add(1);
        if self.disk_ticks % 30 == 0 {
            self.request("disk-info", json!([]), Pending::DiskInfo);
        }
        if matches!(self.modal, Modal::Chart) {
            let key = self.chart_key.clone();
            self.request(
                "speed-series",
                json!([key]),
                Pending::SpeedSeries { key },
            );
        }
        cx.notify();
    }

    // ------------------------------------------------------------ 用户操作

    fn submit_add(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).content().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.request("add-magnet", json!([text]), Pending::AddMagnet);
        cx.notify();
    }

    fn on_add_click(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).content().trim().to_string();
        if text.is_empty() {
            let handle = self.input.focus_handle(cx);
            window.focus(&handle, cx);
            cx.notify();
        } else {
            self.submit_add(cx);
        }
    }

    fn choose_torrent_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("选择种子文件".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let list: Vec<String> = paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                if !list.is_empty() {
                    let _ = this.update_in(cx, |this, _window, cx| {
                        this.request("add-paths", json!([list]), Pending::AddPaths);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn choose_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择下载目录".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(dir) = paths.first() {
                    let dir = dir.to_string_lossy().to_string();
                    let _ = this.update_in(cx, |this, _window, cx| {
                        this.request("set-dir", json!([dir]), Pending::SetDir);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn on_drop_paths(
        &mut self,
        paths: &ExternalPaths,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let torrents: Vec<String> = paths
            .paths()
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .filter(|p| p.to_lowercase().ends_with(".torrent"))
            .collect();
        if torrents.is_empty() {
            self.push_toast(
                "只支持 .torrent 种子文件或下载链接",
                ToastKind::Warn,
                3200.,
            );
        } else {
            self.request("add-paths", json!([torrents]), Pending::AddPaths);
        }
        cx.notify();
    }

    fn copy_link(&mut self, hash: String, cx: &mut Context<Self>) {
        let Some(task) = self.find_task(&hash) else {
            return;
        };
        let uri = task.magnet_uri.clone();
        let is_http = task.is_http();
        if uri.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(uri));
        self.push_toast(
            if is_http {
                "下载链接已复制"
            } else {
                "磁力链接已复制"
            },
            ToastKind::Success,
            1600.,
        );
        cx.notify();
    }

    fn on_play(&mut self, hash: String, cx: &mut Context<Self>) {
        let Some(task) = self.find_task(&hash) else {
            return;
        };
        let details_len = task.file_details.len();
        if details_len > 1 {
            self.open_files_modal(hash, FilesMode::Play, cx);
            return;
        }
        self.request("play", json!([hash, 0]), Pending::Play);
        cx.notify();
    }

    fn on_toggle(&mut self, hash: String, paused: bool, cx: &mut Context<Self>) {
        let method = if paused { "resume" } else { "pause" };
        self.request(method, json!([hash]), Pending::Ignore);
        cx.notify();
    }

    fn open_folder(&mut self, hash: String, cx: &mut Context<Self>) {
        self.request("open-folder", json!([hash]), Pending::OpenFolder);
        cx.notify();
    }

    fn open_menu(
        &mut self,
        hash: String,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vp = window.viewport_size();
        let x = (ev.position.x - px(155.))
            .max(px(8.))
            .min((vp.width - px(196.)).max(px(8.)));
        let y = (ev.position.y + px(21.))
            .max(px(8.))
            .min((vp.height - px(190.)).max(px(8.)));
        self.menu = Some(MenuState { hash, x, y });
        cx.notify();
    }

    fn menu_copy(&mut self, hash: String, cx: &mut Context<Self>) {
        self.menu = None;
        self.copy_link(hash, cx);
    }

    fn menu_reveal(&mut self, hash: String, cx: &mut Context<Self>) {
        self.menu = None;
        self.request("reveal", json!([hash]), Pending::Reveal);
        cx.notify();
    }

    fn menu_remove(&mut self, hash: String, delete_files: bool, cx: &mut Context<Self>) {
        self.menu = None;
        self.request(
            "remove",
            json!([hash, delete_files]),
            Pending::Remove { delete_files },
        );
        cx.notify();
    }

    fn open_files_modal(&mut self, hash: String, mode: FilesMode, cx: &mut Context<Self>) {
        self.modal = Modal::Files(FilesModalState {
            hash,
            mode,
            selections: HashMap::new(),
            picked: None,
        });
        self.menu = None;
        cx.notify();
    }

    fn default_selected(&self, hash: &str, idx: usize) -> bool {
        self.find_task(hash)
            .and_then(|t| t.file_details.iter().find(|f| f.index == idx))
            .map(|f| f.selected)
            .unwrap_or(true)
    }

    fn on_file_row_click(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some((_hash, mode)) = (match &self.modal {
            Modal::Files(st) => Some((st.hash.clone(), st.mode)),
            _ => None,
        }) else {
            return;
        };
        if mode == FilesMode::Play {
            if let Modal::Files(st) = &mut self.modal {
                st.picked = Some(idx);
            }
        } else {
            self.toggle_file(idx, cx);
            return;
        }
        cx.notify();
    }

    fn toggle_file(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(hash) = (match &self.modal {
            Modal::Files(st) => Some(st.hash.clone()),
            _ => None,
        }) else {
            return;
        };
        let default_selected = self.default_selected(&hash, idx);
        if let Modal::Files(st) = &mut self.modal {
            let current = st.selections.get(&idx).copied().unwrap_or(default_selected);
            st.selections.insert(idx, !current);
        }
        cx.notify();
    }

    fn save_files(&mut self, cx: &mut Context<Self>) {
        enum Action {
            None,
            Play(String, usize),
            Select(String, Vec<Value>),
        }
        let action = {
            let Modal::Files(st) = &self.modal else {
                return;
            };
            if st.mode == FilesMode::Play {
                let details: Vec<FileDetail> = self
                    .find_task(&st.hash)
                    .map(|t| t.file_details.clone())
                    .unwrap_or_default();
                let index = st
                    .picked
                    .or_else(|| {
                        details
                            .iter()
                            .find(|f| f.selected && f.progress > 0.0)
                            .map(|f| f.index)
                    })
                    .or_else(|| details.iter().find(|f| f.selected).map(|f| f.index))
                    .unwrap_or(0);
                Action::Play(st.hash.clone(), index)
            } else {
                let selections: Vec<Value> = st
                    .selections
                    .iter()
                    .map(|(index, selected)| json!({ "index": index, "selected": selected }))
                    .collect();
                if selections.is_empty() {
                    Action::None
                } else {
                    Action::Select(st.hash.clone(), selections)
                }
            }
        };
        self.modal = Modal::None;
        match action {
            Action::None => {}
            Action::Play(hash, index) => {
                self.request("play", json!([hash, index]), Pending::Play);
            }
            Action::Select(hash, selections) => {
                self.request(
                    "set-file-selection",
                    json!([hash, selections]),
                    Pending::SetFileSelection,
                );
            }
        }
        cx.notify();
    }

    fn open_speed_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let limits = self.state.stats.limits.clone();
        let down = if limits.down > 0.0 {
            format!("{}", (limits.down / 1024.0).round() as i64)
        } else {
            String::new()
        };
        let up = if limits.up > 0.0 {
            format!("{}", (limits.up / 1024.0).round() as i64)
        } else {
            String::new()
        };
        self.limit_down.update(cx, |i, cx| i.set_text(down, cx));
        self.limit_up.update(cx, |i, cx| i.set_text(up, cx));
        self.modal = Modal::Speed;
        self.menu = None;
        let handle = self.limit_down.focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn save_limits(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.modal, Modal::Speed) {
            return;
        }
        let d = parse_float_prefix(self.limit_down.read(cx).content());
        let u = parse_float_prefix(self.limit_up.read(cx).content());
        let down = if d.is_finite() && d > 0.0 {
            (d * 1024.0).round()
        } else {
            -1.0
        };
        let up = if u.is_finite() && u > 0.0 {
            (u * 1024.0).round()
        } else {
            -1.0
        };
        self.request(
            "set-limits",
            json!([down, up]),
            Pending::SetLimits { down, up },
        );
        cx.notify();
    }

    fn open_chart(&mut self, cx: &mut Context<Self>) {
        self.modal = Modal::Chart;
        self.menu = None;
        self.chart_points.clear();
        if self.chart_key.is_empty() {
            self.chart_key = "5m".to_string();
        }
        let key = self.chart_key.clone();
        self.request(
            "speed-series",
            json!([key]),
            Pending::SpeedSeries { key },
        );
        cx.notify();
    }

    fn select_chart_window(&mut self, key: String, cx: &mut Context<Self>) {
        self.chart_key = key.clone();
        self.chart_points.clear();
        self.request(
            "speed-series",
            json!([key]),
            Pending::SpeedSeries { key },
        );
        cx.notify();
    }

    fn close_modals(&mut self, cx: &mut Context<Self>) {
        self.modal = Modal::None;
        cx.notify();
    }

    fn on_mask_click(&mut self, cx: &mut Context<Self>) {
        if matches!(self.modal, Modal::Speed | Modal::Files(_)) {
            self.modal = Modal::None;
            cx.notify();
        }
    }

    fn on_escape(&mut self, _: &Escape, _window: &mut Window, cx: &mut Context<Self>) {
        let had_menu = self.menu.take().is_some();
        let had_modal = !matches!(self.modal, Modal::None);
        self.modal = Modal::None;
        if had_menu || had_modal {
            cx.notify();
        }
    }

    fn on_paste_link(&mut self, _: &PasteLink, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.focus_handle(cx).is_focused(window) {
            return;
        }
        if !self.input.read(cx).content().trim().is_empty() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if looks_like_link(&text) {
            let text = text.trim().to_string();
            self.input.update(cx, |input, cx| input.set_text(text, cx));
            self.push_toast(
                "已从剪贴板填入下载链接，按回车添加",
                ToastKind::Info,
                2600.,
            );
            cx.notify();
        }
    }

    // ------------------------------------------------------------ 渲染：标题栏

    fn render_titlebar(&self, cx: &mut Context<Self>) -> Div {
        let is_mac = cfg!(target_os = "macos");
        let stats = &self.state.stats;
        let limits = &stats.limits;
        let limited = !(limits.down < 0.0 && limits.up < 0.0);
        let speed_label = if !limited {
            "不限速".to_string()
        } else {
            let mut parts = Vec::new();
            if limits.down > 0.0 {
                parts.push(format!("↓{}", fmt_speed(limits.down)));
            }
            if limits.up > 0.0 {
                parts.push(format!("↑{}", fmt_speed(limits.up)));
            }
            if parts.is_empty() {
                "已限速".to_string()
            } else {
                parts.join(" ")
            }
        };

        let mut bar = div()
            .flex_none()
            .h(px(52.))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(c(LINE))
            .bg(a(BG, 0.35))
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.start_window_move()
            });
        bar = bar.pl(px(if is_mac { 92. } else { 18. })).pr(px(18.));

        bar.child(
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .child(
                    div()
                        .w(px(22.))
                        .h(px(22.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(linear_gradient(
                            140.,
                            linear_color_stop(c(ACCENT), 0.0),
                            linear_color_stop(c(ACCENT_2), 1.0),
                        ))
                        .text_color(gpui::white())
                        .text_size(px(10.))
                        .child("▼"),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("OmniDown"),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .text_size(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_color(c(ACCENT))
                        .child("↓")
                        .child(
                            div()
                                .text_color(c(TEXT))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(fmt_speed(stats.download_speed)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_color(c(GREEN))
                        .child("↑")
                        .child(
                            div()
                                .text_color(c(TEXT))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(fmt_speed(stats.upload_speed)),
                        ),
                )
                .child(
                    div()
                        .text_color(c(MUTED))
                        .child(format!("{} 个任务", stats.count)),
                )
                .child(
                    div()
                        .id("btn-speed")
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if limited {
                            a(AMBER, 0.4)
                        } else {
                            c(LINE)
                        })
                        .bg(a(0xffffff, 0.04))
                        .text_size(px(11.5))
                        .text_color(if limited { c(AMBER) } else { c(MUTED) })
                        .cursor_pointer()
                        .hover(|s| s.border_color(a(ACCENT, 0.55)).text_color(c(TEXT)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_speed_modal(window, cx)
                        }))
                        .child(speed_label),
                )
                .child(
                    div()
                        .id("btn-chart")
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(c(LINE))
                        .bg(a(0xffffff, 0.04))
                        .text_size(px(11.5))
                        .text_color(c(MUTED))
                        .cursor_pointer()
                        .hover(|s| s.border_color(a(ACCENT, 0.55)).text_color(c(TEXT)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| this.open_chart(cx)))
                        .child(icon(Icon::Chart, 13.0, c(MUTED)))
                        .child("图表"),
                ),
        )
    }

    // ------------------------------------------------------------ 渲染：侧栏

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let all = &self.state.torrents;
        let c_all = all.len();
        let c_active = all.iter().filter(|t| !t.done && !t.paused).count();
        let c_done = all.iter().filter(|t| t.done).count();
        let c_paused = all.iter().filter(|t| t.paused).count();

        let dir_text = if self.state.download_dir.is_empty() {
            "—".to_string()
        } else {
            self.state.download_dir.clone()
        };

        div()
            .w(px(200.))
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .px(px(12.))
            .py(px(14.))
            .border_r_1()
            .border_color(c(LINE))
            .bg(a(PANEL, 0.55))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(self.render_filter(
                        "全部",
                        c_all,
                        self.filter == Filter::All,
                        Filter::All,
                        cx,
                    ))
                    .child(self.render_filter(
                        "下载中",
                        c_active,
                        self.filter == Filter::Active,
                        Filter::Active,
                        cx,
                    ))
                    .child(self.render_filter(
                        "已完成",
                        c_done,
                        self.filter == Filter::Done,
                        Filter::Done,
                        cx,
                    ))
                    .child(self.render_filter(
                        "已暂停",
                        c_paused,
                        self.filter == Filter::Paused,
                        Filter::Paused,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(c(MUTED))
                            .pl(px(3.))
                            .child("保存到"),
                    )
                    .child(
                        div()
                            .id("btn-dir")
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(9.))
                            .bg(a(0xffffff, 0.04))
                            .border_1()
                            .border_color(c(LINE))
                            .text_size(px(11.5))
                            .text_color(c(TEXT))
                            .truncate()
                            .cursor_pointer()
                            .hover(|s| s.border_color(a(ACCENT, 0.55)).bg(a(ACCENT, 0.1)))
                            .on_click(cx.listener(|this, _, window, cx| this.choose_dir(window, cx)))
                            .child(dir_text),
                    ),
            )
    }

    fn render_filter(
        &self,
        label: &'static str,
        count: usize,
        active: bool,
        filter: Filter,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let mut item = div()
            .id(SharedString::from(format!("filter-{label}")))
            .flex()
            .items_center()
            .justify_between()
            .px(px(11.))
            .py(px(9.))
            .rounded(px(9.))
            .border_1()
            .cursor_pointer()
            .text_color(if active { c(TEXT) } else { c(MUTED) })
            .font_weight(FontWeight::MEDIUM)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.filter = filter;
                cx.notify();
            }));
        if active {
            item = item
                .bg(linear_gradient(
                    120.,
                    linear_color_stop(a(ACCENT, 0.18), 0.0),
                    linear_color_stop(a(ACCENT_2, 0.16), 1.0),
                ))
                .border_color(a(ACCENT, 0.28));
        } else {
            item = item
                .border_color(a(0xffffff, 0.0))
                .hover(|s| s.bg(a(0xffffff, 0.045)).text_color(c(TEXT)));
        }
        item.child(div().child(label)).child(
            div()
                .text_size(px(11.))
                .px(px(7.))
                .py(px(1.))
                .rounded_full()
                .bg(if active {
                    a(ACCENT, 0.25)
                } else {
                    a(0xffffff, 0.06)
                })
                .text_color(if active { c(TEXT) } else { c(MUTED) })
                .child(count.to_string()),
        )
    }

    // ------------------------------------------------------------ 渲染：添加栏 + 列表

    fn render_addbar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let focused = self.input.focus_handle(cx).is_focused(window);
        let input_box = div()
            .flex_1()
            .min_w(px(0.))
            .h(px(38.))
            .flex()
            .items_center()
            .px(px(12.))
            .rounded(px(11.))
            .border_1()
            .border_color(if focused { a(ACCENT, 0.7) } else { c(LINE) })
            .bg(a(0x0a0d14, 0.75))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    let handle = this.input.focus_handle(cx);
                    window.focus(&handle, cx);
                }),
            )
            .child(self.input.clone());

        div()
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(16.))
            .pt(px(14.))
            .pb(px(12.))
            .border_b_1()
            .border_color(c(LINE))
            .child(input_box)
            .child(primary_button(
                "添加",
                38.,
                cx.listener(Self::on_add_click),
            ))
            .child(ghost_button(
                "种子文件",
                38.,
                cx.listener(|this, _, window, cx| this.choose_torrent_files(window, cx)),
            ))
    }

    fn render_list(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let visible = self.visible_tasks();
        let mut list = div()
            .id("task-list")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(16.))
            .pt(px(12.))
            .pb(px(22.))
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(a(ACCENT, 0.05)));
        if visible.is_empty() {
            list = list.child(self.render_empty());
        } else {
            list = list.children(visible.into_iter().map(|t| self.render_row(t, cx)));
        }
        list
    }

    fn render_empty(&self) -> Div {
        let title = if self.filter == Filter::All {
            "还没有任务"
        } else {
            "这个分类下没有任务"
        };
        // 用 GPUI 的动画驱动逐帧重绘（9s 一圈，与旧界面 CSS `spin 9s linear infinite` 一致，
        // 并自动遵循系统的「减弱动态效果」设置）；不要在渲染时读墙钟，否则只有其它重绘
        // （后端状态事件 / 1s tick）发生时才会动，看起来一卡一卡的。
        let art = spiral(0.0).with_animation(
            "empty-spiral",
            Animation::new(Duration::from_secs(9)).repeat(),
            |_, delta| spiral(delta * std::f32::consts::TAU),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_color(c(MUTED))
            .text_center()
            .child(art)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(0xb9c6da))
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .text_size(px(12.5))
                    .child("粘贴下载链接（HTTP 直链 / 磁力链接），或把")
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(5.))
                            .bg(a(0xffffff, 0.08))
                            .text_size(px(12.))
                            .child(".torrent"),
                    )
                    .child("文件拖到这里"),
            )
    }

    fn render_row(&self, t: &Task, cx: &mut Context<Self>) -> Div {
        let status = t.status();
        let is_http = t.is_http();
        let frac: f32 = if status == TaskStatus::Done {
            1.0
        } else {
            t.progress.clamp(0.0, 1.0) as f32
        };
        let pct = (t.progress * 100.0).round().clamp(0.0, 100.0) as i32;
        let hash = t.info_hash.clone();

        let ring_color = if is_http {
            c(CYAN)
        } else {
            match status {
                TaskStatus::Done => c(GREEN),
                TaskStatus::Paused => c(AMBER),
                TaskStatus::Error => c(RED),
                _ => c(ACCENT),
            }
        };
        let border_color = match status {
            TaskStatus::Done => a(GREEN, 0.32),
            TaskStatus::Paused => a(AMBER, 0.22),
            TaskStatus::Error => a(RED, 0.4),
            _ => c(LINE),
        };
        let badge_color = if is_http {
            c(CYAN)
        } else {
            match status {
                TaskStatus::Done => c(GREEN),
                TaskStatus::Paused => c(AMBER),
                TaskStatus::Error => c(RED),
                TaskStatus::Meta => c(PURPLE_LIGHT),
                TaskStatus::Active => c(ACCENT),
            }
        };
        let badge_text = match status {
            TaskStatus::Done => "已完成",
            TaskStatus::Paused => {
                if t.is_queued() {
                    "排队中"
                } else {
                    "已暂停"
                }
            }
            TaskStatus::Error => "失败",
            TaskStatus::Meta => {
                if is_http {
                    "解析中"
                } else {
                    "连接中"
                }
            }
            TaskStatus::Active => {
                if is_http {
                    "直链下载"
                } else {
                    "下载中"
                }
            }
        };
        let (bar_from, bar_to) = if is_http {
            (c(CYAN), c(0x0ea5e9))
        } else {
            match status {
                TaskStatus::Done => (c(GREEN), c(0x10b981)),
                TaskStatus::Paused => (c(AMBER), c(0xd97706)),
                _ => (c(ACCENT), c(ACCENT_2)),
            }
        };

        let size_text = if t.length > 0.0 {
            format!(
                "{} / {}",
                fmt_bytes(t.downloaded.min(t.length)),
                fmt_bytes(t.length)
            )
        } else {
            "大小未知".to_string()
        };
        let speed_text = match status {
            TaskStatus::Done => {
                if t.uploaded > 0.0 {
                    format!("已上传 {}", fmt_bytes(t.uploaded))
                } else if is_http {
                    "已保存到下载目录".to_string()
                } else {
                    "持续做种中".to_string()
                }
            }
            TaskStatus::Paused => {
                if t.is_queued() {
                    "排队等待中".to_string()
                } else {
                    "已暂停".to_string()
                }
            }
            TaskStatus::Error => format!(
                "失败：{}",
                t.error
                    .clone()
                    .filter(|e| !e.is_empty())
                    .unwrap_or_else(|| "未知错误".to_string())
            ),
            _ => format!(
                "{}  ↓   {}  ↑",
                fmt_speed(t.download_speed),
                fmt_speed(t.upload_speed)
            ),
        };
        let speed_color = if status == TaskStatus::Done {
            c(MUTED)
        } else if is_http {
            c(CYAN)
        } else {
            c(ACCENT)
        };
        let peers_text = if is_http {
            let mut s = format!("{} 线程", t.num_peers);
            if t.length > 0.0 {
                s.push_str(&format!(" · {}", fmt_bytes(t.length)));
            }
            s
        } else {
            let mut s = format!("{} 个连接", t.num_peers);
            if t.files > 0 {
                s.push_str(&format!(" · {} 个文件", t.files));
            }
            s
        };
        let eta_text = if matches!(status, TaskStatus::Paused | TaskStatus::Error) {
            String::new()
        } else {
            fmt_eta(t.time_remaining)
        };

        let name_hash = hash.clone();
        let name_el = div()
            .id(SharedString::from(format!("name-{hash}")))
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if status == TaskStatus::Error {
                c(0xfca5a5)
            } else {
                c(TEXT)
            })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.copy_link(name_hash.clone(), cx)))
            .child(t.display_name());

        let mut main = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mb(px(7.))
                    .child(name_el)
                    .child(
                        div()
                            .flex_none()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(badge_color)
                            .bg(badge_color.opacity(0.16))
                            .child(badge_text),
                    ),
            )
            .child(
                div()
                    .h(px(5.))
                    .w_full()
                    .rounded_full()
                    .bg(a(0xffffff, 0.08))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative(frac))
                            .bg(linear_gradient(
                                90.,
                                linear_color_stop(bar_from, 0.0),
                                linear_color_stop(bar_to, 1.0),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .mt(px(6.))
                    .text_size(px(11.5))
                    .text_color(c(MUTED))
                    .overflow_hidden()
                    .child(size_text)
                    .child(div().text_color(speed_color).child(speed_text))
                    .child(peers_text)
                    .child(eta_text),
            );

        let hint = hint_for(t, now_ms());
        if !hint.is_empty() {
            main = main.child(
                div()
                    .mt(px(7.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .text_size(px(11.5))
                    .line_height(px(17.5))
                    .text_color(c(0xf6d9a0))
                    .bg(a(AMBER, 0.09))
                    .border_1()
                    .border_color(a(AMBER, 0.24))
                    .child(hint),
            );
        }

        let mut actions = div().flex().flex_none().items_center().gap(px(4.));
        if t.has_files() {
            let h = hash.clone();
            actions = actions.child(icon_button(
                SharedString::from(format!("play-{hash}")),
                Icon::Play,
                cx.listener(move |this, _, _, cx| this.on_play(h.clone(), cx)),
            ));
        }
        {
            let h = hash.clone();
            let paused = t.paused;
            actions = actions.child(icon_button(
                SharedString::from(format!("toggle-{hash}")),
                if paused { Icon::Play } else { Icon::Pause },
                cx.listener(move |this, _, _, cx| this.on_toggle(h.clone(), paused, cx)),
            ));
        }
        if !is_http && t.has_files() && t.file_details.len() > 1 {
            let h = hash.clone();
            actions = actions.child(icon_button(
                SharedString::from(format!("files-{hash}")),
                Icon::Files,
                cx.listener(move |this, _, _, cx| {
                    this.open_files_modal(h.clone(), FilesMode::Select, cx)
                }),
            ));
        }
        {
            let h = hash.clone();
            actions = actions.child(icon_button(
                SharedString::from(format!("folder-{hash}")),
                Icon::Folder,
                cx.listener(move |this, _, _, cx| this.open_folder(h.clone(), cx)),
            ));
        }
        {
            let h = hash.clone();
            actions = actions.child(
                div()
                    .id(SharedString::from(format!("more-{hash}")))
                    .w(px(30.))
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(a(0xffffff, 0.09)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.open_menu(h.clone(), ev, window, cx)
                        }),
                    )
                    .child(icon(Icon::More, 15.0, c(MUTED))),
            );
        }

        let mut row = div()
            .flex()
            .items_center()
            .gap(px(13.))
            .px(px(15.))
            .py(px(13.))
            .mb(px(9.))
            .rounded(px(14.))
            .border_1()
            .border_color(border_color)
            .bg(linear_gradient(
                160.,
                linear_color_stop(a(PANEL_2, 0.92), 0.0),
                linear_color_stop(a(PANEL, 0.72), 1.0),
            ))
            .child(ring(frac, ring_color, format!("{pct}%")))
            .child(main)
            .child(actions);
        if status == TaskStatus::Paused {
            row = row.opacity(0.72);
        }
        row
    }

    // ------------------------------------------------------------ 渲染：状态栏

    fn render_statusbar(&self) -> Div {
        let active = self
            .state
            .torrents
            .iter()
            .filter(|t| t.is_active())
            .count();
        let left = if active > 0 {
            format!("{active} 个任务下载中")
        } else {
            "空闲".to_string()
        };
        let mut right = format!(
            "{} ↓ · {} ↑",
            fmt_speed(self.state.stats.download_speed),
            fmt_speed(self.state.stats.upload_speed)
        );
        if !self.disk_text.is_empty() {
            right.push_str(&format!(" · {}", self.disk_text));
        }
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .py(px(8.))
            .text_size(px(11.5))
            .text_color(c(MUTED))
            .border_t_1()
            .border_color(c(LINE))
            .bg(a(PANEL, 0.6))
            .child(left)
            .child(div().flex_1())
            .child(right)
    }

    // ------------------------------------------------------------ 渲染：浮层

    fn render_toasts(&self, vp: &gpui::Size<Pixels>, now: f64) -> gpui::AnyElement {
        let items: Vec<&Toast> = self
            .toasts
            .iter()
            .filter(|t| t.expires_at > now)
            .collect();
        if items.is_empty() {
            return div().into_any_element();
        }
        let col = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.))
            .children(items.into_iter().map(|t| {
                let border = match t.kind {
                    ToastKind::Info => c(MENU_LINE),
                    ToastKind::Success => a(GREEN, 0.5),
                    ToastKind::Warn => a(AMBER, 0.5),
                    ToastKind::Error => a(RED, 0.5),
                };
                div()
                    .min_w(px(220.))
                    .max_w(px(340.))
                    .px(px(13.))
                    .py(px(10.))
                    .rounded(px(11.))
                    .bg(c(MENU_BG))
                    .border_1()
                    .border_color(border)
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(16.), a(0x000000, 0.5)).blur_radius(px(38.))
                    ])
                    .text_size(px(12.5))
                    .text_color(c(TEXT))
                    .child(t.text.clone())
            }));
        deferred(
            anchored()
                .anchor(Anchor::BottomRight)
                .position(point(
                    vp.width - px(16.),
                    vp.height - px(16.),
                ))
                .child(col),
        )
        .priority(80)
        .into_any_element()
    }

    fn render_menu(&self, menu: &MenuState, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let vp = window.viewport_size();
        let x = menu
            .x
            .max(px(8.))
            .min((vp.width - px(196.)).max(px(8.)));
        let y = menu
            .y
            .max(px(8.))
            .min((vp.height - px(190.)).max(px(8.)));
        let h_copy = menu.hash.clone();
        let h_reveal = menu.hash.clone();
        let h_remove = menu.hash.clone();
        let h_remove_files = menu.hash.clone();

        let inner = div()
            .flex()
            .flex_col()
            .w(px(188.))
            .p(px(5.))
            .rounded(px(11.))
            .bg(c(MENU_BG))
            .border_1()
            .border_color(c(MENU_LINE))
            .shadow(vec![
                BoxShadow::new(px(0.), px(18.), a(0x000000, 0.55)).blur_radius(px(44.))
            ])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.menu.take().is_some() {
                    cx.notify();
                }
            }))
            .child(menu_item(
                "复制下载链接",
                false,
                cx.listener(move |this, _, _, cx| this.menu_copy(h_copy.clone(), cx)),
            ))
            .child(menu_item(
                reveal_label(),
                false,
                cx.listener(move |this, _, _, cx| this.menu_reveal(h_reveal.clone(), cx)),
            ))
            .child(menu_item(
                "移除任务（保留文件）",
                true,
                cx.listener(move |this, _, _, cx| {
                    this.menu_remove(h_remove.clone(), false, cx)
                }),
            ))
            .child(menu_item(
                "移除任务并删除文件",
                true,
                cx.listener(move |this, _, _, cx| {
                    this.menu_remove(h_remove_files.clone(), true, cx)
                }),
            ));

        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .position(point(x, y))
                .child(inner),
        )
        .priority(60)
        .into_any_element()
    }

    fn render_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if matches!(self.modal, Modal::None) {
            return None;
        }
        let vp = window.viewport_size();
        let content = match &self.modal {
            Modal::None => return None,
            Modal::Speed => self.render_speed_modal(cx),
            Modal::Files(st) => self.render_files_modal(st, cx),
            Modal::Chart => self.render_chart_modal(cx),
        };
        let overlay = div()
            .w(vp.width)
            .h(vp.height)
            .flex()
            .items_center()
            .justify_center()
            .bg(a(0x05080e, 0.62))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| this.on_mask_click(cx)),
            )
            .child(content);
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(point(px(0.), px(0.)))
                    .child(overlay),
            )
            .priority(100)
            .into_any_element(),
        )
    }

    fn modal_box(wide: bool) -> Div {
        div()
            .flex()
            .flex_col()
            .p(px(20.))
            .rounded(px(16.))
            .w(px(if wide { 560. } else { 420. }))
            .max_h(px(560.))
            .bg(c(MODAL_BG))
            .border_1()
            .border_color(c(MENU_LINE))
            .shadow(vec![
                BoxShadow::new(px(0.), px(24.), a(0x000000, 0.6)).blur_radius(px(64.))
            ])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    fn render_speed_modal(&self, cx: &mut Context<Self>) -> Div {
        let row = |label: &'static str, input: Entity<TextInput>| -> Div {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .mb(px(12.))
                .child(
                    div()
                        .w(px(72.))
                        .flex_none()
                        .text_color(c(MUTED))
                        .text_size(px(12.5))
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(36.))
                        .flex()
                        .items_center()
                        .px(px(11.))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(c(LINE))
                        .bg(a(0x0a0d14, 0.75))
                        .overflow_hidden()
                        .child(input),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(c(MUTED))
                        .text_size(px(12.))
                        .child("KB/s"),
                )
        };

        Self::modal_box(false)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb(px(16.))
                    .child("限速设置"),
            )
            .child(row("下载限速", self.limit_down.clone()))
            .child(row("上传限速", self.limit_up.clone()))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(c(MUTED))
                    .mt(px(4.))
                    .mb(px(14.))
                    .line_height(px(17.))
                    .child("留空或填 0 表示不限速。限速只影响 OmniDown 自身流量。"),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(9.))
                    .mt_auto()
                    .pt(px(14.))
                    .child(ghost_button(
                        "取消",
                        34.,
                        cx.listener(|this, _, _, cx| this.close_modals(cx)),
                    ))
                    .child(primary_button(
                        "保存",
                        34.,
                        cx.listener(|this, _, _, cx| this.save_limits(cx)),
                    )),
            )
    }

    fn render_files_modal(&self, st: &FilesModalState, cx: &mut Context<Self>) -> Div {
        let task = self.find_task(&st.hash);
        let title = task
            .map(|t| t.display_name())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "文件列表".to_string());
        let details: Vec<FileDetail> = task.map(|t| t.file_details.clone()).unwrap_or_default();

        let list = div()
            .id("files-list")
            .flex_1()
            .min_h(px(0.))
            .max_h(px(380.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .mx(px(-6.))
            .px(px(6.))
            .children(details.into_iter().map(|f| {
                let idx = f.index;
                let selected = st.selections.get(&idx).copied().unwrap_or(f.selected);
                let picked = st.picked == Some(idx);
                let is_play = st.mode == FilesMode::Play;
                let mut row = div()
                    .id(("file-row", idx))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(9.))
                    .rounded(px(9.))
                    .border_1()
                    .cursor_pointer()
                    .when(selected, |d| d.border_color(a(0xffffff, 0.0)))
                    .when(!selected, |d| d.opacity(0.45).border_color(a(0xffffff, 0.0)))
                    .when(picked, |d| d.bg(a(ACCENT, 0.16)).border_color(a(ACCENT, 0.45)))
                    .when(!picked, |d| {
                        d.hover(|s| s.bg(a(0xffffff, 0.05)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.on_file_row_click(idx, cx)));

                let checkbox = div()
                    .id(("file-check", idx))
                    .flex_none()
                    .w(px(15.))
                    .h(px(15.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(if selected { c(ACCENT) } else { a(0xffffff, 0.35) })
                    .bg(if selected { c(ACCENT) } else { a(0xffffff, 0.0) })
                    .text_color(gpui::white())
                    .text_size(px(10.))
                    .when(selected, |d| d.child("✓"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_file(idx, cx);
                    }));

                row = row
                    .child(checkbox)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(c(TEXT))
                            .when(is_play, |d| d.cursor_pointer())
                            .child(f.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(52.))
                            .text_right()
                            .text_size(px(11.))
                            .text_color(c(ACCENT))
                            .child(format!("{}%", (f.progress.max(0.0) * 100.0).round() as i32)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .text_color(c(MUTED))
                            .child(fmt_bytes(f.size)),
                    );
                row
            }));

        let save_label = if st.mode == FilesMode::Play {
            "播放选中文件"
        } else {
            "应用"
        };

        Self::modal_box(true)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb(px(16.))
                    .truncate()
                    .child(title),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(9.))
                    .mt_auto()
                    .pt(px(14.))
                    .child(ghost_button(
                        "取消",
                        34.,
                        cx.listener(|this, _, _, cx| this.close_modals(cx)),
                    ))
                    .child(primary_button(
                        save_label,
                        34.,
                        cx.listener(|this, _, _, cx| this.save_files(cx)),
                    )),
            )
    }

    fn render_chart_modal(&self, cx: &mut Context<Self>) -> Div {
        let tabs = div()
            .flex()
            .gap(px(6.))
            .mb(px(12.))
            .children(self.chart_windows.iter().map(|w| {
                let key = w.key.clone();
                let active = w.key == self.chart_key;
                let mut b = div()
                    .id(SharedString::from(format!("chart-tab-{key}")))
                    .px(px(14.))
                    .py(px(5.))
                    .rounded(px(8.))
                    .border_1()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .text_color(if active { c(TEXT) } else { c(MUTED) })
                    .border_color(if active { a(ACCENT, 0.6) } else { c(LINE) })
                    .bg(if active {
                        a(ACCENT, 0.12)
                    } else {
                        a(0xffffff, 0.0)
                    })
                    .hover(|s| s.border_color(a(ACCENT, 0.55)).text_color(c(TEXT)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_chart_window(key.clone(), cx)
                    }))
                    .child(w.label.clone());
                if active {
                    b = b.text_color(c(TEXT));
                }
                b
            }));

        let points = self.chart_points.clone();
        let now_text = match points.last() {
            Some(p) => format!("当前 ↓ {} · ↑ {}", fmt_speed(p.down), fmt_speed(p.up)),
            None => String::new(),
        };

        let chart = div()
            .w_full()
            .h(px(210.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(LINE))
            .bg(a(0x0a0d14, 0.7))
            .overflow_hidden()
            .child(
                canvas(
                    move |_, _, _| {},
                    move |bounds, _, window, cx| paint_chart(bounds, &points, window, cx),
                )
                .size_full(),
            );

        let legend = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .mt(px(10.))
            .text_size(px(12.))
            .text_color(c(MUTED))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(14.)).h(px(3.)).rounded(px(2.)).bg(c(ACCENT)))
                    .child("下载"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(14.)).h(px(3.)).rounded(px(2.)).bg(c(GREEN)))
                    .child("上传"),
            )
            .child(div().flex_1())
            .child(div().child(now_text));

        Self::modal_box(true)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb(px(16.))
                    .child("速度图表"),
            )
            .child(tabs)
            .child(chart)
            .child(legend)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(9.))
                    .mt_auto()
                    .pt(px(14.))
                    .child(primary_button(
                        "关闭",
                        34.,
                        cx.listener(|this, _, _, cx| this.close_modals(cx)),
                    )),
            )
    }
}

impl Render for OmniDownView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let vp = window.viewport_size();

        let mut root = div()
            .id("omnidown-root")
            .key_context("OmniDown")
            .track_focus(&self.root_focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(linear_gradient(
                160.,
                linear_color_stop(c(0x121a2b), 0.0),
                linear_color_stop(c(BG), 0.62),
            ))
            .text_color(c(TEXT))
            .text_size(px(13.5))
            .overflow_hidden()
            .on_action(cx.listener(Self::on_escape))
            .on_action(cx.listener(Self::on_paste_link))
            .on_drop::<ExternalPaths>(cx.listener(Self::on_drop_paths))
            .child(self.render_titlebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .flex()
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(self.render_addbar(window, cx))
                            .child(self.render_list(cx)),
                    ),
            )
            .child(self.render_statusbar());

        if !self.toasts.is_empty() {
            root = root.child(self.render_toasts(&vp, now));
        }
        if let Some(menu) = self.menu.clone() {
            root = root.child(self.render_menu(&menu, window, cx));
        }
        if let Some(modal) = self.render_modal(window, cx) {
            root = root.child(modal);
        }
        root
    }
}

// ---------------------------------------------------------------- 组件小工具

fn icon_button(
    id: SharedString,
    kind: Icon,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w(px(30.))
        .h(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|s| s.bg(a(0xffffff, 0.09)))
        .on_click(handler)
        .child(icon(kind, 15.0, c(MUTED)))
}

fn primary_button(
    label: &'static str,
    height: f32,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(SharedString::from(format!("primary-{label}")))
        .h(px(height))
        .flex_none()
        .px(px(if height >= 38. { 16. } else { 18. }))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(11.))
        .text_size(px(if height >= 38. { 13.5 } else { 12.5 }))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(gpui::white())
        .cursor_pointer()
        .bg(linear_gradient(
            135.,
            linear_color_stop(c(ACCENT), 0.0),
            linear_color_stop(c(ACCENT_2), 1.0),
        ))
        .hover(|s| {
            s.bg(linear_gradient(
                135.,
                linear_color_stop(c(0x66b8ff), 0.0),
                linear_color_stop(c(0x9d74ff), 1.0),
            ))
        })
        .on_click(handler)
        .child(label)
}

fn ghost_button(
    label: &'static str,
    height: f32,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(SharedString::from(format!("ghost-{label}")))
        .h(px(height))
        .flex_none()
        .px(px(if height >= 38. { 16. } else { 18. }))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(11.))
        .border_1()
        .border_color(c(LINE))
        .bg(a(0xffffff, 0.05))
        .text_size(px(if height >= 38. { 13.5 } else { 12.5 }))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(TEXT))
        .cursor_pointer()
        .hover(|s| s.border_color(a(ACCENT, 0.55)).bg(a(ACCENT, 0.1)))
        .on_click(handler)
        .child(label)
}

fn menu_item(
    label: &'static str,
    danger: bool,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    let mut item = div()
        .id(SharedString::from(format!("menu-{label}")))
        .w_full()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(8.))
        .text_size(px(12.5))
        .text_color(if danger { c(RED) } else { c(TEXT) })
        .cursor_pointer()
        .on_click(handler);
    if danger {
        item = item.hover(|s| s.bg(a(RED, 0.14)));
    } else {
        item = item.hover(|s| s.bg(a(0xffffff, 0.08)));
    }
    item.child(label)
}

fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "在访达中显示"
    } else if cfg!(target_os = "windows") {
        "在资源管理器中显示"
    } else {
        "在文件管理器中显示"
    }
}

// ---------------------------------------------------------------- 绘制：进度环

fn ring(frac: f32, color: Hsla, text: String) -> Div {
    let frac = frac.clamp(0.0, 1.0);
    div()
        .relative()
        .flex_none()
        .w(px(42.))
        .h(px(42.))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let s = bounds.size.width.min(bounds.size.height);
                    let center = bounds.center();
                    let r = s * (15.5 / 36.0);
                    let top = point(center.x, center.y - r);
                    let bottom = point(center.x, center.y + r);
                    let w = px(3.);

                    // 轨道圆
                    let mut bg = PathBuilder::stroke(w);
                    bg.move_to(top);
                    bg.arc_to(point(r, r), px(0.), false, true, bottom);
                    bg.arc_to(point(r, r), px(0.), false, true, top);
                    if let Ok(p) = bg.build() {
                        window.paint_path(p, a(0xffffff, 0.09));
                    }

                    let build_fg = |start_angle: f32, sweep: f32, full: bool| -> Option<gpui::Path> {
                        let rf = r.as_f32();
                        let sp = point(
                            center.x + px(rf * start_angle.cos()),
                            center.y + px(rf * start_angle.sin()),
                        );
                        let mut fg = PathBuilder::stroke(w).with_style(stroke_style(w));
                        fg.move_to(sp);
                        if full {
                            let mid = start_angle + std::f32::consts::PI;
                            let mp = point(
                                center.x + px(rf * mid.cos()),
                                center.y + px(rf * mid.sin()),
                            );
                            fg.arc_to(point(r, r), px(0.), false, true, mp);
                            fg.arc_to(point(r, r), px(0.), false, true, sp);
                        } else {
                            let end_angle = start_angle + sweep;
                            let ep = point(
                                center.x + px(rf * end_angle.cos()),
                                center.y + px(rf * end_angle.sin()),
                            );
                            fg.arc_to(
                                point(r, r),
                                px(0.),
                                sweep > std::f32::consts::PI,
                                true,
                                ep,
                            );
                        }
                        fg.build().ok()
                    };

                    let start = -std::f32::consts::FRAC_PI_2;
                    if frac >= 0.999 {
                        if let Some(p) = build_fg(start, 0.0, true) {
                            window.paint_path(p, color);
                        }
                    } else if frac > 0.001 {
                        if let Some(p) =
                            build_fg(start, std::f32::consts::TAU * frac, false)
                        {
                            window.paint_path(p, color);
                        }
                    }
                },
            )
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text),
        )
}

// ---------------------------------------------------------------- 绘制：速度图表

fn paint_canvas_text(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    origin: Point<Pixels>,
    size: Pixels,
    color: Hsla,
    align: TextAlign,
    align_width: Option<Pixels>,
) {
    if text.is_empty() {
        return;
    }
    let font = window.text_style().font();
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        SharedString::from(text.to_string()),
        size,
        &[run],
        None,
    );
    let line_height = size * 1.3;
    let _ = line.paint(origin, line_height, align, align_width, window, cx);
}

fn paint_chart(
    bounds: Bounds<Pixels>,
    points: &[SpeedPoint],
    window: &mut Window,
    cx: &mut App,
) {
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let pad_l = 64.0f32;
    let pad_r = 12.0f32;
    let pad_t = 12.0f32;
    let pad_b = 24.0f32;

    let max_point = points
        .iter()
        .map(|p| p.down.max(p.up))
        .fold(0.0f64, f64::max);
    let max_v = (1024.0f64 * 100.0).max(max_point) * 1.15;

    for i in 0..=4 {
        let y = pad_t + (h - pad_t - pad_b) * (i as f32 / 4.0);
        let mut b = PathBuilder::stroke(px(1.));
        b.move_to(point(px(ox + pad_l), px(oy + y)));
        b.line_to(point(px(ox + w - pad_r), px(oy + y)));
        if let Ok(p) = b.build() {
            window.paint_path(p, a(0xffffff, 0.07));
        }
        let label = format!(
            "{}/s",
            fmt_bytes(max_v * (1.0 - i as f64 / 4.0))
        );
        paint_canvas_text(
            window,
            cx,
            &label,
            point(px(ox + 6.), px(oy + y - 6.)),
            px(11.),
            c(DIM),
            TextAlign::Left,
            None,
        );
    }

    if points.len() < 2 {
        paint_canvas_text(
            window,
            cx,
            "正在积累数据…（保持窗口打开）",
            point(px(ox), px(oy + h / 2.0 - 9.0)),
            px(13.),
            c(DIM),
            TextAlign::Center,
            Some(px(w)),
        );
        return;
    }

    let t0 = points[0].t;
    let t1 = points[points.len() - 1].t;
    let span = if (t1 - t0).abs() < 1e-9 { 1.0 } else { t1 - t0 };
    let x_of = |t: f64| -> f32 { pad_l + ((t - t0) / span) as f32 * (w - pad_l - pad_r) };
    let y_of = |v: f64| -> f32 { pad_t + (1.0 - v / max_v) as f32 * (h - pad_t - pad_b) };
    let base_y = h - pad_b;

    for is_up in [false, true] {
        let color = if is_up { c(GREEN) } else { c(ACCENT) };
        let val = |p: &SpeedPoint| if is_up { p.up } else { p.down };

        // 曲线下方半透明填充
        let mut fb = PathBuilder::fill();
        let first = &points[0];
        let last = &points[points.len() - 1];
        fb.move_to(point(px(ox + x_of(first.t)), px(oy + base_y)));
        for p in points {
            fb.line_to(point(px(ox + x_of(p.t)), px(oy + y_of(val(p)))));
        }
        fb.line_to(point(px(ox + x_of(last.t)), px(oy + base_y)));
        fb.close();
        if let Ok(path) = fb.build() {
            window.paint_path(path, color.opacity(0.12));
        }

        // 折线
        let lw = px(1.8);
        let mut lb = PathBuilder::stroke(lw).with_style(stroke_style(lw));
        for (i, p) in points.iter().enumerate() {
            let pt = point(px(ox + x_of(p.t)), px(oy + y_of(val(p))));
            if i == 0 {
                lb.move_to(pt);
            } else {
                lb.line_to(pt);
            }
        }
        if let Ok(path) = lb.build() {
            window.paint_path(path, color);
        }
    }
}

// ---------------------------------------------------------------- 纯函数

fn hint_for(t: &Task, now: f64) -> String {
    let status = t.status();
    let waited = if t.added_at > 0.0 {
        now - t.added_at
    } else {
        0.0
    };
    if status == TaskStatus::Error {
        format!(
            "❌ {}。点击 ▶ 按钮可重试（已下载的部分会保留）。",
            t.error
                .clone()
                .filter(|e| !e.is_empty())
                .unwrap_or_else(|| "下载失败".to_string())
        )
    } else if t.is_http() && t.status.as_deref() == Some("probing") && waited > 20000.0 {
        format!(
            "⚠️ 服务器响应缓慢（已等待 {}）。可能是链接失效或服务器限流，可稍后暂停再继续重试。",
            fmt_waited(waited)
        )
    } else if status == TaskStatus::Meta && waited > 90000.0 {
        format!(
            "⚠️ 已等待 {} 仍找不到分享者。该资源可能已无人在做种（死种），或做种者都处于 NAT 后无法连接。建议换个种源，或稍后再试。",
            fmt_waited(waited)
        )
    } else if status == TaskStatus::Meta && waited > 25000.0 {
        format!(
            "正在寻找分享者…（已等 {}）。如果长时间不动，多半是资源本身没有可用做种者。",
            fmt_waited(waited)
        )
    } else if status == TaskStatus::Active
        && t.num_peers > 0
        && t.download_speed < 20.0 * 1024.0
        && t.progress < 1.0
        && waited > 60000.0
    {
        format!(
            "⚡ 已连上 {} 个分享者，但总速度只有 {}。说明分享者上传带宽有限（BT 速度由对方决定，不是你的网速问题）。此文件 {}，按此速度需要很久。",
            t.num_peers,
            fmt_speed(t.download_speed),
            fmt_bytes(t.length)
        )
    } else if status == TaskStatus::Active && t.num_peers == 0 && waited > 60000.0 {
        "⚠️ 曾连上分享者但又全部断开（当前 0 连接）。可能对方已下线，请稍等或换个种源。".to_string()
    } else {
        String::new()
    }
}

/// 与 renderer.js `looksLikeLink` 一致：磁力 / 40 位 info hash / HTTP(S) 直链
fn looks_like_link(text: &str) -> bool {
    let first = text
        .trim()
        .split(|ch: char| ch.is_whitespace() || ch == ',' || ch == '，')
        .next()
        .unwrap_or("");
    if first.is_empty() {
        return false;
    }
    let lower = first.to_ascii_lowercase();
    if lower.starts_with("magnet:?") {
        return true;
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let prefix_len = if lower.starts_with("https://") { 8 } else { 7 };
        if first.len() > prefix_len && !first.chars().any(|ch| ch.is_whitespace()) {
            return true;
        }
    }
    first.len() == 40 && first.chars().all(|ch| ch.is_ascii_hexdigit())
}

/// JS `parseFloat` 的简化版：取字符串开头的数字（支持符号与小数点）
fn parse_float_prefix(s: &str) -> f64 {
    let t = s.trim();
    let mut end = 0usize;
    let mut seen_digit = false;
    let mut seen_dot = false;
    for (i, ch) in t.char_indices() {
        match ch {
            '+' | '-' if i == 0 => end = i + 1,
            '0'..='9' => {
                seen_digit = true;
                end = i + ch.len_utf8();
            }
            '.' if !seen_dot => {
                seen_dot = true;
                end = i + 1;
            }
            _ => break,
        }
    }
    if !seen_digit {
        return 0.0;
    }
    t[..end].parse::<f64>().unwrap_or(0.0)
}
