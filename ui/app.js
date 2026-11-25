/* PROTOTYPE ONLY · 静态高保真可点击原型。状态存在内存，不连接真实 fastify / codex */
(() => {
  'use strict';

  const icon = window.PROTOTYPE_ICONS.render;
  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));
  const esc = (value) => String(value ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  const lines = (value) => String(value ?? '').split(/[,\n，]/).map((item) => item.trim()).filter(Boolean);
  const shortPath = (value) => String(value ?? '').replace(/^.*[\\/]/, '');

  const initialProjects = [
    { id: 'duang-agent', title: 'duang-agent', path: 'D:\\WORK\\duang-agent', status: '当前项目' },
    { id: 'atlas-console', title: 'Atlas Console', path: 'D:\\WORK\\atlas-console', status: '4 个模块待审核' },
    { id: 'billing-core', title: '', path: 'D:\\WORK\\billing-core', status: '最近打开' },
    { id: 'canvas-lab', title: 'Canvas Lab', path: 'D:\\WORK\\experiments\\canvas-lab', status: '昨天' }
  ];

  const initialGlobal = {
    title: 'duang-agent',
    goal: '用可审核的模块意图与无限画布，辅助 AI 按模块重建和维护编码项目。',
    framework: 'Fastify 后台 + 浏览器端无限画布；AI 能力计划接入 @openai/codex-sdk / 本机 codex-cli',
    deliverables: '项目 AGENTS.md、每个模块的 AGENTS.md、project.json 关系图、可交互画布 UI',
    startCommand: 'pnpm dev',
    constraints: 'lint: 需要\ntypescript: 需要\ntest: 需要\n注释: 按需，不强制',
    uiSpec: '桌面开发者工具；左侧最近项目可折叠；右侧顶栏 + 无限画布 + 详情面板；深浅两套语义色板。',
    adr: 'ADR-001 · 已接受：项目关系用单一 JSON 对象描述；否决：只扫描文件夹\nADR-002 · 已接受：全局意图写入根目录 AGENTS.md；否决：只存 LocalStorage\nADR-003 · 已接受：依赖箭头从提供方指向使用方；否决：无方向连线',
    glossary: '模块 | 组件、页面 | 模块有唯一 id、唯一文件夹和固定输入输出\n意图 | 需求池、备注 | 可被 AI 用来重建模块的规格\n画布 | 画板、白板 | 对应一个项目，也是根结点'
  };

  const initialModules = [
    { id: 'project-graph', name: '项目关系图', kind: 'logic', isUI: false, path: 'src/modules/project-graph', purpose: '读取与维护 project.json，提供项目、模块及依赖关系的唯一事实来源。', dependsOn: [], imports: [], exports: ['loadProjectGraph', 'saveProjectGraph', 'validateGraph'], uiSpec: '', bindings: [], assets: [], parentId: 'root', layout: { x: 60, y: 150, w: 250, h: 118 } },
    { id: 'agents-writer', name: 'AGENTS.md 同步', kind: 'logic', isUI: false, path: 'src/modules/agents-writer', purpose: '把全局描述与模块契约序列化到根目录或模块文件夹的 AGENTS.md。', dependsOn: ['project-graph'], imports: ['loadProjectGraph'], exports: ['writeRootSpec', 'writeModuleSpec'], uiSpec: '', bindings: [], assets: [], parentId: 'root', layout: { x: 60, y: 340, w: 250, h: 118 } },
    { id: 'workbench', name: '客户端工作台', kind: 'container', isUI: true, path: 'src/modules/workbench', purpose: '一级 UI 容器：承载最近项目、顶栏、无限画布及两类设置弹窗。', dependsOn: ['project-graph'], imports: ['loadProjectGraph'], exports: ['Workbench'], uiSpec: '左侧最近项目，右侧项目信息与无限画布。', bindings: [{ from: 'project-graph', symbols: ['loadProjectGraph'] }], assets: ['ui/主界面.png'], parentId: 'root', layout: { x: 390, y: 60, w: 700, h: 670 } },
    { id: 'canvas', name: '无限画布系统', kind: 'container', isUI: true, path: 'src/modules/workbench/canvas', purpose: '子容器：渲染嵌套模块、依赖箭头、平移缩放与选中状态。', dependsOn: ['project-graph'], imports: ['loadProjectGraph'], exports: ['CanvasViewport'], uiSpec: '点阵背景，容器可嵌套，箭头从提供方指向使用方。', bindings: [{ from: 'project-graph', symbols: ['loadProjectGraph'] }], assets: ['ui/主界面.png'], parentId: 'workbench', layout: { x: 430, y: 150, w: 600, h: 390 } },
    { id: 'canvas-view', name: '画布渲染', kind: 'ui', isUI: true, path: 'src/modules/workbench/canvas/view', purpose: '绘制模块卡片、容器边界与依赖箭头，处理点击与键盘操作。', dependsOn: ['canvas-state', 'project-graph'], imports: ['loadProjectGraph', 'subscribeCanvasState'], exports: ['renderNodes', 'renderEdges'], uiSpec: '高保真参考 ui/主界面.png；深色、高密度、可缩放。', bindings: [{ from: 'canvas-state', symbols: ['modules', 'edges', 'selectedModuleId'] }], assets: ['ui/主界面.png'], parentId: 'canvas', layout: { x: 465, y: 225, w: 240, h: 116 } },
    { id: 'canvas-state', name: '画布状态', kind: 'logic', isUI: false, path: 'src/modules/workbench/canvas/state', purpose: '维护模块、依赖、选择、缩放与平移状态，并向 UI 暴露稳定接口。', dependsOn: ['project-graph'], imports: ['loadProjectGraph'], exports: ['subscribeCanvasState', 'selectModule'], uiSpec: '', bindings: [], assets: [], parentId: 'canvas', layout: { x: 745, y: 225, w: 240, h: 116 } },
    { id: 'recent-projects', name: '最近项目', kind: 'ui', isUI: true, path: 'src/modules/workbench/recent-projects', purpose: '显示标题与路径；无标题时回退文件夹名；点击切换项目；支持折叠。', dependsOn: ['canvas-state'], imports: ['selectModule'], exports: ['RecentProjectsPanel'], uiSpec: '高保真参考 ui/主界面.png 左栏；项目来自 LocalStorage。', bindings: [{ from: 'canvas-state', symbols: ['projects', 'activeProjectId'] }], assets: ['ui/主界面.png'], parentId: 'canvas', layout: { x: 465, y: 385, w: 240, h: 116 } },
    { id: 'global-dialog', name: '全局设置弹窗', kind: 'ui', isUI: true, path: 'src/modules/workbench/global-dialog', purpose: '编辑项目目标、架构、交付物、启动命令、约束、UI 规范、ADR 与术语表。', dependsOn: ['agents-writer', 'grill'], imports: ['writeRootSpec', 'askUntilComplete'], exports: ['GlobalSettingsDialog'], uiSpec: '高保真参考 ui/弹窗界面.png 左侧。', bindings: [{ from: 'grill', symbols: ['askUntilComplete'] }], assets: ['ui/弹窗界面.png'], parentId: 'workbench', layout: { x: 465, y: 585, w: 240, h: 116 } },
    { id: 'module-dialog', name: '模块设置弹窗', kind: 'ui', isUI: true, path: 'src/modules/workbench/module-dialog', purpose: '编辑模块 id、路径、功能、依赖、UI 标记、资源路径与接口契约。', dependsOn: ['agents-writer', 'grill'], imports: ['writeModuleSpec', 'askUntilComplete'], exports: ['ModuleSettingsDialog'], uiSpec: '高保真参考 ui/弹窗界面.png 右侧；资源路径保存原型图等资料。', bindings: [{ from: 'grill', symbols: ['askUntilComplete'] }], assets: ['ui/弹窗界面.png'], parentId: 'workbench', layout: { x: 745, y: 585, w: 240, h: 116 } },
    { id: 'agent-service', name: '智能体服务', kind: 'container', isUI: false, path: 'src/modules/agent-service', purpose: '一级逻辑容器：封装 codex-cli 会话、grill me 追问与本机保存。', dependsOn: ['agents-writer'], imports: ['readModuleSpec'], exports: ['createAgentService'], uiSpec: '', bindings: [], assets: [], parentId: 'root', layout: { x: 1150, y: 95, w: 350, h: 560 } },
    { id: 'codex-session', name: 'Codex 会话', kind: 'logic', isUI: false, path: 'src/modules/agent-service/codex-session', purpose: '通过 @openai/codex-sdk 调用本机 codex-cli，维护多轮追问上下文。', dependsOn: [], imports: [], exports: ['startSession', 'sendPrompt'], uiSpec: '', bindings: [], assets: [], parentId: 'agent-service', layout: { x: 1185, y: 185, w: 280, h: 116 } },
    { id: 'grill', name: 'grill me 追问', kind: 'logic', isUI: false, path: 'src/modules/agent-service/grill', purpose: '持续追问直到表单可填写，并整理成 AGENTS.md 与 project.json 结果。', dependsOn: ['codex-session', 'agents-writer'], imports: ['startSession', 'sendPrompt'], exports: ['askUntilComplete', 'summarizeResult'], uiSpec: '', bindings: [], assets: [], parentId: 'agent-service', layout: { x: 1185, y: 350, w: 280, h: 116 } },
    { id: 'local-save', name: '本机保存', kind: 'logic', isUI: false, path: 'src/modules/agent-service/local-save', purpose: '把追问结果写入本机文件，向界面返回可展示的结果摘要。', dependsOn: ['grill', 'agents-writer'], imports: ['summarizeResult', 'writeRootSpec'], exports: ['persistResult', 'readResult'], uiSpec: '', bindings: [], assets: [], parentId: 'agent-service', layout: { x: 1185, y: 510, w: 280, h: 116 } },
    { id: 'fastify-api', name: 'Fastify API', kind: 'logic', isUI: false, path: 'src/modules/fastify-api', purpose: '为 UI 提供项目读取、模块保存与 AI 追问的后端接口。', dependsOn: ['project-graph', 'local-save'], imports: ['loadProjectGraph', 'persistResult'], exports: ['registerProjectRoutes'], uiSpec: '', bindings: [], assets: [], parentId: 'root', layout: { x: 720, y: 800, w: 280, h: 116 } }
  ];

  const initialDependencies = [
    { from: 'project-graph', to: 'canvas-state' }, { from: 'canvas-state', to: 'canvas-view' },
    { from: 'canvas-state', to: 'recent-projects' }, { from: 'project-graph', to: 'workbench' },
    { from: 'agents-writer', to: 'global-dialog' }, { from: 'agents-writer', to: 'module-dialog' },
    { from: 'codex-session', to: 'grill' }, { from: 'grill', to: 'global-dialog' },
    { from: 'grill', to: 'module-dialog' }, { from: 'local-save', to: 'fastify-api' },
    { from: 'fastify-api', to: 'canvas-view' }
  ];

  const state = {
    projects: structuredClone(initialProjects),
    activeProjectId: 'duang-agent',
    global: { ...initialGlobal },
    modules: structuredClone(initialModules),
    dependencies: structuredClone(initialDependencies),
    selectedModuleId: null,
    viewport: { x: 0, y: 0, zoom: 0.86 },
    inspectorOpen: true,
    savedGlobal: false,
    grill: { global: { index: 0, chat: [] }, module: { index: 0, chat: [] } },
    modal: null,
    lastFocused: null,
    toastTimer: null
  };

  const grillScripts = {
    global: [
      { question: '这个项目的目标是什么？请用一句话描述 AI 重建系统时要守住的结果。', answer: '用可审核的模块意图与无限画布，辅助 AI 按模块重建和维护编码项目。' },
      { question: '使用框架与交付产物分别是什么？启动命令需要单独固定吗？', answer: 'Fastify + 浏览器无限画布；交付 AGENTS.md、project.json 与可交互 UI；启动命令 pnpm dev。' },
      { question: '哪些约束不可协商？lint、TypeScript、测试、注释分别如何要求？', answer: 'lint / TypeScript / test 必须启用；注释按需，不强制。' },
      { question: '有没有难以逆转的架构决策，或影响很大的被否决方案？', answer: '已记录：单一 JSON 关系图、全局意图落 AGENTS.md、依赖箭头从提供方指向使用方。' },
      { question: '术语表里哪些词必须统一？哪些替代词要禁止？', answer: '统一使用“模块 / 意图 / 画布”，避免“组件 / 需求池 / 白板”。' }
    ],
    module: [
      { question: '这个模块唯一 id 与文件夹路径是什么？', answer: 'id 使用 kebab-case；每个 id 对应一个独立文件夹与模块级 AGENTS.md。' },
      { question: '它依赖哪些模块？import 与 export 的函数或对象分别叫什么？', answer: '依赖模块 id 列表固定；import / export 列出准确符号，供其它 UI 或逻辑模块调用。' },
      { question: '这是逻辑模块还是 UI 模块？若是 UI 模块，依赖哪些导入变量与函数？', answer: '逻辑模块放独立文件夹；UI 模块额外记录高保真描述、绑定变量 / 函数和原型资源路径。' },
      { question: '有没有原型图或其它资料需要保存？', answer: '保存 ui/主界面.png、ui/弹窗界面.png 等资源路径到模块级 AGENTS.md。' }
    ]
  };

  const kindMeta = {
    logic: { label: '逻辑模块', icon: 'logic' },
    ui: { label: 'UI 模块', icon: 'ui' },
    container: { label: '容器模块', icon: 'layers' }
  };

  function activeProject() {
    return state.projects.find((p) => p.id === state.activeProjectId) || state.projects[0];
  }

  function projectLabel(project) {
    return project.displayTitle || project.title || shortPath(project.path) || project.id;
  }

  function getModule(id) {
    return state.modules.find((m) => m.id === id);
  }

  function showToast(message) {
    const toast = $('#toast');
    toast.textContent = message;
    toast.hidden = false;
    toast.classList.add('visible');
    clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => {
      toast.classList.remove('visible');
      setTimeout(() => { toast.hidden = true; }, 220);
    }, 2800);
  }

  function injectIcons(root = document) {
    $$('[data-icon]', root).forEach((el) => {
      const name = el.dataset.icon;
      if (!el.dataset.iconRendered || el.dataset.iconName !== name) {
        el.insertAdjacentHTML('afterbegin', icon(name));
        el.dataset.iconRendered = 'true';
        el.dataset.iconName = name;
      }
    });
  }

  function renderProjects() {
    const query = $('#projectSearch').value.trim().toLowerCase();
    const list = $('#projectList');
    const visible = state.projects.filter((p) => !query || `${projectLabel(p)} ${p.path} ${p.id}`.toLowerCase().includes(query));
    list.innerHTML = visible.length ? visible.map((p) => `
      <button class="project-item ${p.id === state.activeProjectId ? 'active' : ''}" type="button" data-project-id="${esc(p.id)}" aria-current="${p.id === state.activeProjectId ? 'page' : 'false'}">
        <span class="project-icon" aria-hidden="true">${icon(p.id === state.activeProjectId ? 'layers' : 'folder')}</span>
        <span class="project-meta">
          <strong title="${esc(projectLabel(p))}">${esc(projectLabel(p))}</strong>
          <small title="${esc(p.path)}">${esc(p.path)}</small>
        </span>
        <span class="project-status" title="${esc(p.status)}">${esc(p.status)}</span>
      </button>`).join('') : '<div class="empty-list">没有匹配的项目</div>';
    $('#projectCount').textContent = `${state.projects.length} 个项目`;
  }

  function renderHeader() {
    const project = activeProject();
    $('#projectTitle').textContent = projectLabel(project);
    const pathEl = $('#projectPath');
    pathEl.textContent = project.path;
    pathEl.title = project.path;
    $('#moduleCount').textContent = state.modules.length;
    $('#dependencyCount').textContent = state.dependencies.length;
    $('#savedPill').hidden = !state.savedGlobal;
  }

  function renderNodes() {
    const nodes = $('#nodes');
    const sorted = [...state.modules].sort((a, b) => {
      const depthA = nestingDepth(a), depthB = nestingDepth(b);
      return depthA - depthB || a.layout.y - b.layout.y;
    });
    nodes.innerHTML = sorted.map((m) => {
      const meta = kindMeta[m.kind] || kindMeta.logic;
      const selected = m.id === state.selectedModuleId;
      const children = state.modules.filter((child) => child.parentId === m.id).length;
      const detail = m.isUI ? (m.uiSpec || 'UI 渲染 / 高保真资料') : `${(m.exports || []).slice(0, 2).join(', ') || '逻辑契约'}`;
      return `
        <div class="node node-${esc(m.kind)} ${selected ? 'selected' : ''} ${m.parentId !== 'root' ? 'nested' : ''}"
             style="left:${m.layout.x}px;top:${m.layout.y}px;width:${m.layout.w}px;height:${m.layout.h}px"
             data-module-id="${esc(m.id)}" role="button" tabindex="0"
             aria-label="${esc(m.name)}，${esc(meta.label)}${selected ? '，已选中' : ''}。按 Enter 打开模块设置。"
             aria-pressed="${selected ? 'true' : 'false'}">
          <div class="node-head">
            <span class="node-icon" aria-hidden="true">${icon(meta.icon)}</span>
            <span class="node-type">${esc(meta.label)}</span>
            ${children ? `<span class="node-children" title="${children} 个子模块">${children} 个子模块</span>` : ''}
          </div>
          <div class="node-title" title="${esc(m.name)}">${esc(m.name)}</div>
          <div class="node-detail" title="${esc(detail)}">${esc(detail)}</div>
          <div class="node-foot">
            <code>${esc(m.id)}</code>
            <span class="node-open" aria-hidden="true">${icon('arrow')}</span>
          </div>
        </div>`;
    }).join('');
  }

  function nestingDepth(module) {
    let depth = 0;
    let parentId = module.parentId;
    const seen = new Set([module.id]);
    while (parentId && parentId !== 'root' && !seen.has(parentId)) {
      seen.add(parentId);
      const parent = getModule(parentId);
      if (!parent) break;
      depth += 1;
      parentId = parent.parentId;
    }
    return depth;
  }

  function anchorPair(from, to) {
    const a = from.layout, b = to.layout;
    const ac = { x: a.x + a.w / 2, y: a.y + a.h / 2 };
    const bc = { x: b.x + b.w / 2, y: b.y + b.h / 2 };
    const dx = bc.x - ac.x, dy = bc.y - ac.y;
    let start, end, d;
    if (Math.abs(dx) >= Math.abs(dy)) {
      const sign = Math.sign(dx) || 1;
      start = { x: ac.x + sign * a.w / 2, y: ac.y };
      end = { x: bc.x - sign * b.w / 2, y: bc.y };
      const bend = Math.max(36, Math.abs(end.x - start.x) * 0.42);
      d = `M ${start.x} ${start.y} C ${start.x + sign * bend} ${start.y}, ${end.x - sign * bend} ${end.y}, ${end.x} ${end.y}`;
    } else {
      const sign = Math.sign(dy) || 1;
      start = { x: ac.x, y: ac.y + sign * a.h / 2 };
      end = { x: bc.x, y: bc.y - sign * b.h / 2 };
      const bend = Math.max(36, Math.abs(end.y - start.y) * 0.42);
      d = `M ${start.x} ${start.y} C ${start.x} ${start.y + sign * bend}, ${end.x} ${end.y - sign * bend}, ${end.x} ${end.y}`;
    }
    return d;
  }

  function renderEdges() {
    const svg = $('#edges');
    const width = 1600, height = 1000;
    svg.setAttribute('viewBox', `0 0 ${width} ${height}`);
    svg.setAttribute('width', width);
    svg.setAttribute('height', height);
    let defs = `<defs>
      <marker id="arrowhead" markerWidth="9" markerHeight="9" refX="8" refY="4.5" orient="auto" markerUnits="strokeWidth"><path d="M0 0 L9 4.5 L0 9 z" fill="#7dd3a5"/></marker>
      <marker id="arrowhead-strong" markerWidth="9" markerHeight="9" refX="8" refY="4.5" orient="auto" markerUnits="strokeWidth"><path d="M0 0 L9 4.5 L0 9 z" fill="#22c55e"/></marker>
    </defs>`;
    const paths = state.dependencies.map((dep) => {
      const from = getModule(dep.from), to = getModule(dep.to);
      if (!from || !to) return '';
      const highlighted = state.selectedModuleId === dep.from || state.selectedModuleId === dep.to;
      return `<path class="edge ${highlighted ? 'highlighted' : ''}" d="${anchorPair(from, to)}" marker-end="url(#${highlighted ? 'arrowhead-strong' : 'arrowhead'})"/>`;
    }).join('');
    svg.innerHTML = defs + paths;
  }

  function renderInspector() {
    const panel = $('#inspector');
    panel.hidden = !state.inspectorOpen;
    $('#toggleInspector').setAttribute('aria-pressed', String(state.inspectorOpen));
    const module = getModule(state.selectedModuleId);
    if (!module) {
      $('#inspectorTitle').textContent = '未选择模块';
      $('#inspectorBody').innerHTML = `<div class="empty-inspector">
          <span class="empty-glyph" aria-hidden="true">${icon('cursor')}</span>
          <p>点击画布中的模块，查看契约详情。</p>
          <button class="button button-secondary" id="inspectorOpenGlobal" type="button">查看全局描述</button>
        </div>`;
      return;
    }
    const meta = kindMeta[module.kind] || kindMeta.logic;
    const inputs = module.dependsOn.length ? module.dependsOn.map((id) => `<span class="token">${esc(id)}</span>`).join('') : '<span class="muted">无</span>';
    const imports = module.imports.length ? module.imports.map((x) => `<code>${esc(x)}</code>`).join('') : '<span class="muted">无</span>';
    const exports = module.exports.length ? module.exports.map((x) => `<code>${esc(x)}</code>`).join('') : '<span class="muted">无</span>';
    $('#inspectorTitle').textContent = module.name;
    $('#inspectorBody').innerHTML = `
      <div class="inspector-summary">
        <span class="module-badge ${esc(module.kind)}">${icon(meta.icon)} ${esc(meta.label)}</span>
        <code>${esc(module.id)}</code>
      </div>
      <p class="inspector-purpose">${esc(module.purpose || '尚未填写模块功能。')}</p>
      <dl class="detail-list">
        <div><dt>唯一文件夹</dt><dd class="path-value">${esc(module.path)}</dd></div>
        <div><dt>父模块</dt><dd>${esc(module.parentId === 'root' ? '项目根结点' : (getModule(module.parentId)?.name || module.parentId))}</dd></div>
        <div><dt>依赖模块</dt><dd class="token-row">${inputs}</dd></div>
        <div><dt>import</dt><dd class="code-row">${imports}</dd></div>
        <div><dt>export</dt><dd class="code-row">${exports}</dd></div>
        ${module.isUI ? `<div><dt>高保真 / 资源</dt><dd>${esc(module.uiSpec || '未填写')}<br>${(module.assets || []).map((a) => `<code>${esc(a)}</code>`).join('<br>') || '<span class="muted">无资源</span>'}</dd></div>` : ''}
      </dl>
      <button class="button button-primary full" id="editSelected" type="button">${icon('settings')} 打开模块设置</button>`;
  }

  function applyViewport() {
    const { x, y, zoom } = state.viewport;
    $('#canvasWorld').style.transform = `translate(${x}px, ${y}px) scale(${zoom})`;
    $('#zoomValue').textContent = `${Math.round(zoom * 100)}%`;
  }

  function setZoom(nextZoom, origin) {
    const viewportEl = $('#canvasViewport');
    const rect = viewportEl.getBoundingClientRect();
    const originX = origin ? origin.clientX - rect.left : rect.width / 2;
    const originY = origin ? origin.clientY - rect.top : rect.height / 2;
    const old = state.viewport.zoom;
    const zoom = Math.max(0.45, Math.min(1.6, Math.round(nextZoom * 100) / 100));
    const worldX = (originX - state.viewport.x) / old;
    const worldY = (originY - state.viewport.y) / old;
    state.viewport.zoom = zoom;
    state.viewport.x = originX - worldX * zoom;
    state.viewport.y = originY - worldY * zoom;
    applyViewport();
  }

  function fitCanvas() {
    state.viewport = { x: 0, y: 0, zoom: 0.86 };
    applyViewport();
    showToast('已适应画布：100% 内容视图');
  }

  function renderAll() {
    renderProjects();
    renderHeader();
    renderNodes();
    renderEdges();
    renderInspector();
    applyViewport();
    injectIcons();
  }

  function globalSpecText() {
    const g = state.global;
    return `# ${g.title || '未命名项目'} · 项目全局描述\n\n## 项目目标\n${g.goal || '（待填写）'}\n\n## 使用框架 / 项目架构\n${g.framework || '（待填写）'}\n\n## 交付产物\n${g.deliverables || '（待填写）'}\n\n## 启动命令\n${g.startCommand || '（待填写）'}\n\n## 约束\n${g.constraints || '（待填写）'}\n\n## UI 规范\n${g.uiSpec || '（待填写）'}\n\n## 架构决策记录（ADR）\n${g.adr || '（待填写）'}\n\n## 术语表\n${g.glossary || '（待填写）'}`;
  }

  function moduleSpecText(module) {
    if (!module) return '（未选择模块）';
    const bindings = (module.bindings || []).map((b) => `- ${b.from} · ${(b.symbols || []).join(', ')}`).join('\n') || '（无）';
    return `# ${module.name || module.id} · 模块意图\n\n## 唯一 id / 文件夹\n${module.id}\n${module.path}\n\n## 模块功能\n${module.purpose || '（待填写）'}\n\n## 模块类型\n${(kindMeta[module.kind] || kindMeta.logic).label} · ${module.isUI ? 'UI 模块' : '逻辑模块'}\n\n## 依赖模块\n${(module.dependsOn || []).join(', ') || '（无）'}\n\n## import\n${(module.imports || []).join(', ') || '（无）'}\n\n## export\n${(module.exports || []).join(', ') || '（无）'}\n\n## 高保真与绑定\n${module.uiSpec || '（无）'}\n${bindings}\n\n## 资源路径\n${(module.assets || []).join('\n') || '（无）'}`;
  }

  function fillGlobalForm() {
    $$('[data-global-field]').forEach((input) => { input.value = state.global[input.dataset.globalField] ?? ''; });
    $('#globalSpecPreview').textContent = globalSpecText();
  }

  function fillModuleForm(module) {
    if (!module) return;
    const values = {
      name: module.name, id: module.id, path: module.path, purpose: module.purpose,
      kind: module.kind, isUI: module.isUI, dependsOn: (module.dependsOn || []).join(', '),
      imports: (module.imports || []).join(', '), exports: (module.exports || []).join(', '),
      uiSpec: module.uiSpec || '',
      bindings: (module.bindings || []).map((b) => `${b.from} · ${(b.symbols || []).join(', ')}`).join('\n'),
      assets: (module.assets || []).join('\n')
    };
    $$('[data-module-field]').forEach((input) => {
      const key = input.dataset.moduleField;
      if (input.type === 'checkbox') input.checked = Boolean(values[key]);
      else input.value = values[key] ?? '';
    });
    $('#moduleModalTitle').textContent = `模块设置 · ${module.name}`;
    $('#moduleSpecPreview').textContent = moduleSpecText(module);
    resetChat('module');
  }

  function readGlobalForm() {
    $$('[data-global-field]').forEach((input) => { state.global[input.dataset.globalField] = input.value; });
    state.global.title = state.global.title || shortPath(activeProject().path);
    const project = activeProject();
    project.title = state.global.title;
    project.displayTitle = state.global.title || projectLabel(project);
    renderProjects();
    renderHeader();
    $('#globalSpecPreview').textContent = globalSpecText();
  }

  function readModuleForm() {
    const module = getModule(state.selectedModuleId);
    if (!module) return null;
    const raw = {};
    $$('[data-module-field]').forEach((input) => { raw[input.dataset.moduleField] = input.type === 'checkbox' ? input.checked : input.value; });
    const errors = [];
    if (!raw.id.trim()) errors.push('模块 id 不能为空');
    if (!raw.path.trim()) errors.push('模块路径不能为空');
    if (raw.id.trim() !== module.id && state.modules.some((m) => m.id === raw.id.trim())) errors.push('模块 id 已存在');
    if (errors.length) return { errors };
    const candidate = {
      ...module,
      name: raw.name.trim() || raw.id.trim(),
      id: raw.id.trim(),
      path: raw.path.trim(),
      purpose: raw.purpose.trim(),
      kind: raw.kind,
      isUI: raw.isUI,
      dependsOn: lines(raw.dependsOn),
      imports: lines(raw.imports),
      exports: lines(raw.exports),
      uiSpec: raw.uiSpec.trim(),
      bindings: raw.bindings.split('\n').map((line) => line.trim()).filter(Boolean).map((line) => {
        const [from, ...rest] = line.split(/[·:：]/);
        return { from: from.trim(), symbols: rest.join(' · ').split(',').map((x) => x.trim()).filter(Boolean) };
      }),
      assets: raw.assets.split('\n').map((line) => line.trim()).filter(Boolean)
    };
    if (candidate.kind === 'ui') candidate.isUI = true;
    if (candidate.isUI && candidate.kind === 'logic') candidate.kind = 'ui';
    $('#moduleSpecPreview').textContent = moduleSpecText(candidate);
    return { candidate };
  }

  function syncDependencies(module) {
    state.dependencies = state.dependencies.filter((d) => d.to !== module.id);
    module.dependsOn.forEach((from) => {
      if (getModule(from) && !state.dependencies.some((d) => d.from === from && d.to === module.id)) {
        state.dependencies.push({ from, to: module.id });
      }
    });
  }

  function commitModuleForm() {
    const result = readModuleForm();
    if (!result) return false;
    if (result.errors) {
      showToast(result.errors.join('；'));
      const invalid = $('#m-id');
      invalid.focus();
      return false;
    }
    const oldId = state.selectedModuleId;
    const candidate = result.candidate;
    if (oldId !== candidate.id) {
      state.modules.forEach((m) => {
        if (m.parentId === oldId) m.parentId = candidate.id;
        m.dependsOn = (m.dependsOn || []).map((id) => id === oldId ? candidate.id : id);
      });
      state.dependencies.forEach((d) => {
        if (d.from === oldId) d.from = candidate.id;
        if (d.to === oldId) d.to = candidate.id;
      });
    }
    const index = state.modules.findIndex((m) => m.id === oldId);
    state.modules[index] = candidate;
    state.selectedModuleId = candidate.id;
    syncDependencies(candidate);
    renderAll();
    showToast(`已模拟保存 ${candidate.name} 的 AGENTS.md 与 project.json`);
    return true;
  }

  function addModule(kind) {
    const id = `${kind}-module-${state.modules.length + 1}`;
    const y = 180 + (state.modules.length % 5) * 140;
    const module = {
      id, name: kind === 'ui' ? '新建 UI 模块' : '新建逻辑模块', kind, isUI: kind === 'ui',
      path: `src/modules/${id}`, purpose: '', dependsOn: [], imports: [], exports: [],
      uiSpec: kind === 'ui' ? '待补充高保真描述' : '', bindings: [], assets: [], parentId: 'root',
      layout: { x: 1600 - 300, y, w: 250, h: 116 }
    };
    state.modules.push(module);
    state.selectedModuleId = id;
    renderAll();
    openModal('module');
    showToast('已添加草稿模块；请在弹窗中补全 id、路径与契约');
  }

  function deleteCurrentModule() {
    const module = getModule(state.selectedModuleId);
    if (!module) return false;
    const childCount = state.modules.filter((m) => m.parentId === module.id).length;
    if (childCount && !window.confirm(`“${module.name}”含 ${childCount} 个子模块。原型会一并删除，确定继续？`)) return false;
    const removed = new Set([module.id]);
    let changed = true;
    while (changed) {
      changed = false;
      state.modules.forEach((m) => {
        if (!removed.has(m.id) && removed.has(m.parentId)) { removed.add(m.id); changed = true; }
      });
    }
    state.modules = state.modules.filter((m) => !removed.has(m.id));
    state.dependencies = state.dependencies.filter((d) => !removed.has(d.from) && !removed.has(d.to));
    state.modules.forEach((m) => { m.dependsOn = (m.dependsOn || []).filter((id) => !removed.has(id)); });
    state.selectedModuleId = null;
    renderAll();
    showToast(`已模拟删除 ${removed.size} 个模块`);
    return true;
  }

  function openModal(name) {
    state.lastFocused = document.activeElement;
    state.modal = name;
    $('#modalBackdrop').hidden = false;
    $('#globalModal').hidden = name !== 'global';
    $('#moduleModal').hidden = name !== 'module';
    $('#dataModal').hidden = name !== 'data';
    document.body.classList.add('modal-open');
    if (name === 'global') {
      fillGlobalForm();
      resetChat('global');
      setTimeout(() => $('#g-title')?.focus(), 0);
    } else if (name === 'module') {
      if (!getModule(state.selectedModuleId)) {
        state.selectedModuleId = state.modules[0]?.id || null;
        renderNodes();
        renderInspector();
      }
      fillModuleForm(getModule(state.selectedModuleId));
      setTimeout(() => $('#m-name')?.focus(), 0);
    } else {
      renderDataModal();
      setTimeout(() => $('#copyData')?.focus(), 0);
    }
  }

  function closeModal() {
    $('#modalBackdrop').hidden = true;
    $$('.modal').forEach((modal) => { modal.hidden = true; });
    document.body.classList.remove('modal-open');
    state.modal = null;
    if (state.lastFocused && state.lastFocused.isConnected) state.lastFocused.focus();
  }

  function renderDataModal() {
    const data = {
      schemaVersion: 'duang-agent/project-graph@0.1-draft',
      project: { ...activeProject(), rootSpecFile: 'AGENTS.md' },
      globalSpec: { ...state.global, generatedBy: '原型内存状态' },
      modules: state.modules,
      dependencies: state.dependencies,
      canvas: { direction: 'from = 提供方；to = 使用方；箭头指向 to', nesting: 'parentId 指向容器', viewport: state.viewport }
    };
    $('#dataCode').textContent = JSON.stringify(data, null, 2);
    const outline = [
      ['root', '项目根结点', activeProject().path],
      ['globalSpec', '项目全局描述', 'AGENTS.md'],
      ['modules', `${state.modules.length} 个模块`, 'id / path / kind / imports / exports / parentId / layout'],
      ['dependencies', `${state.dependencies.length} 条依赖`, 'from → to（提供方 → 使用方）'],
      ['canvas', '无限画布', 'viewport / nesting / direction']
    ];
    $('#dataOutline').innerHTML = outline.map(([key, title, note]) => `
      <button class="outline-item" type="button" data-outline-key="${esc(key)}">
        <span>${icon('grid')}</span><span><strong>${esc(key)}</strong><small>${esc(title)} · ${esc(note)}</small></span>
      </button>`).join('');
    injectIcons($('#dataOutline'));
  }

  function resetChat(type) {
    const grill = state.grill[type];
    grill.index = 0;
    grill.chat = [{ role: 'ai', text: type === 'global' ? '我会逐项追问项目目标、架构、约束、ADR 与术语表，然后生成根目录 AGENTS.md。' : '我会追问模块 id、路径、输入输出、依赖和高保真资料，然后生成模块级 AGENTS.md。' }];
    renderChat(type);
    const step = type === 'global' ? $('#globalGrillStep') : $('#moduleGrillStep');
    step.textContent = '准备就绪';
  }

  function renderChat(type) {
    const el = type === 'global' ? $('#globalChat') : $('#moduleChat');
    el.innerHTML = state.grill[type].chat.map((msg) => `
      <div class="chat-bubble ${msg.role}">
        <span class="chat-avatar" aria-hidden="true">${icon(msg.role === 'ai' ? 'ai' : 'cursor')}</span>
        <p>${esc(msg.text)}</p>
      </div>`).join('');
    el.scrollTop = el.scrollHeight;
  }

  function pushChat(type, role, text) {
    state.grill[type].chat.push({ role, text });
    renderChat(type);
  }

  function grillStep(type) {
    const grill = state.grill[type];
    const script = grillScripts[type];
    if (grill.index >= script.length) {
      pushChat(type, 'ai', '信息已足够。已生成可预览的 AGENTS.md 结果；点击「保存」会模拟写入本机并把结果显示在界面上。');
      const step = type === 'global' ? $('#globalGrillStep') : $('#moduleGrillStep');
      step.textContent = '追问完成 · 结果已生成';
      showToast('AI 模拟追问完成，结果已生成');
      if (type === 'global') $('#globalSpecPreview').textContent = globalSpecText();
      else $('#moduleSpecPreview').textContent = moduleSpecText(getModule(state.selectedModuleId));
      return;
    }
    const item = script[grill.index];
    pushChat(type, 'ai', `第 ${grill.index + 1}/${script.length} 问：${item.question}`);
    pushChat(type, 'user', item.answer);
    grill.index += 1;
    const step = type === 'global' ? $('#globalGrillStep') : $('#moduleGrillStep');
    step.textContent = `${grill.index}/${script.length} 项已确认`;
    if (grill.index === script.length) grillStep(type);
  }

  function sendChat(type) {
    const input = type === 'global' ? $('#globalGrillInput') : $('#moduleGrillInput');
    const value = input.value.trim();
    if (!value) { input.focus(); return; }
    pushChat(type, 'user', value);
    input.value = '';
    pushChat(type, 'ai', '已记录这条补充约束，并合并到 AGENTS.md 预览。');
  }

  function modalFocusTrap(event) {
    if (event.key !== 'Tab' || !state.modal) return;
    const active = state.modal === 'global' ? $('#globalModal') : state.modal === 'module' ? $('#moduleModal') : $('#dataModal');
    const focusables = $$('a[href], button:not([disabled]), input:not([disabled]), textarea:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])', active)
      .filter((el) => el.offsetParent !== null && !el.hidden);
    if (!focusables.length) return;
    const first = focusables[0], last = focusables[focusables.length - 1];
    if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
    else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
  }

  function bindEvents() {
    $('#sidebarCollapse').addEventListener('click', () => {
      $('#sidebar').hidden = true;
      $('#rail').hidden = false;
      $('#sidebarExpand').focus();
    });
    $('#sidebarExpand').addEventListener('click', () => {
      $('#sidebar').hidden = false;
      $('#rail').hidden = true;
      $('#sidebarCollapse').setAttribute('aria-expanded', 'true');
      $('#sidebarCollapse').focus();
    });
    $('#projectSearch').addEventListener('input', renderProjects);
    $('#projectList').addEventListener('click', (event) => {
      const button = event.target.closest('[data-project-id]');
      if (!button) return;
      state.activeProjectId = button.dataset.projectId;
      state.global = { ...initialGlobal, title: projectLabel(activeProject()) };
      state.savedGlobal = false;
      state.selectedModuleId = null;
      renderAll();
      showToast(`已切换到 ${projectLabel(activeProject())}（画布数据为同一原型示例）`);
    });
    $('#addProject').addEventListener('click', () => {
      const count = state.projects.length + 1;
      state.projects.unshift({ id: `prototype-${count}`, title: '', path: `D:\\WORK\\untitled-project-${count}`, status: '新建项目' });
      renderProjects();
      showToast('已添加一个示例项目；最近项目在生产版本来自 LocalStorage');
    });
    $('#openGlobal').addEventListener('click', () => openModal('global'));
    $('#inspectorOpenGlobal')?.addEventListener('click', () => openModal('global'));
    $$('.modal-close, .modal-cancel').forEach((button) => button.addEventListener('click', closeModal));
    $('#modalBackdrop').addEventListener('mousedown', (event) => { if (event.target === $('#modalBackdrop')) closeModal(); });

    $('#toggleInspector').addEventListener('click', () => {
      state.inspectorOpen = !state.inspectorOpen;
      renderInspector();
    });
    $('#closeInspector').addEventListener('click', () => { state.inspectorOpen = false; renderInspector(); });
    $('#inspectorBody').addEventListener('click', (event) => {
      if (event.target.closest('#editSelected')) openModal('module');
      if (event.target.closest('#inspectorOpenGlobal')) openModal('global');
    });
    $('#nodes').addEventListener('click', (event) => {
      const node = event.target.closest('[data-module-id]');
      if (!node) return;
      state.selectedModuleId = node.dataset.moduleId;
      state.inspectorOpen = true;
      renderNodes();
      renderEdges();
      renderInspector();
    });
    $('#nodes').addEventListener('dblclick', (event) => {
      const node = event.target.closest('[data-module-id]');
      if (node) openModal('module');
    });
    $('#nodes').addEventListener('keydown', (event) => {
      const node = event.target.closest('[data-module-id]');
      if (!node) return;
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        state.selectedModuleId = node.dataset.moduleId;
        renderNodes();
        renderEdges();
        renderInspector();
        openModal('module');
      }
    });

    $('#addLogic').addEventListener('click', () => addModule('logic'));
    $('#addUi').addEventListener('click', () => addModule('ui'));
    $('#zoomIn').addEventListener('click', () => setZoom(state.viewport.zoom + 0.1));
    $('#zoomOut').addEventListener('click', () => setZoom(state.viewport.zoom - 0.1));
    $('#zoomReset').addEventListener('click', fitCanvas);
    $('#showData').addEventListener('click', () => openModal('data'));
    $('#copyData').addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText($('#dataCode').textContent);
        showToast('project.json 草案已复制到剪贴板');
      } catch {
        showToast('浏览器阻止了剪贴板；可从代码区域手动复制');
      }
    });
    $('#dataOutline').addEventListener('click', (event) => {
      const item = event.target.closest('[data-outline-key]');
      if (!item) return;
      showToast(`${item.dataset.outlineKey}：右侧 JSON 已包含完整结构`);
    });

    const viewport = $('#canvasViewport');
    viewport.addEventListener('wheel', (event) => {
      event.preventDefault();
      if (event.ctrlKey || event.metaKey) setZoom(state.viewport.zoom + (event.deltaY < 0 ? 0.08 : -0.08), event);
      else { state.viewport.x -= event.deltaX; state.viewport.y -= event.deltaY; applyViewport(); }
    }, { passive: false });
    let pan = null;
    viewport.addEventListener('pointerdown', (event) => {
      if (event.target.closest('.node') || event.target.closest('.canvas-toolbar') || event.target.closest('.inspector')) return;
      pan = { id: event.pointerId, x: event.clientX, y: event.clientY, originX: state.viewport.x, originY: state.viewport.y };
      viewport.setPointerCapture(event.pointerId);
      viewport.classList.add('dragging');
    });
    viewport.addEventListener('pointermove', (event) => {
      if (!pan || pan.id !== event.pointerId) return;
      state.viewport.x = pan.originX + event.clientX - pan.x;
      state.viewport.y = pan.originY + event.clientY - pan.y;
      applyViewport();
    });
    const endPan = (event) => {
      if (!pan || pan.id !== event.pointerId) return;
      pan = null;
      viewport.classList.remove('dragging');
    };
    viewport.addEventListener('pointerup', endPan);
    viewport.addEventListener('pointercancel', endPan);
    viewport.addEventListener('keydown', (event) => {
      const step = event.shiftKey ? 80 : 32;
      const deltas = { ArrowLeft: [step, 0], ArrowRight: [-step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] };
      if (deltas[event.key]) {
        event.preventDefault();
        state.viewport.x += deltas[event.key][0];
        state.viewport.y += deltas[event.key][1];
        applyViewport();
      } else if (event.key === '+' || event.key === '=') { event.preventDefault(); setZoom(state.viewport.zoom + 0.1); }
      else if (event.key === '-' || event.key === '_') { event.preventDefault(); setZoom(state.viewport.zoom - 0.1); }
      else if (event.key === '0') { event.preventDefault(); fitCanvas(); }
      else if (event.key === 'Enter' && state.selectedModuleId) { event.preventDefault(); openModal('module'); }
    });

    $$('[data-global-field]').forEach((input) => input.addEventListener('input', readGlobalForm));
    $$('[data-module-field]').forEach((input) => input.addEventListener('input', () => {
      const result = readModuleForm();
      if (result?.candidate) $('#moduleSpecPreview').textContent = moduleSpecText(result.candidate);
    }));
    $('#saveGlobal').addEventListener('click', () => {
      readGlobalForm();
      state.savedGlobal = true;
      renderHeader();
      $('#globalSaveNote').textContent = '模拟结果：已写入根目录 AGENTS.md，并显示在顶部状态';
      $('#savedPill').hidden = false;
      showToast('已模拟保存全局描述到本机');
    });
    $('#saveModule').addEventListener('click', () => {
      if (commitModuleForm()) {
        $('#moduleSaveNote').textContent = '模拟结果：已写入模块 AGENTS.md，并更新 project.json';
        closeModal();
      }
    });
    $('#deleteModule').addEventListener('click', () => { if (deleteCurrentModule()) closeModal(); });
    $('#globalGrill').addEventListener('click', () => grillStep('global'));
    $('#moduleGrill').addEventListener('click', () => grillStep('module'));
    $('#globalGrillSend').addEventListener('click', () => sendChat('global'));
    $('#moduleGrillSend').addEventListener('click', () => sendChat('module'));
    $('#globalGrillInput').addEventListener('keydown', (event) => { if (event.key === 'Enter') sendChat('global'); });
    $('#moduleGrillInput').addEventListener('keydown', (event) => { if (event.key === 'Enter') sendChat('module'); });

    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && state.modal) { event.preventDefault(); closeModal(); return; }
      modalFocusTrap(event);
      const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName || '') || document.activeElement?.isContentEditable;
      if (state.modal || typing) return;
      if (event.key === '/') { event.preventDefault(); $('#projectSearch').focus(); }
    });
  }

  injectIcons();
  bindEvents();
  renderAll();
})();
