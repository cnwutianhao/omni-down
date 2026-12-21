/**
 * OmniDown 无界面后端（供 GPUI 前端通过 stdio 以 JSON Lines 协议驱动）。
 *
 * 协议：
 * - 输入（stdin，每行一个 JSON）：{"id": 1, "method": "add-magnet", "params": ["magnet:?xt=..."]}
 * - 响应（stdout）：{"id": 1, "ok": true, "result": ...} 或 {"id": 1, "ok": false, "error": "..."}
 * - 事件（stdout）：{"event": "state", "payload": <mergedState>}
 *                   {"event": "notice", "payload": {"type": "...", "text": "..."}}
 *                   {"event": "ready", "payload": <mergedState>}
 *
 * stdout 只允许输出协议消息；所有日志统一写到 stderr。
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { TorrentEngine } from './torrent-engine.js';
import { HttpEngine } from './http-engine.js';
import { DiskSpaceMonitor } from './disk-monitor.js';
import { SpeedHistory } from './speed-history.js';

// 引擎/依赖里的 console 输出会污染 stdout 协议，统一改道 stderr
for (const k of ['log', 'info', 'warn', 'error', 'debug']) {
  console[k] = (...args) => process.stderr.write(args.map(String).join(' ') + '\n');
}

// ---------------------------------------------------------------- 路径

function appDataDir() {
  if (process.platform === 'darwin') {
    return path.join(os.homedir(), 'Library', 'Application Support');
  }
  if (process.platform === 'win32') {
    return process.env.APPDATA || path.join(os.homedir(), 'AppData', 'Roaming');
  }
  return process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config');
}

function defaultDownloadsDir() {
  return path.join(os.homedir(), 'Downloads');
}

const userData = process.env.OMNIDOWN_USER_DATA || path.join(appDataDir(), 'OmniDown');
const settingsFile = path.join(userData, 'settings.json');

let settings = {};
let engine = null;
let httpEngine = null;
let diskMonitor = null;
let speedHistory = null;
let speedTimer = null;
let shuttingDown = false;

// ---------------------------------------------------------------- 输出

function send(obj) {
  process.stdout.write(JSON.stringify(obj) + '\n');
}

function notify(payload) {
  send({ event: 'notice', payload });
}

/** 聚合两个引擎的状态，BT 任务在前、HTTP 任务在后 */
function mergedState() {
  const bt = engine ? engine.serializeAll() : [];
  const http = httpEngine ? httpEngine.serializeAll() : [];
  const btStats = engine
    ? engine.stats()
    : { downloadSpeed: 0, uploadSpeed: 0, count: 0, active: 0, done: 0, limits: { down: -1, up: -1 } };
  const httpStats = httpEngine ? httpEngine.stats() : { downloadSpeed: 0, count: 0, active: 0, done: 0 };
  return {
    downloadDir: engine ? engine.downloadDir : settings.downloadDir,
    torrents: [...bt, ...http],
    stats: {
      downloadSpeed: btStats.downloadSpeed + httpStats.downloadSpeed,
      uploadSpeed: btStats.uploadSpeed,
      count: btStats.count + httpStats.count,
      active: btStats.active + httpStats.active,
      done: btStats.done + httpStats.done,
      limits: settings.limits || btStats.limits
    }
  };
}

function forward() {
  send({ event: 'state', payload: mergedState() });
}

function loadSettings() {
  try {
    settings = JSON.parse(fs.readFileSync(settingsFile, 'utf8'));
  } catch {
    settings = {};
  }
  if (!settings.downloadDir) {
    settings.downloadDir = path.join(defaultDownloadsDir(), 'OmniDown');
  }
  return settings;
}

function saveSettings() {
  try {
    fs.writeFileSync(settingsFile, JSON.stringify(settings, null, 2), 'utf8');
  } catch {
    /* ignore */
  }
}

/** 从旧版 TorrentFlow 无缝迁移（一次性） */
function migrateLegacy() {
  const legacyDir = path.join(appDataDir(), 'TorrentFlow');
  if (fs.existsSync(legacyDir) && !fs.existsSync(settingsFile)) {
    try {
      for (const f of ['settings.json', 'torrents.json', 'http-tasks.json']) {
        const src = path.join(legacyDir, f);
        if (fs.existsSync(src)) fs.copyFileSync(src, path.join(userData, f));
      }
      console.error('[OmniDown] 已从 TorrentFlow 迁移用户数据');
    } catch {
      /* 迁移失败按全新安装处理 */
    }
  }
}

// ---------------------------------------------------------------- 方法实现

const methods = {
  'get-state': () => mergedState(),

  'add-magnet': (text) => {
    const raw = String(text ?? '').trim();
    if (!raw) return { ok: false, error: '请输入链接' };

    const parts = raw.split(/[\s,，]+/).filter(Boolean);
    const errors = [];
    let added = 0;

    for (const part of parts) {
      const isMagnet = /^magnet:\?/i.test(part);
      const isHash = /^[a-f0-9]{40}$/i.test(part);
      const isHttp = /^https?:\/\/.+/i.test(part);
      if (!isMagnet && !isHash && !isHttp) {
        errors.push(`无效链接：${part.slice(0, 40)}`);
        continue;
      }
      try {
        if (isHttp) {
          const dup = httpEngine.serializeAll().find((t) => t.url === part);
          if (dup) {
            errors.push(`任务已存在：${dup.name}`);
            continue;
          }
          httpEngine.add(part);
        } else {
          const hash = engine._hashOf(part);
          if (hash && engine._torrentOf(hash)) {
            const existing = engine._torrentOf(hash);
            errors.push(`任务已存在：${existing.name || hash.slice(0, 8)}`);
            continue;
          }
          engine.add(part);
        }
        added += 1;
      } catch (err) {
        errors.push(err.message);
      }
    }

    if (added === 0) return { ok: false, error: errors[0] || '添加失败' };
    return { ok: true, added, error: errors.length ? errors.join('；') : null };
  },

  /** 添加 .torrent 文件（路径由前端文件选择器 / 拖放提供） */
  'add-paths': (paths) => {
    const list = Array.isArray(paths) ? paths : [paths];
    let added = 0;
    const errors = [];
    for (const file of list) {
      const p = String(file || '');
      try {
        const buf = fs.readFileSync(p);
        engine.add(buf);
        added += 1;
      } catch (err) {
        errors.push(`${path.basename(p)}：${err.message}`);
      }
    }
    if (added === 0) return { ok: false, error: errors.join('；') || '添加失败' };
    return { ok: true, added, error: errors.length ? errors.join('；') : null };
  },

  pause: (hash) => {
    const h = String(hash);
    return { ok: httpEngine.tasks.get(h) ? httpEngine.pause(h) : engine.pause(h) };
  },

  resume: (hash) => {
    const h = String(hash);
    return { ok: httpEngine.tasks.get(h) ? httpEngine.resume(h) : engine.resume(h) };
  },

  'set-limits': (down, up) => {
    const d = Number(down);
    const u = Number(up);
    const dn = Number.isFinite(d) ? d : -1;
    const un = Number.isFinite(u) ? u : -1;
    const btOk = engine.setSpeedLimit(dn, un);
    httpEngine.setSpeedLimit(dn);
    settings.limits = { down: dn, up: un };
    saveSettings();
    const kb = (n) => (n < 0 ? '不限' : `${Math.round(n / 1024)} KB/s`);
    notify({
      type: btOk ? 'info' : 'warn',
      text: btOk
        ? `限速已更新：↓ ${kb(dn)} · ↑ ${kb(un)}`
        : `限速已保存，BT 引擎未就绪，将在下次启动时生效`
    });
    return { ok: true };
  },

  'set-file-selection': (hash, selections) => ({
    ok: engine.setFileSelection(String(hash), Array.isArray(selections) ? selections : [])
  }),

  'start-stream': (hash, index) => {
    const res = engine.startStream(String(hash));
    if (!res.ok) return res;
    const url = engine.streamUrl(String(hash), Number(index ?? 0));
    if (!url) return { ok: false, error: '无法生成播放地址' };
    return { ok: true, url };
  },

  'stop-stream': (hash) => {
    engine.stopStream(String(hash));
    return { ok: true };
  },

  /**
   * 返回前端应该用系统默认程序打开的目标：
   * - 本地文件：{ ok, local: true, path }
   * - 未完成 BT 文件：启动流媒体并返回 { ok, url }
   */
  play: (hash, index) => {
    const httpTask = httpEngine.tasks.get(String(hash));
    if (httpTask) {
      if (httpTask.status === 'done' && httpTask.filename) {
        return { ok: true, local: true, path: path.join(httpTask.dir, httpTask.filename) };
      }
      return { ok: false, error: 'HTTP 任务需下载完成后才能打开' };
    }
    const t = engine._torrentOf(String(hash));
    const file = t?.files?.[Number(index ?? 0)];
    if (t && file && t.done) {
      return { ok: true, local: true, path: path.join(t.path, file.path) };
    }
    const res = engine.startStream(String(hash));
    if (!res.ok) return res;
    const url = engine.streamUrl(String(hash), Number(index ?? 0));
    if (!url) return { ok: false, error: '无法生成播放地址' };
    return { ok: true, url };
  },

  remove: async (hash, deleteFiles) => {
    if (httpEngine.tasks.get(String(hash))) {
      await httpEngine.remove(String(hash), !!deleteFiles);
    } else {
      await engine.remove(String(hash), !!deleteFiles);
    }
    return { ok: true };
  },

  /** 返回该任务应打开的目录（由前端调用系统文件管理器打开） */
  'open-folder': (hash) => {
    const dir = httpEngine.tasks.get(String(hash))
      ? httpEngine.folderOf(String(hash))
      : engine.folderOf(String(hash));
    try {
      fs.mkdirSync(dir, { recursive: true });
    } catch {
      /* ignore */
    }
    return { ok: true, dir };
  },

  /** 返回应在文件管理器中定位的文件路径；无具体文件时返回 dir */
  reveal: (hash, index) => {
    const httpTask = httpEngine.tasks.get(String(hash));
    if (httpTask) {
      if (httpTask.filename) {
        return { ok: true, path: path.join(httpTask.dir, httpTask.filename) };
      }
      const dir = httpEngine.folderOf(String(hash));
      try {
        fs.mkdirSync(dir, { recursive: true });
      } catch {
        /* ignore */
      }
      return { ok: true, dir };
    }
    const t = engine._torrentOf(String(hash));
    const file = t?.files?.[Number(index ?? 0)];
    if (file) return { ok: true, path: path.join(t.path, file.path) };
    const dir = engine.folderOf(String(hash));
    try {
      fs.mkdirSync(dir, { recursive: true });
    } catch {
      /* ignore */
    }
    return { ok: true, dir };
  },

  'set-dir': (dir) => {
    const next = String(dir || '').trim();
    if (!next) return { ok: false, error: '目录为空' };
    settings.downloadDir = next;
    saveSettings();
    engine.setDownloadDir(next);
    httpEngine.setDownloadDir(next);
    diskMonitor?.setPaths([next]);
    return { ok: true, dir: next };
  },

  'speed-series': (key) => ({
    ok: true,
    points: speedHistory ? speedHistory.series(String(key || '5m')) : [],
    windows: speedHistory ? speedHistory.windows() : []
  }),

  'disk-info': () => ({
    ok: true,
    ...(diskMonitor ? diskMonitor.summary() : { free: 0, total: 0, level: 'ok', text: '' })
  }),

  'set-share-limits': (opts) => {
    engine.setShareLimits(opts || {});
    settings.shareLimits = { ...engine.shareLimits };
    saveSettings();
    return { ok: true, limits: engine.shareLimits };
  },

  'get-share-limits': () => ({ ok: true, limits: engine.shareLimits }),

  shutdown: async () => {
    await shutdown();
    return { ok: true };
  }
};

// ---------------------------------------------------------------- 请求处理

async function handle(msg) {
  const { id, method, params } = msg || {};
  try {
    if (!Object.hasOwn(methods, method)) {
      throw new Error(`未知方法：${method}`);
    }
    const result = await methods[method](...(Array.isArray(params) ? params : []));
    if (id !== undefined) send({ id, ok: true, result });
  } catch (err) {
    if (id !== undefined) send({ id, ok: false, error: String(err?.message || err) });
  }
}

let chain = Promise.resolve();

function enqueue(msg) {
  chain = chain.then(() => handle(msg)).catch((err) => {
    console.error('[OmniDown] 请求处理异常:', err);
  });
}

// ---------------------------------------------------------------- 启动 / 退出

async function shutdown() {
  if (shuttingDown) return;
  shuttingDown = true;
  if (speedTimer) clearInterval(speedTimer);
  speedTimer = null;
  try {
    diskMonitor?.stop();
  } catch {
    /* ignore */
  }
  await Promise.allSettled([engine?.stop(), httpEngine?.stop()]);
}

async function main() {
  fs.mkdirSync(userData, { recursive: true });
  migrateLegacy();
  loadSettings();

  engine = new TorrentEngine({
    downloadDir: settings.downloadDir,
    stateFile: path.join(userData, 'torrents.json')
  });
  httpEngine = new HttpEngine({
    downloadDir: settings.downloadDir,
    stateFile: path.join(userData, 'http-tasks.json')
  });

  engine.on('update', forward);
  httpEngine.on('update', forward);
  engine.on('notice', notify);
  httpEngine.on('notice', notify);

  try {
    await engine.start();
  } catch (err) {
    notify({ type: 'error', text: `BT 引擎启动失败：${err?.message || err}` });
  }
  try {
    await httpEngine.start();
  } catch (err) {
    notify({ type: 'error', text: `HTTP 引擎启动失败：${err?.message || err}` });
  }

  diskMonitor = new DiskSpaceMonitor([settings.downloadDir]);
  diskMonitor.onChange = (info) => {
    const gb = (n) => (n / 1024 ** 3).toFixed(1);
    if (info.level === 'critical') {
      notify({ type: 'error', text: `磁盘空间严重不足！剩余仅 ${gb(info.free)} GB，下载可能失败` });
    } else if (info.level === 'warn') {
      notify({ type: 'warn', text: `磁盘剩余空间偏低：${gb(info.free)} GB` });
    }
  };
  diskMonitor.start();

  speedHistory = new SpeedHistory();
  speedTimer = setInterval(() => {
    const s = mergedState().stats;
    speedHistory.push(s.downloadSpeed, s.uploadSpeed);
  }, 1000);

  if (settings.limits) {
    engine.setSpeedLimit(settings.limits.down ?? -1, settings.limits.up ?? -1);
    httpEngine.setSpeedLimit(settings.limits.down ?? -1);
  }
  if (settings.shareLimits) {
    engine.setShareLimits(settings.shareLimits);
  }

  send({ event: 'ready', payload: mergedState() });

  const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
  rl.on('line', (line) => {
    const trimmed = line.trim();
    if (!trimmed) return;
    let msg;
    try {
      msg = JSON.parse(trimmed);
    } catch {
      console.error('[OmniDown] 无法解析请求:', trimmed.slice(0, 200));
      return;
    }
    enqueue(msg);
  });
  rl.on('close', () => {
    // 前端退出（stdin 关闭）时保存状态并退出
    enqueue({ id: undefined, method: 'shutdown', params: [] });
    chain.finally(() => process.exit(0));
  });

  process.on('SIGINT', () => {
    shutdown().finally(() => process.exit(0));
  });
  process.on('SIGTERM', () => {
    shutdown().finally(() => process.exit(0));
  });
}

main().catch((err) => {
  console.error('[OmniDown] 后端启动失败:', err);
  process.exit(1);
});
