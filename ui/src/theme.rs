//! 配色与文本格式化工具，与 Electron 版 `styles.css` / `renderer.js` 保持一致。

use gpui::{Hsla, rgb};

pub const BG: u32 = 0x0a0d14;
pub const PANEL: u32 = 0x111725;
pub const PANEL_2: u32 = 0x161d2e;
pub const LINE: u32 = 0x1f2940;
pub const TEXT: u32 = 0xe7eefb;
pub const MUTED: u32 = 0x8593ab;
pub const DIM: u32 = 0x5d6a80;
pub const ACCENT: u32 = 0x4aa8ff;
pub const ACCENT_2: u32 = 0x8b5cf6;
pub const GREEN: u32 = 0x34d399;
pub const AMBER: u32 = 0xfbbf24;
pub const RED: u32 = 0xf87171;
pub const CYAN: u32 = 0x22d3ee;
pub const PURPLE_LIGHT: u32 = 0xa78bfa;
pub const MENU_BG: u32 = 0x1a2234;
pub const MENU_LINE: u32 = 0x2b3752;
pub const MODAL_BG: u32 = 0x141b2b;

/// 十六进制 RGB 转 Hsla
pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// 与 renderer.js `fmtBytes` 一致：`0 B` / `1.50 MB` / `389 GB`
pub fn fmt_bytes(n: f64) -> String {
    if !n.is_finite() || n <= 0.0 {
        return "0 B".to_string();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n;
    let mut i = 0usize;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let num = if v >= 100.0 || i == 0 {
        format!("{:.0}", v)
    } else if v >= 10.0 {
        format!("{:.1}", v)
    } else {
        format!("{:.2}", v)
    };
    format!("{num} {}", units[i])
}

pub fn fmt_speed(n: f64) -> String {
    if n > 0.0 && n.is_finite() {
        format!("{}/s", fmt_bytes(n))
    } else {
        "—".to_string()
    }
}

/// 剩余时间（秒）。`None` 表示未知（JSON 里的 Infinity 序列化为 null）。
pub fn fmt_eta(sec: Option<f64>) -> String {
    let Some(sec) = sec else {
        return "剩余 —".to_string();
    };
    if sec == 0.0 {
        return "已完成".to_string();
    }
    if !sec.is_finite() || sec < 0.0 {
        return "剩余 —".to_string();
    }
    let sec = sec.floor();
    let d = (sec / 86400.0).floor();
    let h = ((sec % 86400.0) / 3600.0).floor();
    let m = ((sec % 3600.0) / 60.0).floor();
    let s = (sec % 60.0).floor();
    if d > 0.0 {
        format!("剩余 {:.0}天{:.0}小时", d, h)
    } else if h > 0.0 {
        format!("剩余 {:.0}小时{:.0}分", h, m)
    } else if m > 0.0 {
        format!("剩余 {:.0}分{:.0}秒", m, s)
    } else if s > 0.0 {
        format!("剩余 {:.0}秒", s)
    } else {
        "即将完成".to_string()
    }
}

/// 已等待时长（毫秒）
pub fn fmt_waited(ms: f64) -> String {
    let m = (ms / 60000.0).floor();
    if m < 1.0 {
        "不到 1 分钟".to_string()
    } else if m < 60.0 {
        format!("{:.0} 分钟", m)
    } else {
        format!("{:.0} 小时 {:.0} 分", (m / 60.0).floor(), m % 60.0)
    }
}

/// 当前时间（Unix 毫秒），用于计算「已等待时长」
pub fn now_ms() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}
