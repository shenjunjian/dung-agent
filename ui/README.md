# duang-agent UI 原型

> **这是用于评审的一次性静态原型，不是生产代码。** 它回答的是「根据 `../README.md` 与两张手绘图，这个工具应该长什么样、主要状态如何流转」。所有状态都在浏览器内存中；不会启动 Fastify、不会调用 `@openai/codex-sdk` / 本机 `codex-cli`、不会写 `AGENTS.md`，也不会写浏览器 LocalStorage。

## 打开方式

直接双击 `ui/index.html`，或在浏览器中打开：

```text
file:///D:/WORK/duang-agent/ui/index.html
```

无需安装依赖、构建或启动服务。若希望用本地静态服务器，也可在项目根目录运行：

```bash
python -m http.server 4173
# 浏览器打开 http://localhost:4173/ui/
```

页面字体优先使用 Google Fonts 的 IBM Plex Sans / JetBrains Mono；离线时自动回退到系统字体。所有功能图标为内置 SVG，不依赖图标包。

## 文件

| 文件 | 作用 |
| --- | --- |
| `index.html` | 主界面、详情面板、全局设置 / 模块设置 / 数据结构三个弹窗 |
| `styles.css` | 深色开发者工具设计 token、布局、响应式与减少动效规则 |
| `app.js` | 内存中的演示数据、渲染与全部交互 |
| `icons.js` | 内置 SVG 图标定义 |
| `project.example.json` | AI 设计的 `project.json` 格式草案，含完整示例模块与依赖 |
| `主界面.png` / `弹窗界面.png` | 原始手绘参考图，未改动 |

## 可点击的内容

- **左侧最近项目**：搜索、折叠 / 展开、点击切换项目、添加示例项目；无标题项目使用文件夹名作为标题。
- **顶栏**：项目名称与路径、模块 / 依赖计数、全局设置弹窗、保存后的状态反馈。
- **无限画布**：点阵背景、容器模块嵌套、模块卡片、依赖箭头（从提供方指向使用方）、选中高亮、平移、缩放、适应画布、图例。
- **模块详情**：点击模块查看唯一文件夹、父模块、依赖、`import`、`export`、高保真资源；可直接打开模块设置。
- **全局设置弹窗**：项目目标、架构 / 框架、交付产物、启动命令、约束、UI 规范、ADR、术语表；实时预览根目录 `AGENTS.md`。
- **模块设置弹窗**：名称、唯一 id / 路径、功能、类型、是否为 UI 模块、依赖模块、`import` / `export`、高保真描述、绑定变量 / 函数、资源路径；实时预览模块级 `AGENTS.md`。
- **grill me**：点击后逐步演示 AI 追问 → 用户回答 → 生成结果；也可自行输入补充约束。保存会显示「已写入本机」的模拟结果，并在界面上呈现结果。
- **数据结构**：查看随当前原型状态变化的 `project.json`，并可复制到剪贴板。
- **草稿编辑**：添加逻辑 / UI 模块、修改并保存模块、删除模块及子模块；所有改动只影响当前页面内存状态。

键盘：`Tab` 在控件间移动；画布聚焦后方向键平移、`+` / `-` 缩放、`0` 适应画布、`Enter` 打开选中模块；`/` 聚焦项目搜索；`Esc` 关闭弹窗。弹窗内保留焦点环与焦点循环，并支持取消 / 关闭。画布平移也可用工具栏按钮完成，不依赖拖拽手势。

## project.json 草案

`project.example.json` 是供评审的 AI 格式草案，不是运行时配置。核心约定：

```text
project                     项目 id / title / path / rootSpecFile
globalSpec                  项目目标、框架、交付物、启动命令、约束、UI 规范、ADR、术语表
modules[]                   每个模块的 id / path / kind / isUI / purpose
                            dependsOn / imports / exports / uiSpec / bindings / assets
                            parentId / layout
dependencies[]              from → to；箭头指向 to（使用方）
canvas                       world / viewport / direction / nesting
```

- `module.parentId` 指向容器模块；`root` 表示项目根结点。
- 每个模块有唯一 `id` 和唯一 `path`，并对应模块文件夹下的 `AGENTS.md`。
- 项目全局描述写入根目录 `AGENTS.md`；模块契约写入模块文件夹的 `AGENTS.md`。
- `from` 是依赖源 / 提供方，`to` 是使用方；与 README 中「逻辑模块画箭头指向调用它的 UI 模块」一致。
- 画布中的布局与视口只是可视化信息，和模块意图字段放在同一份 JSON 对象里。

## 与正式实现的边界

正式实现仍需做：

1. Fastify 后端与本机文件读写，把 `AGENTS.md` 和 `project.json` 真正保存 / 读取。
2. 浏览器 LocalStorage 保存最近项目。
3. 接入 `@openai/codex-sdk` 与本机 `codex-cli`，实现真实的 grill me 多轮追问、结果生成与显示。
4. 生产级无限画布：精确连线、碰撞 / 嵌套编辑、撤销、持久化、拖拽连线和性能优化。
5. 表单校验、错误处理、测试、真实路由与组件化实现。

当前原型的「保存」「删除」「AI 追问」「项目切换」只是用于确认 UI 状态和文案的演示；切换历史项目时画布仍展示同一组示例模块，以免原型误以为已经实现了多项目数据加载。
