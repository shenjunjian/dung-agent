# duang.json 格式说明

`duang.json` 是 duang-agent 的**项目元数据文件**，保存在**每个被管理项目的根目录**（与根模块的 `AGENTS.md` 同级）。

它不是应用配置。应用级数据（最近项目列表、设置）另存于 `%APPDATA%/duang-agent/`，与本文件无关。

对应代码：`duang-agent-app/src/data/model.rs`（数据模型）、`store.rs`（读写）、`scan.rs`（扫描同步）。

## 事实源分工

| 事实 | 来源 |
| ---- | ---- |
| 模块的存在与嵌套 | 文件夹结构：含 `AGENTS.md` 的文件夹即模块 |
| 模块元数据（name、kind、deps、重建状态）| duang.json |
| 模块意图正文 | 各模块文件夹的 `AGENTS.md` |
| 概览画布视口 | duang.json 的 `viewport` |

打开项目时应用扫描文件夹并**增量同步** duang.json：

- 新文件夹（含 AGENTS.md）→ 新增模块条目，`name` 从 AGENTS.md 一级标题提取候选，`buildState` 为 `never`；
- 已有条目 → 保留用户确认过的 `name`/`kind`/`deps`/`buildState`/`lastBuild`，仅更新 `path`；
- 文件夹删除 → 移除条目，并清理其它模块 `deps` 中的悬空引用；
- 根模块始终存在（即使尚无 AGENTS.md），`path` 为 `"."`，`id` 为项目文件夹名。

## 顶层结构

```json
{
  "schemaVersion": "duang-agent/project@1",
  "modules": [ ... ],
  "viewport": { "x": 0.0, "y": 0.0, "zoom": 1.0 }
}
```

| 字段 | 类型 | 必填 | 默认值 | 说明 |
| ---- | ---- | ---- | ------ | ---- |
| `schemaVersion` | string | 是 | — | 固定为 `"duang-agent/project@1"` |
| `modules` | array | 否 | `[]` | 模块元数据列表，写盘时按 `id` 排序（保证 diff 稳定） |
| `viewport` | object | 否 | `{x:0, y:0, zoom:1}` | 概览画布视口；节点布局由树算法自动生成，不落盘 |

所有字段名使用 **camelCase**。

## modules[] 条目

| 字段 | 类型 | 必填 | 默认值 | 说明 |
| ---- | ---- | ---- | ------ | ---- |
| `id` | string | 是 | — | 模块 id，**严格等于文件夹名**。新建模块仅允许小写英文字母与下划线（`[a-z_]+`）；既有文件夹宽容读取（如 `shop-demo`） |
| `name` | string \| null | 否 | `null` | 显示名称（可中文），用于模块树与详情标题。缺失或空白时界面回退显示 `id` |
| `path` | string | 是 | — | 相对项目根的文件夹路径，`/` 分隔；`"."` 表示根模块。嵌套关系由路径层级决定（`ui_shell/login_page` 的父模块是 `ui_shell`） |
| `kind` | string | 否 | `"logic"` | 模块类型，见下表 |
| `deps` | string[] | 否 | `[]` | 本模块依赖的**上游模块 id**（使用方声明）。概览中箭头渲染为 提供方 → 使用方 |
| `buildState` | string | 否 | `"never"` | 重建状态，见下表 |
| `lastBuild` | number \| null | 否 | `null` | 上次重建**成功**完成时间（Unix 毫秒） |

### kind：模块类型（4 种）

| 值 | 界面显示 | 含义 |
| -- | -------- | ---- |
| `"root"` | 根模块 | 项目全局意图：目标、框架、交付、约束、UI 规范、ADR、术语表 |
| `"logic"` | 逻辑模块 | import/export 契约、数据结构与算法 |
| `"ui"` | UI 模块 | 界面意图；高保真存 `assets/`，静态 html 示例存 `ui/` |
| `"container"` | 容器模块 | 仅容纳子模块，**不允许有直接代码**；AGENTS.md 只需一级标题加一行「容器模块」 |

新模块的 kind 推断规则（已有记录则保留不覆盖）：

1. AGENTS.md 去掉标题后正文只有「容器模块」一行 → `container`；
2. 文件夹内有 `assets/` 或 `ui/` 子目录 → `ui`；
3. 否则 → `logic`。根模块固定为 `root`。

### buildState：重建状态（3 种）

| 值 | 界面显示 | 含义 | 何时进入 |
| -- | -------- | ---- | -------- |
| `"never"` | 未重建 | 从未重建过 | 扫描发现新模块 |
| `"outdated"` | 待重建 ⚠ | 意图已变更，代码待重建 | 保存 AGENTS.md 编辑、Grill 落盘；重建失败也回到此态 |
| `"fresh"` | 已重建 ✓ | 已按当前意图重建 | 重建成功（同时写 `lastBuild`） |

约定：

- **容器模块不参与重建**：保存意图不置 `outdated`，界面不显示重建状态、不提供 ReBuild 按钮；
- 「未保存 ●」是内存中的编辑状态，**不落盘**；
- 「重建中」不落盘（应用运行时状态）。

## viewport

| 字段 | 类型 | 默认值 | 说明 |
| ---- | ---- | ------ | ---- |
| `x` | number | `0.0` | 画布平移（像素） |
| `y` | number | `0.0` | 画布平移（像素） |
| `zoom` | number | `1.0` | 缩放比例 |

## 完整示例

```json
{
  "schemaVersion": "duang-agent/project@1",
  "modules": [
    {
      "id": "http_kit",
      "name": "HTTP 客户端",
      "path": "http_kit",
      "kind": "logic",
      "deps": [],
      "buildState": "fresh",
      "lastBuild": 1796352623282
    },
    {
      "id": "learn_app",
      "name": "学习应用",
      "path": ".",
      "kind": "root",
      "deps": [],
      "buildState": "fresh",
      "lastBuild": 1796352600000
    },
    {
      "id": "login_page",
      "name": "登录页",
      "path": "ui_shell/login_page",
      "kind": "ui",
      "deps": ["http_kit"],
      "buildState": "outdated",
      "lastBuild": null
    },
    {
      "id": "ui_shell",
      "name": "界面外壳",
      "path": "ui_shell",
      "kind": "container",
      "deps": [],
      "buildState": "never",
      "lastBuild": null
    }
  ],
  "viewport": { "x": -120.5, "y": 40.0, "zoom": 0.8 }
}
```

## 读写与兼容规则

- **原子写入**：先写 `duang.json.tmp` 再 rename，pretty JSON + 末尾换行，模块按 `id` 排序；
- **宽容读取**：缺省字段用上表默认值补齐；未知字段忽略；
- **旧格式迁移**：早期版本用 `isContainer: true` 标记容器。读取时自动迁移为 `kind: "container"` 并丢弃 `isContainer` 字段，下次保存即落成新格式；
- **解析失败**：文件损坏（非法 JSON）报错提示，不静默覆盖；文件不存在视为首次打开，扫描后生成；
- **git 提交**：Grill 收敛落盘时，duang.json 与模块 AGENTS.md 一起作为**意图文件**单独 commit，绝不夹带代码。