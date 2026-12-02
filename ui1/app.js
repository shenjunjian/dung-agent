/* ═══════════════════════════════════════════════════════════
   duang-agent ui1 原型 · 交互逻辑
   静态评审原型：不读写真实文件、不调用 codex；
   「最近项目」保存在 localStorage，其余状态均在内存中。
   ═══════════════════════════════════════════════════════════ */
'use strict';

/* ── 小工具 ───────────────────────────────── */
const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));
const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

function hydrateIcons(root = document) {
  $$('[data-icon]', root).forEach(el => {
    const size = Number(el.dataset.iconSize || 16);
    el.innerHTML = icon(el.dataset.icon, size);
    el.removeAttribute('data-icon');
    el.style.display = 'inline-flex';
  });
}

function toast(text, kind = 'ok') {
  const region = $('#toast-region');
  const el = document.createElement('div');
  el.className = 'toast' + (kind === 'warn' ? ' toast-warn' : '');
  el.innerHTML = icon(kind === 'warn' ? 'alert' : 'check', 15) + '<span>' + esc(text) + '</span>';
  region.appendChild(el);
  setTimeout(() => {
    el.classList.add('is-leaving');
    setTimeout(() => el.remove(), reducedMotion ? 0 : 200);
  }, 3200);
}

async function copyText(text, label) {
  try {
    await navigator.clipboard.writeText(text);
    toast(label + '已复制');
  } catch {
    const ta = document.createElement('textarea');
    ta.value = text; document.body.appendChild(ta); ta.select();
    try { document.execCommand('copy'); toast(label + '已复制'); }
    catch { toast('复制失败，请手动复制', 'warn'); }
    ta.remove();
  }
}

function fmtTime(ts) {
  const d = new Date(ts);
  const pad = n => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
function relTime(ts) {
  const diff = Date.now() - ts;
  if (diff < 60e3) return '刚刚';
  if (diff < 3600e3) return Math.floor(diff / 60e3) + ' 分钟前';
  if (diff < 86400e3) return Math.floor(diff / 3600e3) + ' 小时前';
  return Math.floor(diff / 86400e3) + ' 天前';
}

/* ── 演示数据 ─────────────────────────────── */
function mod(id, name, kind, opts = {}) {
  return {
    id, name, kind,                       // kind: root | logic | ui
    path: opts.path || id,
    deps: opts.deps || [],
    children: opts.children || [],
    spec: opts.spec || ['# ' + name, '', '> 尚未编写意图，点击 Grill Me 让 AI 帮你补全。'].join('\n'),
    buildState: opts.buildState || 'never', // never | outdated | fresh
    lastBuild: opts.lastBuild || null
  };
}

function demoProjectA() {
  const now = Date.now();
  const root = mod('root', 'shop-demo（项目根）', 'root', {
    path: '.',
    buildState: 'fresh', lastBuild: now - 3 * 86400e3,
    spec: [
      '# shop-demo · 项目全局意图',
      '',
      '## 项目目标',
      '一个演示用的轻量商店应用：登录、浏览商品、用内置计算器做折扣估算。**意图先行**：所有模块按各自 `AGENTS.md` 重建，不保留手写技术债。',
      '',
      '## 架构与框架',
      '- 前端：Vue 3 + Vite，TypeScript strict',
      '- 模块划分：逻辑模块（纯函数 / 服务）与 UI 模块（渲染 + 调用逻辑模块）',
      '- 模块间只允许通过 `AGENTS.md` 声明的 import / export 交互',
      '',
      '## 交付产物与启动',
      '```bash',
      'npm install',
      'npm run dev      # 开发',
      'npm run build    # 交付 dist/',
      '```',
      '',
      '## 约束',
      '| 项 | 要求 |',
      '| --- | --- |',
      '| lint | eslint flat config，0 error |',
      '| 类型 | tsc --noEmit 通过 |',
      '| 测试 | 每个逻辑模块必须有 vitest 单测 |',
      '| 注释 | 导出函数必须有 JSDoc |',
      '',
      '## 架构决策记录（ADR）',
      '> ADR-001：状态管理不用 Pinia，改用自研 `state-store` 模块，避免框架绑定。已否决方案：Pinia（重建时迁移成本高）。',
      '',
      '## 术语表',
      '- **意图**：模块 `AGENTS.md` 中约定的输入输出与行为',
      '- **重建（ReBuild）**：按意图重新生成模块代码',
      '- 禁用词：「工具类」「utils」（必须落到具体模块）'
    ].join('\n'),
    children: [
      mod('http-kit', 'HTTP 客户端', 'logic', {
        path: 'modules/http-kit',
        buildState: 'fresh', lastBuild: now - 2 * 86400e3,
        spec: [
          '# HTTP 客户端（http-kit）',
          '',
          '## 职责',
          '统一封装 fetch：超时、重试、错误规范化。全项目唯一允许直接访问网络的模块。',
          '',
          '## 依赖',
          '无（仅使用平台 fetch）。',
          '',
          '## 导出',
          '```ts',
          'export function request<T>(url: string, opts?: ReqOpts): Promise<T>',
          'export class HttpError extends Error { status: number }',
          'export type ReqOpts = { method?: string; body?: unknown; timeoutMs?: number; retries?: number }',
          '```',
          '',
          '## 行为约定',
          '- 默认超时 8000ms，GET 幂等请求最多重试 2 次（指数退避）',
          '- 非 2xx 一律抛出 `HttpError`，body 尽力解析为 JSON',
          '- 不落地任何缓存；缓存交给调用方'
        ].join('\n')
      }),
      mod('state-store', '状态仓库', 'logic', {
        path: 'modules/state-store',
        buildState: 'outdated', lastBuild: now - 5 * 86400e3,
        spec: [
          '# 状态仓库（state-store）',
          '',
          '## 职责',
          '极简响应式状态容器：按 key 存取切片，订阅变更。替代 Pinia（见根 ADR-001）。',
          '',
          '## 依赖',
          '无。',
          '',
          '## 导出',
          '```ts',
          'export function defineSlice<T>(key: string, initial: T): Slice<T>',
          'export function useSlice<T>(key: string): { get(): T; set(v: T): void; subscribe(fn: (v: T) => void): () => void }',
          '```',
          '',
          '## 行为约定',
          '- `set` 同步通知所有订阅者；订阅回调抛错不得中断其他订阅者',
          '- 未定义的 key 访问抛出 `Error("unknown slice")`',
          '',
          '> ⚠ 意图最近更新：新增 subscribe 返回取消函数，代码尚未重建。'
        ].join('\n')
      }),
      mod('auth-svc', '登录服务 Login', 'logic', {
        path: 'modules/auth-svc',
        deps: ['http-kit', 'state-store'],
        buildState: 'fresh', lastBuild: now - 86400e3,
        spec: [
          '# 登录服务（auth-svc）',
          '',
          '## 职责',
          '账号密码登录、会话保持、登出。是 UI 与后端认证接口之间的唯一通道。',
          '',
          '## 依赖',
          '- `http-kit`：`request`, `HttpError`',
          '- `state-store`：`useSlice`（会话切片 `session`）',
          '',
          '## 导出',
          '```ts',
          'export function login(name: string, password: string): Promise<Session>',
          'export function logout(): void',
          'export function currentSession(): Session | null',
          'export type Session = { userId: string; token: string; expiresAt: number }',
          '```',
          '',
          '## 行为约定',
          '- 密码不落盘、不打日志；token 只存内存切片',
          '- 登录失败区分「凭证错误」与「网络错误」，分别抛出可判别的错误码',
          '- token 过期前 5 分钟静默续期一次，失败则登出'
        ].join('\n')
      }),
      mod('calc', '计算器', 'logic', {
        path: 'modules/calc',
        buildState: 'never',
        spec: [
          '# 计算器（calc）',
          '',
          '## 职责',
          '折扣与价格估算的纯函数集合：百分比折扣、满减、四舍五入到分。',
          '',
          '## 依赖',
          '无。纯函数，无副作用。',
          '',
          '## 导出',
          '```ts',
          'export function discount(price: number, percent: number): number',
          'export function fullReduction(price: number, threshold: number, off: number): number',
          'export function roundCent(v: number): number',
          '```',
          '',
          '## 行为约定',
          '- 所有金额以「分」为整数运算，禁止浮点累计误差',
          '- 非法输入（负价、percent > 100）抛出 RangeError'
        ].join('\n')
      }),
      mod('ui-shell', '界面壳 UI Shell', 'ui', {
        path: 'ui/shell',
        deps: ['state-store'],
        buildState: 'fresh', lastBuild: now - 2 * 86400e3,
        spec: [
          '# 界面壳（ui-shell）',
          '',
          '## 职责',
          '应用外壳：顶部导航、路由出口、全局主题。包含登录页与计算器页两个子模块。',
          '',
          '## 依赖',
          '- `state-store`：`useSlice("session")` 决定是否放行路由',
          '',
          '## 高保真',
          '深色开发者工具风格；顶部 52px 导航条；内容区最大宽度 1060px 居中。',
          '',
          '## 行为约定',
          '- 未登录访问受保护路由 → 重定向登录页并记住来源',
          '- 子模块以路由懒加载方式挂载'
        ].join('\n'),
        children: [
          mod('login-page', '登录页 Login Page', 'ui', {
            path: 'ui/shell/login-page',
            deps: ['auth-svc'],
            buildState: 'fresh', lastBuild: now - 86400e3,
            spec: [
              '# 登录页（login-page）',
              '',
              '## 职责',
              '账号密码表单、错误提示、登录成功后跳回来源路由。',
              '',
              '## 依赖',
              '- `auth-svc`：`login`, `currentSession`',
              '',
              '## 高保真',
              '居中卡片 360px；输入框高 44px；主按钮绿色通栏；错误信息显示在对应字段下方。',
              '',
              '## 行为约定',
              '- 提交期间按钮禁用并显示 spinner',
              '- 凭证错误聚焦密码框；网络错误提供「重试」',
              '- 支持密码管理器自动填充（autocomplete）'
            ].join('\n')
          }),
          mod('calc-page', '计算器页 Calc Page', 'ui', {
            path: 'ui/shell/calc-page',
            deps: ['calc', 'state-store'],
            buildState: 'never',
            spec: [
              '# 计算器页（calc-page）',
              '',
              '## 职责',
              '折扣估算界面：输入原价与折扣策略，实时显示结果并保存最近一次输入。',
              '',
              '## 依赖',
              '- `calc`：`discount`, `fullReduction`, `roundCent`',
              '- `state-store`：`useSlice("calc-draft")` 保存草稿',
              '',
              '## 高保真',
              '左右两栏：左侧输入表单，右侧结果卡片（大号等宽数字）。移动端上下堆叠。',
              '',
              '## 行为约定',
              '- 输入即算（防抖 150ms），无需提交按钮',
              '- 非法输入在字段下方给出原因，不弹全局错误'
            ].join('\n')
          })
        ]
      })
    ]
  });
  return { title: 'shop-demo', path: 'D:\\WORK\\shop-demo', root };
}

function demoProjectB() {
  const root = mod('root', 'notes-app（项目根）', 'root', {
    path: '.',
    spec: [
      '# notes-app · 项目全局意图',
      '',
      '## 项目目标',
      '本地优先的笔记应用：Markdown 编辑、全文搜索、无云端依赖。',
      '',
      '## 架构与框架',
      '- Tauri + Svelte；数据存 SQLite',
      '',
      '## 启动',
      '```bash',
      'npm run tauri dev',
      '```'
    ].join('\n'),
    children: [
      mod('note-store', '笔记存储', 'logic', {
        path: 'modules/note-store',
        spec: ['# 笔记存储（note-store）', '', '## 职责', 'SQLite 读写与全文索引。', '', '## 导出', '```ts', 'export function saveNote(n: Note): Promise<void>', 'export function search(q: string): Promise<Note[]>', '```'].join('\n')
      }),
      mod('editor-ui', '编辑器界面', 'ui', {
        path: 'ui/editor',
        deps: ['note-store'],
        spec: ['# 编辑器界面（editor-ui）', '', '## 职责', 'Markdown 编辑与实时预览。', '', '## 依赖', '- `note-store`：`saveNote`, `search`'].join('\n')
      })
    ]
  });
  return { title: 'notes-app', path: 'D:\\WORK\\notes-app', root };
}

function genericProject(path) {
  const title = path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path;
  const root = mod('root', title + '（项目根）', 'root', {
    path: '.',
    spec: ['# ' + title + ' · 项目全局意图', '', '> 新打开的项目。这里应显示根目录 `AGENTS.md` 的内容；当前为演示占位。', '', '点击 **Grill Me** 让 AI 追问并生成项目全局意图。'].join('\n'),
    children: [
      mod('mod-core', '核心逻辑（示例）', 'logic', { path: 'modules/core' }),
      mod('mod-ui', '主界面（示例）', 'ui', { path: 'ui/main', deps: ['mod-core'] })
    ]
  });
  return { title, path, root };
}

const PROJECT_LOADERS = {
  'D:\\WORK\\shop-demo': demoProjectA,
  'D:\\WORK\\notes-app': demoProjectB
};

/* ── 全局状态 ─────────────────────────────── */
const RECENT_KEY = 'duang-ui1-recent';
const state = {
  project: null,
  selectedId: 'root',
  expanded: new Set(),
  view: 'detail',            // detail | overview
  mode: 'preview',           // preview | edit
  filter: '',
  dirty: new Map(),          // id -> 未保存的 spec 文本
  grill: null,               // 当前 grill 会话
  viewport: { x: 60, y: 60, k: 1 }
};

function loadRecent() {
  try {
    const raw = JSON.parse(localStorage.getItem(RECENT_KEY) || 'null');
    if (Array.isArray(raw) && raw.length) return raw;
  } catch { /* 忽略损坏数据 */ }
  return [
    { title: 'shop-demo', path: 'D:\\WORK\\shop-demo', openedAt: Date.now() - 3600e3 },
    { title: 'notes-app', path: 'D:\\WORK\\notes-app', openedAt: Date.now() - 2 * 86400e3 },
    { title: 'playground', path: 'D:\\WORK\\playground', openedAt: Date.now() - 9 * 86400e3 }
  ];
}
function saveRecent(list) {
  try { localStorage.setItem(RECENT_KEY, JSON.stringify(list.slice(0, 8))); } catch { /* file:// 下可能失败，忽略 */ }
}
let recent = loadRecent();

function touchRecent(title, path) {
  recent = [{ title, path, openedAt: Date.now() }, ...recent.filter(r => r.path !== path)].slice(0, 8);
  saveRecent(recent);
  renderRecentMenu();
}

/* ── 模块索引 ─────────────────────────────── */
let moduleIndex = new Map();   // id -> { node, parent }
function rebuildIndex() {
  moduleIndex = new Map();
  (function walk(node, parent) {
    moduleIndex.set(node.id, { node, parent });
    node.children.forEach(c => walk(c, node));
  })(state.project.root, null);
}
const getMod = id => moduleIndex.get(id)?.node || null;
const getParent = id => moduleIndex.get(id)?.parent || null;
function ancestors(id) {
  const chain = [];
  let p = getParent(id);
  while (p) { chain.unshift(p); p = getParent(p.id); }
  return chain;
}
function allModules() { return [...moduleIndex.values()].map(v => v.node); }
function depCount() { return allModules().reduce((n, m) => n + m.deps.length, 0); }
function kindLabel(kind) { return kind === 'root' ? 'root' : kind === 'ui' ? 'UI 模块' : '逻辑模块'; }
function kindIcon(kind) { return kind === 'root' ? 'layers' : kind === 'ui' ? 'layout' : 'cube'; }
function currentSpec(m) { return state.dirty.has(m.id) ? state.dirty.get(m.id) : m.spec; }

/* ── 打开项目 ─────────────────────────────── */
function openProject(path, title) {
  const loader = PROJECT_LOADERS[path];
  state.project = loader ? loader() : genericProject(path);
  if (title) state.project.title = title;
  state.selectedId = 'root';
  state.expanded = new Set(allIdsExpandedByDefault());
  state.dirty.clear();
  state.filter = '';
  $('#tree-filter').value = '';
  rebuildIndex();
  state.expanded = new Set(allIdsExpandedByDefault());
  touchRecent(state.project.title, state.project.path);
  $('#project-path-text').textContent = state.project.path;
  $('#project-path').title = state.project.path;
  $('#btn-copy-path').hidden = false;
  renderTree();
  renderDetail();
  if (state.view === 'overview') renderOverview();
  toast('已打开项目 ' + state.project.title);
}
function allIdsExpandedByDefault() {
  const ids = [];
  (function walk(n) { if (n.children.length) { ids.push(n.id); n.children.forEach(walk); } })(state.project.root);
  return ids;
}

/* ── 模块树渲染 ───────────────────────────── */
function matchesFilter(m, q) {
  return m.name.toLowerCase().includes(q) || m.id.toLowerCase().includes(q);
}
function subtreeMatches(m, q) {
  return matchesFilter(m, q) || m.children.some(c => subtreeMatches(c, q));
}
function highlightName(name, q) {
  if (!q) return esc(name);
  const i = name.toLowerCase().indexOf(q);
  if (i < 0) return esc(name);
  return esc(name.slice(0, i)) + '<mark>' + esc(name.slice(i, i + q.length)) + '</mark>' + esc(name.slice(i + q.length));
}

function renderTree() {
  const q = state.filter.trim().toLowerCase();
  const treeEl = $('#module-tree');
  let visibleCount = 0;
  let firstVisibleId = null;

  function renderNode(m, level) {
    if (q && !subtreeMatches(m, q)) return '';
    visibleCount++;
    if (!firstVisibleId) firstVisibleId = m.id;
    const hasKids = m.children.length > 0;
    const expanded = q ? true : state.expanded.has(m.id);
    const selected = m.id === state.selectedId;
    const dirtyDot = state.dirty.has(m.id) ? '<span class="tree-dirty" title="有未保存修改"></span>' : '';
    const buildMark = m.buildState === 'outdated'
      ? '<span class="tree-build" style="color:var(--danger)" title="意图已更新，待重建">' + icon('alert', 13) + '</span>'
      : m.buildState === 'fresh'
        ? '<span class="tree-build" title="已按当前意图重建">' + icon('check', 13) + '</span>'
        : '';
    const kids = hasKids && expanded
      ? '<ul role="group">' + m.children.map(c => renderNode(c, level + 1)).join('') + '</ul>'
      : '';
    return `<li role="treeitem" aria-level="${level}" aria-selected="${selected}" ${hasKids ? `aria-expanded="${expanded}"` : ''} data-id="${esc(m.id)}">
      <div class="tree-row" tabindex="${selected ? 0 : -1}">
        <button class="tree-caret ${hasKids ? '' : 'is-leaf'}" type="button" tabindex="-1" aria-hidden="true" data-caret="${esc(m.id)}">${icon('chevron-right', 13)}</button>
        <span class="tree-ic tree-ic-${m.kind}">${icon(kindIcon(m.kind), 15)}</span>
        <span class="tree-label" title="${esc(m.name)} · ${esc(m.id)}">${highlightName(m.name, q)}</span>
        ${dirtyDot}${buildMark}
      </div>${kids}</li>`;
  }

  treeEl.innerHTML = renderNode(state.project.root, 1);
  // 过滤后选中项可能被隐藏：保证树内始终有一个可 Tab 进入的行
  if (!treeEl.querySelector('.tree-row[tabindex="0"]') && firstVisibleId) {
    const row = treeEl.querySelector(`li[data-id="${CSS.escape(firstVisibleId)}"] > .tree-row`);
    if (row) row.tabIndex = 0;
  }
  $('#tree-empty').hidden = visibleCount > 0;
  $('#tree-stats').textContent = `${moduleIndex.size} 个模块 · ${depCount()} 条依赖`;
}

function selectModule(id, opts = {}) {
  if (!getMod(id)) return;
  state.selectedId = id;
  ancestors(id).forEach(a => state.expanded.add(a.id));
  if (state.view !== 'detail' && opts.switchView !== false) setView('detail');
  renderTree();
  renderDetail();
  if (opts.focusTree) {
    const row = $(`#module-tree li[data-id="${CSS.escape(id)}"] > .tree-row`);
    row?.focus();
  } else if (opts.focusTitle) {
    $('#detail-title').focus();
  }
}

function toggleExpand(id) {
  if (state.expanded.has(id)) state.expanded.delete(id);
  else state.expanded.add(id);
  renderTree();
}

/* 树交互：点击 + 键盘（roving tabindex，焦点跟随选中） */
function bindTree() {
  const treeEl = $('#module-tree');
  treeEl.addEventListener('click', e => {
    const caret = e.target.closest('[data-caret]');
    if (caret) { toggleExpand(caret.dataset.caret); return; }
    const li = e.target.closest('li[data-id]');
    if (li) selectModule(li.dataset.id, { focusTree: true });
  });
  treeEl.addEventListener('keydown', e => {
    const li = e.target.closest('li[data-id]');
    if (!li) return;
    const id = li.dataset.id;
    const m = getMod(id);
    const rows = $$('#module-tree .tree-row');
    const idx = rows.indexOf(e.target.closest('.tree-row'));
    const focusRow = i => {
      const row = rows[Math.max(0, Math.min(rows.length - 1, i))];
      if (row) selectModule(row.closest('li').dataset.id, { focusTree: true });
    };
    switch (e.key) {
      case 'ArrowDown': e.preventDefault(); focusRow(idx + 1); break;
      case 'ArrowUp': e.preventDefault(); focusRow(idx - 1); break;
      case 'Home': e.preventDefault(); focusRow(0); break;
      case 'End': e.preventDefault(); focusRow(rows.length - 1); break;
      case 'ArrowRight':
        e.preventDefault();
        if (m.children.length && !state.expanded.has(id)) { toggleExpand(id); selectModule(id, { focusTree: true }); }
        else if (m.children.length) selectModule(m.children[0].id, { focusTree: true });
        break;
      case 'ArrowLeft':
        e.preventDefault();
        if (m.children.length && state.expanded.has(id)) { toggleExpand(id); selectModule(id, { focusTree: true }); }
        else { const p = getParent(id); if (p) selectModule(p.id, { focusTree: true }); }
        break;
      case 'Enter':
      case ' ':
        e.preventDefault(); selectModule(id, { focusTitle: true }); break;
    }
  });
  $('#tree-filter').addEventListener('input', e => {
    state.filter = e.target.value;
    renderTree();
  });
  $('#btn-collapse-all').addEventListener('click', () => {
    state.expanded = new Set(['root']);
    renderTree();
  });
}

/* ── Markdown 渲染（先转义再变换，够原型使用） ── */
function mdInline(s) {
  return s
    .replace(/`([^`]+)`/g, '<code>$1</code>')
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
    .replace(/\*([^*]+)\*/g, '<em>$1</em>')
    .replace(/\[([^\]]+)\]\((https?:[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noopener">$1</a>');
}
function renderMarkdown(src) {
  const lines = esc(src).split('\n');
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.startsWith('```')) {
      const buf = [];
      i++;
      while (i < lines.length && !lines[i].startsWith('```')) { buf.push(lines[i]); i++; }
      i++;
      out.push('<pre><code>' + buf.join('\n') + '</code></pre>');
      continue;
    }
    if (/^#{1,4} /.test(line)) {
      const level = line.match(/^#+/)[0].length;
      out.push(`<h${level}>${mdInline(line.slice(level + 1))}</h${level}>`);
      i++; continue;
    }
    if (/^(\-{3,}|\*{3,})$/.test(line.trim())) { out.push('<hr>'); i++; continue; }
    if (line.startsWith('&gt; ') || line === '&gt;') {
      const buf = [];
      while (i < lines.length && lines[i].startsWith('&gt;')) { buf.push(lines[i].replace(/^&gt; ?/, '')); i++; }
      out.push('<blockquote>' + mdInline(buf.join(' ')) + '</blockquote>');
      continue;
    }
    if (line.startsWith('|') && i + 1 < lines.length && /^\|[\s:|-]+\|$/.test(lines[i + 1])) {
      const cells = r => r.split('|').slice(1, -1).map(c => mdInline(c.trim()));
      const head = cells(line);
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].startsWith('|')) { rows.push(cells(lines[i])); i++; }
      out.push('<table><thead><tr>' + head.map(c => `<th>${c}</th>`).join('') + '</tr></thead><tbody>' +
        rows.map(r => '<tr>' + r.map(c => `<td>${c}</td>`).join('') + '</tr>').join('') + '</tbody></table>');
      continue;
    }
    if (/^\s*[-*] /.test(line)) {
      const buf = [];
      while (i < lines.length && /^\s*[-*] /.test(lines[i])) { buf.push(lines[i].replace(/^\s*[-*] /, '')); i++; }
      out.push('<ul>' + buf.map(t => `<li>${mdInline(t)}</li>`).join('') + '</ul>');
      continue;
    }
    if (/^\s*\d+\. /.test(line)) {
      const buf = [];
      while (i < lines.length && /^\s*\d+\. /.test(lines[i])) { buf.push(lines[i].replace(/^\s*\d+\. /, '')); i++; }
      out.push('<ol>' + buf.map(t => `<li>${mdInline(t)}</li>`).join('') + '</ol>');
      continue;
    }
    if (line.trim() === '') { i++; continue; }
    const buf = [line];
    i++;
    while (i < lines.length && lines[i].trim() !== '' && !/^(#{1,4} |```|\||&gt;|\s*[-*] |\s*\d+\. )/.test(lines[i])) { buf.push(lines[i]); i++; }
    out.push('<p>' + mdInline(buf.join(' ')) + '</p>');
  }
  return out.join('\n');
}

/* ── 详情面板 ─────────────────────────────── */
function buildBadgeInfo(m) {
  if (m.buildState === 'fresh') return { cls: 'badge-build', text: '已重建', ic: 'check' };
  if (m.buildState === 'outdated') return { cls: 'badge-outdated', text: '待重建', ic: 'alert' };
  return { cls: '', text: '未生成代码', ic: 'info' };
}

function renderDetail() {
  const m = getMod(state.selectedId);
  $('#detail-empty').hidden = !!m;
  $('#detail-body').style.display = m ? '' : 'none';
  if (!m) return;

  // 面包屑
  const chain = [...ancestors(m.id), m];
  $('#detail-crumbs').innerHTML = chain.map((n, i) => {
    const last = i === chain.length - 1;
    const label = n.id === 'root' ? 'root' : esc(n.name);
    const part = last
      ? `<span class="crumb-cur" aria-current="page">${label}</span>`
      : `<button class="crumb-btn" type="button" data-crumb="${esc(n.id)}">${label}</button>`;
    return part + (last ? '' : `<span class="crumb-sep">${icon('chevron-right', 12)}</span>`);
  }).join('');

  $('#detail-title').textContent = m.name;
  $('#detail-id-text').textContent = m.id;
  const kindEl = $('#detail-kind');
  kindEl.className = 'badge badge-' + m.kind;
  kindEl.innerHTML = icon(kindIcon(m.kind), 13) + kindLabel(m.kind);

  const bb = buildBadgeInfo(m);
  const buildEl = $('#detail-build-badge');
  buildEl.hidden = false;
  buildEl.className = 'badge badge-build ' + bb.cls;
  buildEl.innerHTML = icon(bb.ic, 12) + bb.text;

  const relPath = m.path === '.' ? 'AGENTS.md' : m.path.replace(/\\/g, '/') + '/AGENTS.md';
  $('#spec-path-text').textContent = relPath;

  const dirty = state.dirty.has(m.id);
  $('#dirty-badge').hidden = !dirty;
  $('#btn-save').hidden = !dirty;

  $('#spec-preview').innerHTML = renderMarkdown(currentSpec(m));
  $('#spec-editor').value = currentSpec(m);
  setMode(state.mode, { silent: true });

  $('#last-build-text').textContent = m.lastBuild
    ? `上次重建：${fmtTime(m.lastBuild)}`
    : '尚未重建过代码';
}

function setMode(mode, opts = {}) {
  state.mode = mode;
  const edit = mode === 'edit';
  $('#spec-preview').hidden = edit;
  $('#spec-editor').hidden = !edit;
  $('#btn-mode-preview').classList.toggle('is-active', !edit);
  $('#btn-mode-preview').setAttribute('aria-pressed', String(!edit));
  $('#btn-mode-edit').classList.toggle('is-active', edit);
  $('#btn-mode-edit').setAttribute('aria-pressed', String(edit));
  if (edit && !opts.silent) $('#spec-editor').focus();
}

function saveSpec() {
  const m = getMod(state.selectedId);
  if (!m || !state.dirty.has(m.id)) return;
  m.spec = state.dirty.get(m.id);
  state.dirty.delete(m.id);
  if (m.buildState === 'fresh') m.buildState = 'outdated';
  renderTree();
  renderDetail();
  toast('已保存到 ' + (m.path === '.' ? '' : m.path + '/') + 'AGENTS.md（演示）');
}

function bindDetail() {
  $('#detail-crumbs').addEventListener('click', e => {
    const btn = e.target.closest('[data-crumb]');
    if (btn) selectModule(btn.dataset.crumb);
  });
  $('#detail-id').addEventListener('click', () => copyText(state.selectedId, '模块 id '));
  $('#btn-mode-preview').addEventListener('click', () => setMode('preview'));
  $('#btn-mode-edit').addEventListener('click', () => setMode('edit'));
  $('#spec-editor').addEventListener('input', e => {
    const m = getMod(state.selectedId);
    if (!m) return;
    if (e.target.value === m.spec) state.dirty.delete(m.id);
    else state.dirty.set(m.id, e.target.value);
    const dirty = state.dirty.has(m.id);
    $('#dirty-badge').hidden = !dirty;
    $('#btn-save').hidden = !dirty;
    renderTree();
  });
  $('#btn-save').addEventListener('click', saveSpec);
  $('#btn-open-folder').addEventListener('click', () => {
    const m = getMod(state.selectedId);
    toast('演示：将在资源管理器中打开 ' + state.project.path + '\\' + (m.path === '.' ? '' : m.path), 'warn');
  });
  document.addEventListener('keydown', e => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's' && state.view === 'detail') {
      e.preventDefault();
      saveSpec();
    }
    if (e.key === '/' && !e.target.closest('input, textarea, [contenteditable]')) {
      e.preventDefault();
      $('#tree-filter').focus();
    }
  });
}

/* ── 概览视图：组织架构图 ─────────────────── */
const NW = 178, NH = 56, GX = 96, GY = 20;
let layoutCache = null;

function computeLayout() {
  const nodes = [];
  const pos = new Map();
  function measure(m) {
    if (!m.children.length) return NH;
    const h = m.children.reduce((s, c, i) => s + measure(c) + (i ? GY : 0), 0);
    return Math.max(NH, h);
  }
  function place(m, depth, top) {
    const h = measure(m);
    const x = depth * (NW + GX);
    const y = top + h / 2 - NH / 2;
    pos.set(m.id, { x, y, w: NW, h: NH });
    nodes.push(m);
    let cy = top;
    m.children.forEach(c => {
      const ch = measure(c);
      place(c, depth + 1, cy + (ch - measure(c)) / 2);
      cy += ch + GY;
    });
  }
  place(state.project.root, 0, 0);
  const maxX = Math.max(...[...pos.values()].map(p => p.x + p.w));
  const maxY = Math.max(...[...pos.values()].map(p => p.y + p.h));
  layoutCache = { nodes, pos, w: maxX, h: maxY };
  return layoutCache;
}

function renderOverview() {
  const { nodes, pos } = computeLayout();
  const svg = $('#canvas-svg');
  const vp = state.viewport;

  const structEdges = [];
  const depEdges = [];
  nodes.forEach(m => {
    const p = pos.get(m.id);
    m.children.forEach(c => {
      const q = pos.get(c.id);
      const x1 = p.x + p.w, y1 = p.y + NH / 2, x2 = q.x, y2 = q.y + NH / 2;
      const mx = (x1 + x2) / 2;
      structEdges.push(`<path class="g-struct" data-from="${esc(m.id)}" data-to="${esc(c.id)}" d="M${x1},${y1} C${mx},${y1} ${mx},${y2} ${x2},${y2}"/>`);
    });
    m.deps.forEach(d => {
      const src = pos.get(d);           // 提供方
      if (!src) return;
      const dst = p;                    // 使用方
      let dstr;
      if (dst.x > src.x + 10) {
        const x1 = src.x + src.w, y1 = src.y + NH / 2, x2 = dst.x, y2 = dst.y + NH / 2;
        const off = Math.max(36, (x2 - x1) / 2);
        dstr = `M${x1},${y1} C${x1 + off},${y1} ${x2 - off},${y2} ${x2},${y2}`;
      } else {
        const x1 = src.x + NW / 2, y1 = src.y + NH, x2 = dst.x + NW / 2, y2 = dst.y;
        const off = 46;
        dstr = `M${x1},${y1} C${x1},${y1 + off} ${x2},${y2 - off} ${x2},${y2}`;
      }
      depEdges.push(`<path class="g-dep" data-from="${esc(d)}" data-to="${esc(m.id)}" marker-end="url(#arrow-dep)" d="${dstr}"/>`);
    });
  });

  const nodeSvg = nodes.map(m => {
    const p = pos.get(m.id);
    const name = m.name.length > 13 ? m.name.slice(0, 12) + '…' : m.name;
    const sel = m.id === state.selectedId ? ' is-selected' : '';
    const buildDot = m.buildState === 'outdated'
      ? `<circle cx="${p.w - 14}" cy="14" r="4" fill="var(--danger)"><title>待重建</title></circle>`
      : m.buildState === 'never'
        ? `<circle cx="${p.w - 14}" cy="14" r="4" fill="none" stroke="var(--fg-faint)" stroke-width="1.4"><title>未生成代码</title></circle>`
        : '';
    return `<g class="g-node${sel}" data-node="${esc(m.id)}" transform="translate(${p.x},${p.y})" tabindex="0" role="button" aria-label="打开模块 ${esc(m.name)} 的详情">
      <rect class="g-card" width="${p.w}" height="${NH}" rx="10"/>
      <rect class="g-kindbar-${m.kind}" x="0" y="10" width="4" height="${NH - 20}" rx="2"/>
      <text class="g-title" x="16" y="24">${esc(name)}</text>
      <text class="g-id" x="16" y="43">${esc(m.id)}</text>
      ${buildDot}
      <title>${esc(m.name)} · ${kindLabel(m.kind)}${m.deps.length ? ' · 依赖 ' + m.deps.join(', ') : ''}</title>
    </g>`;
  }).join('');

  svg.innerHTML = `
    <defs>
      <marker id="arrow-dep" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
        <path d="M0,0 L10,5 L0,10 z" fill="var(--accent)"/>
      </marker>
    </defs>
    <g id="canvas-world" transform="translate(${vp.x},${vp.y}) scale(${vp.k})">
      ${structEdges.join('')}${depEdges.join('')}${nodeSvg}
    </g>`;
  updateZoomLabel();
}

function applyViewport() {
  const world = $('#canvas-world');
  if (world) {
    const vp = state.viewport;
    world.setAttribute('transform', `translate(${vp.x},${vp.y}) scale(${vp.k})`);
  }
  updateZoomLabel();
}
function updateZoomLabel() { $('#zoom-label').textContent = Math.round(state.viewport.k * 100) + '%'; }

function fitCanvas() {
  const wrap = $('#canvas-wrap');
  const { w, h } = layoutCache || computeLayout();
  const cw = wrap.clientWidth, ch = wrap.clientHeight;
  const k = Math.max(.3, Math.min((cw - 90) / w, (ch - 90) / h, 1.2));
  state.viewport = { k, x: (cw - w * k) / 2, y: (ch - h * k) / 2 };
  applyViewport();
}
function zoomBy(factor, cx, cy) {
  const wrap = $('#canvas-wrap');
  const vp = state.viewport;
  const k2 = Math.max(.3, Math.min(2.5, vp.k * factor));
  const px = cx ?? wrap.clientWidth / 2, py = cy ?? wrap.clientHeight / 2;
  vp.x = px - (px - vp.x) * (k2 / vp.k);
  vp.y = py - (py - vp.y) * (k2 / vp.k);
  vp.k = k2;
  applyViewport();
}

function bindOverview() {
  const wrap = $('#canvas-wrap');
  const svg = $('#canvas-svg');
  let panning = null, moved = false;

  wrap.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    panning = { sx: e.clientX, sy: e.clientY, ox: state.viewport.x, oy: state.viewport.y };
    moved = false;
    // 不在节点上按下时才捕获指针，否则 pointerup 会被重定向到 wrap，节点 click 丢失
    if (!e.target.closest('[data-node]')) wrap.setPointerCapture(e.pointerId);
  });
  wrap.addEventListener('pointermove', e => {
    if (!panning) return;
    const dx = e.clientX - panning.sx, dy = e.clientY - panning.sy;
    if (Math.abs(dx) + Math.abs(dy) > 4) { moved = true; wrap.classList.add('is-panning'); }
    if (moved) {
      state.viewport.x = panning.ox + dx;
      state.viewport.y = panning.oy + dy;
      applyViewport();
    }
  });
  wrap.addEventListener('pointerup', e => {
    wrap.classList.remove('is-panning');
    const wasPan = moved;
    panning = null;
    if (wasPan) return;
    const node = e.target.closest('[data-node]');
    if (node) selectModule(node.dataset.node);
  });
  wrap.addEventListener('wheel', e => {
    e.preventDefault();
    const rect = wrap.getBoundingClientRect();
    zoomBy(Math.exp(-e.deltaY * 0.0012), e.clientX - rect.left, e.clientY - rect.top);
  }, { passive: false });

  svg.addEventListener('mouseover', e => {
    const node = e.target.closest('[data-node]');
    if (!node) return;
    const id = node.dataset.node;
    $$('#canvas-svg path').forEach(p => {
      p.classList.toggle('is-hot', p.dataset.from === id || p.dataset.to === id);
    });
  });
  svg.addEventListener('mouseout', e => {
    if (e.target.closest('[data-node]')) $$('#canvas-svg path').forEach(p => p.classList.remove('is-hot'));
  });
  svg.addEventListener('keydown', e => {
    const node = e.target.closest('[data-node]');
    if (node && (e.key === 'Enter' || e.key === ' ')) {
      e.preventDefault();
      selectModule(node.dataset.node);
    }
  });

  wrap.addEventListener('keydown', e => {
    const step = 48;
    switch (e.key) {
      case 'ArrowLeft': e.preventDefault(); state.viewport.x += step; applyViewport(); break;
      case 'ArrowRight': e.preventDefault(); state.viewport.x -= step; applyViewport(); break;
      case 'ArrowUp': e.preventDefault(); state.viewport.y += step; applyViewport(); break;
      case 'ArrowDown': e.preventDefault(); state.viewport.y -= step; applyViewport(); break;
      case '+': case '=': e.preventDefault(); zoomBy(1.2); break;
      case '-': case '_': e.preventDefault(); zoomBy(1 / 1.2); break;
      case '0': e.preventDefault(); fitCanvas(); break;
    }
  });

  $('#btn-zoom-in').addEventListener('click', () => zoomBy(1.2));
  $('#btn-zoom-out').addEventListener('click', () => zoomBy(1 / 1.2));
  $('#btn-zoom-fit').addEventListener('click', fitCanvas);
}

/* ── 视图切换 ─────────────────────────────── */
function setView(view) {
  state.view = view;
  const detail = view === 'detail';
  $('#view-detail').hidden = !detail;
  $('#view-overview').hidden = detail;
  $('#btn-view-detail').classList.toggle('is-active', detail);
  $('#btn-view-detail').setAttribute('aria-pressed', String(detail));
  $('#btn-view-overview').classList.toggle('is-active', !detail);
  $('#btn-view-overview').setAttribute('aria-pressed', String(!detail));
  if (!detail) {
    renderOverview();
    requestAnimationFrame(fitCanvas);
  }
}

/* ── 最近项目：菜单 + 对话框 ──────────────── */
function renderRecentMenu() {
  const menu = $('#recent-menu');
  menu.innerHTML = '<p class="menu-title">最近打开</p>' + recent.map(r => `
    <button class="menu-item" type="button" role="menuitem" data-open-path="${esc(r.path)}" data-open-title="${esc(r.title)}">
      <span class="menu-item-name">${state.project && state.project.path === r.path ? '<span class="cur-mark">' + icon('check', 13) + '</span>' : ''}${esc(r.title)}</span>
      <span class="menu-item-path">${esc(r.path)}</span>
    </button>`).join('') +
    '<div class="menu-sep"></div>' +
    `<button class="menu-item" type="button" role="menuitem" data-action="open-project">
      <span class="menu-item-name">${icon('folder-open', 14)}打开其他文件夹…</span>
    </button>`;
}

function renderRecentDialog() {
  $('#dlg-recent-list').innerHTML = recent.map(r => `
    <li>
      <div class="recent-item">
        ${icon('folder', 17)}
        <button class="recent-main" type="button" data-open-path="${esc(r.path)}" data-open-title="${esc(r.title)}" style="background:none;border:none;text-align:left;padding:0;">
          <span class="recent-name">${esc(r.title)}
            ${state.project && state.project.path === r.path ? '<span class="recent-cur">当前</span>' : ''}
          </span>
          <span class="recent-path">${esc(r.path)}</span>
        </button>
        <span class="recent-time">${relTime(r.openedAt)}</span>
        <button class="icon-btn recent-remove" type="button" data-remove-path="${esc(r.path)}" aria-label="从最近项目移除 ${esc(r.title)}">${icon('x', 14)}</button>
      </div>
    </li>`).join('');
}

function openRecentMenu(show) {
  const menu = $('#recent-menu');
  const btn = $('#btn-recent');
  const willShow = show ?? menu.hidden;
  menu.hidden = !willShow;
  btn.setAttribute('aria-expanded', String(willShow));
  if (willShow) renderRecentMenu();
}

function showOpenDialog() {
  openRecentMenu(false);
  renderRecentDialog();
  $('#browse-input-row').hidden = true;
  $('#dlg-open').showModal();
}

function bindProjectUI() {
  $('#btn-open-project').addEventListener('click', showOpenDialog);
  $('#btn-recent').addEventListener('click', () => openRecentMenu());
  $('#btn-copy-path').addEventListener('click', () => copyText(state.project.path, '项目路径 '));

  document.addEventListener('click', e => {
    const openBtn = e.target.closest('[data-open-path]');
    if (openBtn) {
      $('#dlg-open').close?.();
      openRecentMenu(false);
      openProject(openBtn.dataset.openPath, openBtn.dataset.openTitle);
      return;
    }
    const rm = e.target.closest('[data-remove-path]');
    if (rm) {
      recent = recent.filter(r => r.path !== rm.dataset.removePath);
      saveRecent(recent);
      renderRecentDialog();
      renderRecentMenu();
      toast('已从最近项目移除');
      return;
    }
    if (e.target.closest('[data-action="open-project"]')) {
      openRecentMenu(false);
      showOpenDialog();
      return;
    }
    if (!e.target.closest('.menu-wrap')) openRecentMenu(false);
  });

  $('#btn-browse').addEventListener('click', () => {
    const row = $('#browse-input-row');
    row.hidden = !row.hidden;
    if (!row.hidden) {
      const input = $('#browse-path-input');
      input.value = 'D:\\WORK\\my-new-project';
      input.focus();
      input.select();
    }
  });
  const doBrowseOpen = () => {
    const path = $('#browse-path-input').value.trim();
    if (!path) { toast('请输入文件夹路径', 'warn'); return; }
    $('#dlg-open').close();
    openProject(path);
  };
  $('#btn-browse-ok').addEventListener('click', doBrowseOpen);
  $('#browse-path-input').addEventListener('keydown', e => { if (e.key === 'Enter') doBrowseOpen(); });

  $$('.dlg [data-close]').forEach(btn => btn.addEventListener('click', () => btn.closest('dialog').close()));
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      openRecentMenu(false);
      if (!$('#grill-drawer').hidden) closeGrill();
    }
  });
}

/* ── Grill Me：AI 追问演示 ────────────────── */
function grillQuestions(m) {
  const depHint = m.deps.length ? m.deps.join('、') : '（目前未声明依赖）';
  if (m.kind === 'root') {
    return [
      { q: `我们来钉死「${m.name}」的全局意图。这个项目最终交付什么？给谁用？`, quick: ['交付可运行的 Web 应用', '交付桌面单机程序', '交付供他人集成的库'] },
      { q: '技术栈与框架是否已定？有没有「难以逆转」的架构决策需要记入 ADR？', quick: ['已定，按现有 AGENTS.md', '需要记录一条新 ADR', '还没定，先留空'] },
      { q: '质量约束有哪些？lint、类型、测试、注释，各要求到什么程度？', quick: ['lint 0 error + tsc 通过 + 单测', '仅 lint 与类型', '全部从严格'] },
      { q: '最后一问：术语表里有没有必须统一或禁止使用的词？', quick: ['沿用现有术语表', '禁用「utils/工具类」', '暂无补充'] }
    ];
  }
  return [
    { q: `开始拷问「${m.name}」（${m.id}）。它必须做到的核心职责是什么？一句话。`, quick: ['按现有 AGENTS.md 的职责', '职责需要收窄', '我来补充新职责'] },
    { q: `它当前声明的依赖是：${depHint}。这些依赖都必要吗？有没有隐藏依赖没写出来？`, quick: ['都必要，无隐藏依赖', '有隐藏依赖需要补', '可以去掉一个依赖'] },
    { q: '对外导出哪些函数 / 数据？签名请尽量具体（参数、返回值、错误）。', quick: ['按现有导出即可', '需要新增一个导出', '导出要改签名'] },
    { q: '边界情况：非法输入、失败路径、并发或超时，哪些必须处理？', quick: ['非法输入抛错，失败可判别', '需要超时与重试', '暂无额外边界'] }
  ];
}

function openGrill() {
  const m = getMod(state.selectedId);
  if (!m) return;
  const overlay = $('#grill-overlay');
  const drawer = $('#grill-drawer');
  overlay.hidden = false;
  drawer.hidden = false;
  $('#grill-module-label').textContent = m.name + ' · ' + m.id;
  $('#grill-chat').innerHTML = '';
  $('#grill-result').hidden = true;
  $('#grill-input').value = '';
  $('#grill-input').disabled = false;
  $('#btn-grill-send').disabled = false;
  state.grill = { moduleId: m.id, step: 0, answers: [], questions: grillQuestions(m), busy: false };
  askNextGrillQuestion();
  $('#grill-input').focus();
}

function closeGrill() {
  $('#grill-overlay').hidden = true;
  $('#grill-drawer').hidden = true;
  state.grill = null;
  $('#btn-grill').focus();
}

function appendMsg(role, text) {
  const chat = $('#grill-chat');
  const el = document.createElement('div');
  el.className = 'msg msg-' + role;
  el.textContent = text;
  chat.appendChild(el);
  chat.scrollTop = chat.scrollHeight;
  return el;
}

function askNextGrillQuestion() {
  const g = state.grill;
  if (!g) return;
  const quick = $('#grill-quick');
  quick.innerHTML = '';
  if (g.step >= g.questions.length) { finishGrill(); return; }
  g.busy = true;
  const typing = appendMsg('ai', '');
  typing.innerHTML = '<span class="msg-typing"><i></i><i></i><i></i></span>';
  setTimeout(() => {
    if (!state.grill) return;
    typing.textContent = g.questions[g.step].q;
    $('#grill-chat').scrollTop = $('#grill-chat').scrollHeight;
    quick.innerHTML = g.questions[g.step].quick.map(t =>
      `<button class="quick-btn" type="button" data-quick="${esc(t)}">${esc(t)}</button>`).join('');
    g.busy = false;
  }, reducedMotion ? 60 : 650);
}

function submitGrillAnswer(text) {
  const g = state.grill;
  if (!g || g.busy || !text.trim()) return;
  appendMsg('user', text.trim());
  g.answers.push({ q: g.questions[g.step].q, a: text.trim() });
  g.step++;
  $('#grill-input').value = '';
  askNextGrillQuestion();
}

function finishGrill() {
  const g = state.grill;
  const m = getMod(g.moduleId);
  appendMsg('ai', `拷问完毕。我把 ${g.answers.length} 轮问答整理成了「Grill 记录」小节，追加到 ${m.id} 的 AGENTS.md 末尾。确认无误后点击下方按钮写入。`);
  $('#grill-quick').innerHTML = '';
  $('#grill-input').disabled = true;
  $('#btn-grill-send').disabled = true;
  $('#grill-result').hidden = false;
  $('#btn-grill-apply').focus();
}

function applyGrillResult() {
  const g = state.grill;
  if (!g) return;
  const m = getMod(g.moduleId);
  const section = [
    '', '', '## Grill 记录（' + fmtTime(Date.now()) + '）', '',
    ...g.answers.flatMap((qa, i) => [`${i + 1}. **${qa.q}**`, `   - ${qa.a}`])
  ].join('\n');
  const base = state.dirty.has(m.id) ? state.dirty.get(m.id) : m.spec;
  m.spec = base + section;
  state.dirty.delete(m.id);
  if (m.buildState === 'fresh') m.buildState = 'outdated';
  closeGrill();
  selectModule(m.id);
  renderTree();
  toast('已写入 ' + m.id + '/AGENTS.md（演示），可切换到编辑查看');
}

function bindGrill() {
  $('#btn-grill').addEventListener('click', openGrill);
  $('#btn-grill-close').addEventListener('click', closeGrill);
  $('#grill-overlay').addEventListener('click', closeGrill);
  $('#grill-form').addEventListener('submit', e => {
    e.preventDefault();
    submitGrillAnswer($('#grill-input').value);
  });
  $('#grill-quick').addEventListener('click', e => {
    const btn = e.target.closest('[data-quick]');
    if (btn) submitGrillAnswer(btn.dataset.quick);
  });
  $('#btn-grill-apply').addEventListener('click', applyGrillResult);
  // 焦点圈：Tab 只在抽屉内循环
  $('#grill-drawer').addEventListener('keydown', e => {
    if (e.key !== 'Tab') return;
    const focusables = $$('#grill-drawer button, #grill-drawer input').filter(el => !el.disabled && el.offsetParent !== null);
    if (!focusables.length) return;
    const first = focusables[0], last = focusables[focusables.length - 1];
    if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
  });
}

/* ── ReBuild：重建演示 ────────────────────── */
const BUILD_STEPS = [
  '读取模块意图 AGENTS.md',
  '解析依赖模块的导出契约',
  '生成模块代码',
  '运行 lint 与类型检查',
  '写入模块文件夹'
];
let buildTimers = [];

function openRebuild() {
  const m = getMod(state.selectedId);
  if (!m) return;
  if (state.dirty.has(m.id)) {
    toast('该模块有未保存的意图修改，请先保存再重建', 'warn');
    return;
  }
  $('#rebuild-module-name').textContent = m.name + '（' + m.id + '）';
  $('#rebuild-module-path').textContent = state.project.path + '\\' + (m.path === '.' ? '.' : m.path);
  $('#rebuild-spec-path').textContent = (m.path === '.' ? '' : m.path + '/') + 'AGENTS.md';
  $('#rebuild-module-deps').textContent = m.deps.length ? m.deps.join('、') : '无';
  $('#rebuild-confirm').hidden = false;
  $('#rebuild-progress').hidden = true;
  $('#dlg-rebuild').showModal();
}

function startRebuild() {
  const m = getMod(state.selectedId);
  $('#rebuild-confirm').hidden = true;
  $('#rebuild-progress').hidden = false;
  $('#btn-rebuild-done').hidden = true;
  const stepsEl = $('#rebuild-steps');
  stepsEl.innerHTML = BUILD_STEPS.map((s, i) =>
    `<li class="build-step" data-step="${i}"><span class="step-ic">${icon('clock', 14)}</span><span>${s}</span></li>`).join('');
  const fill = $('#rebuild-progress-fill');
  const bar = $('#rebuild-progressbar');
  fill.style.width = '0%';
  bar.setAttribute('aria-valuenow', '0');

  buildTimers.forEach(clearTimeout);
  buildTimers = [];
  const per = reducedMotion ? 120 : 750;
  BUILD_STEPS.forEach((_, i) => {
    buildTimers.push(setTimeout(() => {
      const li = $(`.build-step[data-step="${i}"]`, stepsEl);
      li.classList.add('is-active');
      $('.step-ic', li).innerHTML = '<span class="spinner"></span>';
      if (i > 0) {
        const prev = $(`.build-step[data-step="${i - 1}"]`, stepsEl);
        prev.classList.remove('is-active');
        prev.classList.add('is-done');
        $('.step-ic', prev).innerHTML = icon('check', 14);
      }
      const pct = Math.round(((i + .5) / BUILD_STEPS.length) * 100);
      fill.style.width = pct + '%';
      bar.setAttribute('aria-valuenow', String(pct));
    }, i * per));
  });
  buildTimers.push(setTimeout(() => {
    const last = $(`.build-step[data-step="${BUILD_STEPS.length - 1}"]`, stepsEl);
    last.classList.remove('is-active');
    last.classList.add('is-done');
    $('.step-ic', last).innerHTML = icon('check', 14);
    fill.style.width = '100%';
    bar.setAttribute('aria-valuenow', '100');
    const outputs = m.kind === 'ui'
      ? ['index.vue', 'style.css', 'bindings.ts']
      : m.kind === 'root'
        ? ['project.json', 'AGENTS.md（规范化）']
        : ['index.ts', 'index.test.ts'];
    const outEl = document.createElement('li');
    outEl.className = 'build-outputs';
    outEl.textContent = '生成：' + outputs.join(' · ') + '（演示，未写盘）';
    stepsEl.appendChild(outEl);
    m.buildState = 'fresh';
    m.lastBuild = Date.now();
    renderTree();
    renderDetail();
    $('#btn-rebuild-done').hidden = false;
    $('#btn-rebuild-done').focus();
  }, BUILD_STEPS.length * per));
}

function bindRebuild() {
  $('#btn-rebuild').addEventListener('click', openRebuild);
  $('#btn-rebuild-start').addEventListener('click', startRebuild);
  $('#btn-rebuild-done').addEventListener('click', () => {
    $('#dlg-rebuild').close();
    toast('ReBuild 完成（演示）');
  });
  $('#dlg-rebuild').addEventListener('close', () => {
    buildTimers.forEach(clearTimeout);
    buildTimers = [];
  });
}

/* ── 设置：模型连接 + skills ──────────────── */
const CODEX_CONN = [
  ['CLI 版本', 'codex-cli 0.58.0', false],
  ['Provider', 'openai', false],
  ['Base URL', 'https://api.openai.com/v1', false],
  ['模型', 'gpt-5.2-codex', false],
  ['推理强度', 'medium', false],
  ['API Key', 'sk-················7f3a（已配置）', true],
  ['认证方式', '环境变量 OPENAI_API_KEY', false],
  ['最近握手', '200 OK · 142ms（演示）', true]
];

const CODEX_SKILLS = [
  { id: 'duang-develop', desc: 'duang-agent 开发规程：意图先行、按模块重建' },
  { id: 'grilling', desc: '连续追问，钉死模块的输入输出与边界' },
  { id: 'code-review', desc: '对生成的模块代码做评审' },
  { id: 'tdd', desc: '先写测试再实现，红绿重构循环' },
  { id: 'test', desc: '运行与修复项目测试' },
  { id: 'diagnosing-bugs', desc: '定位与复现缺陷' },
  { id: 'security-review', desc: '安全审查生成的代码' },
  { id: 'domain-modeling', desc: '领域建模与术语表维护' },
  { id: 'adr-skill', desc: '记录难以逆转的架构决策（ADR）' },
  { id: 'ui-ux-pro-max', desc: 'UI 模块的高保真与 UX 规则检索' },
  { id: 'vue', desc: 'Vue 3 组件实现规范' },
  { id: 'vite', desc: 'Vite 构建与开发服务配置' },
  { id: 'vitest', desc: 'vitest 单测编写与运行' },
  { id: 'pr', desc: '整理提交与 Pull Request' }
];

const SKILLS_KEY = 'duang-ui1-disabled-skills';
function loadDisabledSkills() {
  try {
    const raw = JSON.parse(localStorage.getItem(SKILLS_KEY) || '[]');
    if (Array.isArray(raw)) return new Set(raw);
  } catch { /* 忽略损坏数据 */ }
  return new Set();
}
let disabledSkills = loadDisabledSkills();
function saveDisabledSkills() {
  try { localStorage.setItem(SKILLS_KEY, JSON.stringify([...disabledSkills])); } catch { /* file:// 下可能失败，忽略 */ }
}

function renderSettings() {
  $('#conn-grid').innerHTML = CODEX_CONN.map(([k, v, ok]) =>
    `<dt>${esc(k)}</dt><dd${ok ? ' class="conn-ok"' : ''}>${esc(v)}</dd>`).join('');
  renderSkillsList();
}
function renderSkillsList() {
  const enabled = CODEX_SKILLS.length - disabledSkills.size;
  $('#skills-count').textContent = `${enabled}/${CODEX_SKILLS.length} 启用`;
  $('#skills-list').innerHTML = CODEX_SKILLS.map(s => {
    const off = disabledSkills.has(s.id);
    return `<li class="skill-item${off ? ' is-disabled' : ''}">
      <div class="skill-main">
        <span class="skill-name">${esc(s.id)}</span>
        <span class="skill-desc" title="${esc(s.desc)}">${esc(s.desc)}</span>
      </div>
      ${off ? '<span class="skill-state">已禁用</span>' : ''}
      <label class="switch">
        <input type="checkbox" role="switch" data-skill="${esc(s.id)}" ${off ? '' : 'checked'} aria-label="启用 skill ${esc(s.id)}">
        <span class="switch-track"></span>
      </label>
    </li>`;
  }).join('');
}

function bindSettings() {
  $('#btn-settings').addEventListener('click', () => {
    renderSettings();
    $('#dlg-settings').showModal();
  });
  $('#skills-list').addEventListener('change', e => {
    const input = e.target.closest('[data-skill]');
    if (!input) return;
    const id = input.dataset.skill;
    if (input.checked) disabledSkills.delete(id);
    else disabledSkills.add(id);
    saveDisabledSkills();
    renderSkillsList();
    // 重渲染后把焦点还给同一开关
    $(`#skills-list [data-skill="${CSS.escape(id)}"]`)?.focus();
    toast((input.checked ? '已启用 ' : '已禁用 ') + id + '（演示）');
  });
}

/* ── 视图按钮 ─────────────────────────────── */
function bindViewSwitch() {
  $('#btn-view-detail').addEventListener('click', () => setView('detail'));
  $('#btn-view-overview').addEventListener('click', () => setView('overview'));
}

/* ── 启动 ─────────────────────────────────── */
function init() {
  hydrateIcons();
  bindTree();
  bindDetail();
  bindOverview();
  bindProjectUI();
  bindGrill();
  bindRebuild();
  bindViewSwitch();
  bindSettings();
  const first = recent[0];
  openProject(first ? first.path : 'D:\\WORK\\shop-demo', first?.title);
  setView('detail');
}
document.addEventListener('DOMContentLoaded', init);