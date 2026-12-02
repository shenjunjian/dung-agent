---
name: duang-develop
description: duang-agent 开发规程：意图（AGENTS.md）先行、按模块重建。在本仓库规划或重建模块、修改 project.json 模块图、实现 grill me / codex 接入、把 ui/ 原型推进为正式实现时使用。
---

# duang-develop

本仓库用**意图编程**维护项目：每个模块的意图写在它的 `AGENTS.md` 里，AI 凭意图随时重建单个模块，代码是可再生的，意图才是资产。所有开发沿同一条链走：

**意图 → 代码 → 同步回写**

## 事实源

| 材料 | 位置 | 内容 |
| --- | --- | --- |
| 项目愿景与 UI 需求 | `README.md` | 模块两种类型、箭头方向、弹窗与 grill me 行为 |
| 模块图格式草案 | `ui/project.example.json` | `project.json` 的字段与示例模块（schema 仍为 `0.1-draft`） |
| 高保真参考 | `ui/主界面.png`、`ui/弹窗界面.png` | 手绘图，UI 模块的 `assets` 指向它们 |
| 全局意图 | 根目录 `AGENTS.md`（待建） | 目标、框架、交付物、启动命令、约束、UI 规范、ADR、术语表 |
| 模块契约 | 各模块文件夹 `AGENTS.md`（待建） | 依赖、import / export；UI 模块另含高保真与绑定 |

`ui/` 下其余文件是一次性评审原型：交互与文案可参考，代码搬进正式实现时按模块契约重写。正式实现的边界清单见 `ui/README.md` 末节。

## 开发流程

1. **定位模块。** 在 `project.json` 中找目标模块（尚无此文件时，以 `ui/project.example.json` 为蓝本创建）；读它的 `AGENTS.md`、根 `AGENTS.md` 的约束与术语表。要新建模块时，先分配唯一 `id` 与唯一 `path`，写入模块图，再建文件夹与 `AGENTS.md`。
   完成标准：能说出该模块的 `imports` / `exports` 和它在依赖图中的上下游。
2. **意图先行。** 本次改动若触及契约（新增导出、改变依赖、调整 UI 绑定），先改模块 `AGENTS.md`，再动代码；契约不变的重构直接改代码。
   完成标准：`AGENTS.md` 描述的输入输出覆盖了本次全部改动。
3. **实现。** 代码只落在该模块文件夹内；跨模块只经由对方 `exports` 的符号，依赖方向与图中箭头一致（`from` = 提供方 → `to` = 使用方）。UI 模块对照 `assets` 里的高保真图实现。
   完成标准：模块行为与其 `AGENTS.md` 逐条对得上。
4. **验证。** 按根 `AGENTS.md` 的 `constraints` 执行 lint / TypeScript / 测试；根文件尚未建立时，至少运行与改动直接相关的测试或最小可运行验证。
   完成标准：每项启用的约束都有通过的实际运行记录。
5. **同步回写。** 把实现中确定的契约变化写回模块 `AGENTS.md`，把模块增删与依赖变化写回 `project.json`（`modules[]` 与 `dependencies[]` 两处都要）。难以逆转的决策记入根 `AGENTS.md` 的 ADR（含被否决方案）。
   完成标准：模块图、各级 `AGENTS.md`、代码三者互相一致，凭意图可重建该模块。

## grill me 语义

实现或修改 grill me 相关模块时，行为以 `README.md` 为准：通过 `@openai/codex-sdk` 驱动本机 `codex-cli`，多轮追问直到弹窗表单可填写，结果直接保存到本机对应 `AGENTS.md` 并在界面显示。追问的收敛条件是"表单每个字段都有确定值"，而非轮数。

## 硬护栏

- 技术栈按 `README.md` 固定：Fastify 后台、`@openai/codex-sdk`、最近项目存浏览器 LocalStorage。更换任何一项先记 ADR 并征得用户同意。
- 依赖箭头始终从提供方指向使用方（ADR-003，见 `ui/project.example.json`）。
- 术语以根 `AGENTS.md` 术语表为准；未建表时用草案里的：模块（非"组件/页面"）、意图（非"需求池"）、画布（非"画板"）。