//! Grill Me：意图拷问的提示词模板与收敛标记解析。
//!
//! 多轮对话由智能体会话驱动；本模块提供：
//! - 四类模块（root / logic / ui / container）的追问清单模板，均含「确认模块名称」；
//! - 新建草稿模块的追问模板（额外确认模块 id，收敛输出 MODULE_ID 行）；
//! - 命令 AI 自行落盘的步骤（会话可写：建文件夹 → 写 AGENTS.md → 更新 duang.json
//!   → 仅意图文件 commit），见 ADR-0005；
//! - 收敛标记（MODULE_NAME / MODULE_ID）与正文的解析。

use crate::data::{is_valid_new_id, ModuleKind};

/// 组装发给 codex 的 grill 提示词：追问规则 + 当前模块 AGENTS.md + 用户新对话。
///
/// 收敛条件是「清单每个字段都有确定值」，而非轮数。
/// 技能包（duang-develop-skill）整理完成后经 `skill_text` 注入替换内置模板。
/// `new_parent` 为 Some 时表示新建草稿模块：id 尚未确定（`id` 只是占位），
/// 需要向用户确认新 id，文件夹将创建在父路径下，收敛时额外输出 `MODULE_ID:` 行。
pub fn build_grill_prompt(
    kind: ModuleKind,
    id: &str,
    name: Option<&str>,
    current_spec: &str,
    user_message: &str,
    skill_text: Option<&str>,
    new_parent: Option<&str>,
) -> String {
    let checklist = match kind {
        ModuleKind::Root => ROOT_CHECKLIST,
        ModuleKind::Logic => LOGIC_CHECKLIST,
        ModuleKind::Ui => UI_CHECKLIST,
        ModuleKind::Container => CONTAINER_CHECKLIST,
    };
    let rules = skill_text.unwrap_or(checklist);
    let name_line = name.unwrap_or("（尚未确定，需要向用户确认）");
    let (module_section, id_checklist, converge_lines, write_steps) = match new_parent {
        Some(parent) => (
            format!(
                "- 模块 id：占位 `{id}`（尚未确定）。必须向用户确认新模块 id：仅小写英文字母与下划线（[a-z_]+），\n\
                 id 严格等于文件夹名，不得与项目中既有模块重复。\n\
                 - 父模块路径：`{parent}`（新模块文件夹将创建在该路径下；`.` 表示项目根）。确认后文件夹路径 = 父路径 + id。\n\
                 - 模块名称（显示名）：{name_line}"
            ),
            "\n- 确认模块 id：仅小写英文字母与下划线（[a-z_]+），严格等于文件夹名，不得与既有模块重复。",
            "`MODULE_NAME: <确认后的模块名称>`\n`MODULE_ID: <确认后的模块 id>`",
            format!(
                "这是新建模块：先在父路径 `{parent}` 下创建以确认 id 命名的文件夹\
                 （`.` 表示项目根，即直接在项目根下建），文件夹名必须严格等于 id。"
            ),
        ),
        None => (
            format!(
                "- 模块 id：`{id}`（严格等于文件夹名）\n\
                 - 模块名称（显示名）：{name_line}"
            ),
            "",
            "`MODULE_NAME: <确认后的模块名称>`",
            format!("模块文件夹已存在（id `{id}`），直接写入，不要另建目录。"),
        ),
    };
    format!(
        "你是 duang-agent 的意图拷问助手（Grill Me）。目标：通过多轮追问把模块意图钉死，\n\
         直到追问清单中每个字段都有确定值。一次只问最关键的 1-2 个问题，不要替用户假设答案。\n\
         当前工作目录就是项目根，你有该项目工作区的写权限。\n\n\
         ## 当前模块\n{module_section}\n\n\
         ## 追问清单{id_checklist}\n{rules}\n\n\
         ## 当前 AGENTS.md\n```markdown\n{current_spec}\n```\n\n\
         ## 用户的新对话\n{user_message}\n\n\
         ## 收敛后必须自己落盘（不要只输出内容就结束）\n\
         当清单全部字段确定后，由你直接写盘完成落盘，步骤：\n\
         1. {write_steps}\n\
         2. 把完整的新 AGENTS.md 写入该模块文件夹的 `AGENTS.md`（覆盖旧内容）。\n\
         3. 更新项目根 `duang.json`：先读取现有内容，再登记/更新该模块的\n\
            `id`、`name`（显示名）、`path`、`kind`；非容器模块的 `buildState` 置为\n\
            `outdated`（意图已变更、待重建），容器模块保持 `never`。\n\
            必须保留文件中其它模块与既有字段，不要整体重写丢失信息。\n\
         4. 若项目是 git 仓库，只提交意图文件（该模块 `AGENTS.md` 与根 `duang.json`），\n\
            用 pathspec 限定范围，**绝不夹带任何代码文件**；不是 git 仓库则跳过提交，不要 git init。\n\
         5. 落盘完成后，在回复末尾单独各占一行输出：\n\
         {converge_lines}\n\
         模块名称必须是易读的显示名（可中文），与 id 区分。\n\
         这两行是落盘完成的信号，应用据此刷新模块树；**没有真正写盘就不要输出它们**。\n\n\
         ## 写盘方式（重要，避免浪费整轮在工具上）\n\
         - 优先用你的原生文件写入/编辑能力直接写文件，不要用 shell 里的 `apply_patch`：\n\
           它在 Windows PowerShell 下常被拒绝执行或因引号转义失败（实测教训）。\n\
         - 必须用 shell 时，一次只写一个文件，避免嵌套引号与 here-doc；\n\
           写 JSON 用「读原文 → 生成完整新内容 → 整体覆盖写入」，不要做脆弱的上下文匹配补丁。\n\
         - 同一种方式失败最多再换一次思路；仍不行就如实说明卡在哪，不要反复重试耗尽本轮。\n\
         - 三个产物（文件夹、AGENTS.md、duang.json）缺一不可，只写其中一个不算落盘完成。\n"
    )
}

/// 新建草稿模块的空白意图模板（仅内存展示，落盘前不写文件）。
/// 骨架遵循 duang-develop skill 的 AGENTS.md 格式，内容待 Grill 补全。
pub fn blank_spec(kind: ModuleKind, id: &str) -> String {
    match kind {
        ModuleKind::Container => format!("# {id}\n\n容器模块\n\n## 其它\n\n（待 Grill Me 补全）\n"),
        ModuleKind::Ui => format!(
            "# {id}\n\n## 模块目标\n\n（待 Grill Me 补全）\n\n\
             ## 模块高保真（如果有的话）\n\n\
             ## 静态HTML示例（如果有的话）\n\n\
             ## 依赖模块的说明\n\n\
             ## 界面绑定对象和绑定函数的说明\n\n\
             ## 其它\n"
        ),
        ModuleKind::Root => format!(
            "# {id}\n\n## 项目目标\n\n（待 Grill Me 补全）\n\n\
             ## 架构与框架\n\n## 交付产物与启动\n\n## 约束\n\n\
             ## 架构决策记录（ADR）\n\n## 术语表\n\n## 其它\n"
        ),
        ModuleKind::Logic => format!(
            "# {id}\n\n## 模块目标\n\n（待 Grill Me 补全）\n\n\
             ## 模块的数据结构和算法说明\n\n\
             ## 导出对象和导出函数的声明\n\n\
             ## 依赖模块的说明\n\n\
             ## 其它\n"
        ),
    }
}

const ROOT_CHECKLIST: &str = "\
- 确认模块名称：易读的显示名（可中文），用于模块树展示；与项目文件夹名区分。
- 项目目标：一句话说明项目要解决什么问题。
- 使用框架：语言、框架、组件库及版本倾向。
- 交付产物：构建后交付什么（dist、可执行文件、库…）。
- 启动命令：开发与交付的启动命令。
- 约束：是否需要 lint、TypeScript、测试、注释，各自的标准。
- UI 规范：布局、设计 token、交互约定（无 UI 则明确说无）。
- 架构决策记录（ADR）：难以逆转的决策、被否决或替代方案影响很大的决策。
- 术语表：允许使用的术语和替代使用的术语。
- 其它：用户的其它要求。";

const LOGIC_CHECKLIST: &str = "\
- 确认模块名称：易读的显示名（可中文），用于模块树展示；与模块 id（文件夹名）区分。
- 模块职责边界：这个模块做什么、不做什么。
- export：对外提供哪些变量和函数，各自的签名、输入输出与语义。
- import：依赖哪些其它模块的哪些符号（箭头方向：提供方 → 本模块）。
- 内部数据结构：核心类型、字段与不变量。
- 逻辑算法：关键算法步骤、边界条件与错误处理。
- 验证方式：单测覆盖哪些行为。";

const UI_CHECKLIST: &str = "\
- 确认模块名称：易读的显示名（可中文），用于模块树展示；与模块 id（文件夹名）区分。
- 模块职责边界：这个界面渲染什么、不做什么。
- 高保真：是否有高保真图；有则保存在模块文件夹/assets 中，列出文件。
- 静态 html 示例：用户是否要求先生成静态 html；是则保存在模块文件夹/ui 中（通常用 ui-ux-pro-max skill 生成）。
- 依赖的逻辑模块：调用哪些逻辑模块的哪些变量或函数（箭头方向：逻辑模块 → 本模块）。
- 交互与状态：关键交互流程、加载/空/错误状态。
- UI 规范遵循：与根模块 UI 规范的一致性。";

const CONTAINER_CHECKLIST: &str = "\
- 确认模块名称：易读的显示名（可中文），用于模块树展示；与模块 id（文件夹名）区分。
- 容器职责：本模块仅容纳子模块，自身不允许有直接代码。
- 子模块规划：打算容纳哪些子模块、各自类型与职责边界（内容多时建议拆分）。
- 收敛后的 AGENTS.md 只需一级标题（模块 id）加一行「容器模块」，不要写开发任务。";

/// 从收敛输出中提取确认后的模块名称（`MODULE_NAME: xxx` 行）。
pub fn extract_confirmed_name(output: &str) -> Option<String> {
    extract_marker(output, "MODULE_NAME:")
}

/// 从收敛输出中提取确认后的新模块 id（`MODULE_ID: xxx` 行，仅新建草稿）。
/// 非法 id（含大写、数字、连字符等）视为未确认，返回 None。
pub fn extract_confirmed_id(output: &str) -> Option<String> {
    extract_marker(output, "MODULE_ID:").filter(|id| is_valid_new_id(id))
}

fn extract_marker(output: &str, marker: &str) -> Option<String> {
    output.lines().rev().find_map(|line| {
        let value = line.trim().strip_prefix(marker)?.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// 从收敛输出中提取新 AGENTS.md 正文：
/// 优先取 ```markdown 围栏代码块；否则取全文去掉 MODULE_NAME / MODULE_ID 标记行。
pub fn extract_final_spec(output: &str) -> String {
    if let Some(start) = output.find("```markdown") {
        let body_start = start + "```markdown".len();
        if let Some(rel_end) = output[body_start..].find("```") {
            return output[body_start..body_start + rel_end].trim().to_string();
        }
    }
    output
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with("MODULE_NAME:") && !t.starts_with("MODULE_ID:")
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_asks_for_module_name() {
        for kind in [ModuleKind::Root, ModuleKind::Logic, ModuleKind::Ui, ModuleKind::Container] {
            let prompt = build_grill_prompt(kind, "learn_app", None, "# 旧意图", "做个学习应用", None, None);
            assert!(prompt.contains("确认模块名称"), "{kind:?} 缺少名称确认");
            assert!(prompt.contains("learn_app"));
            assert!(prompt.contains("做个学习应用"));
            assert!(prompt.contains("MODULE_NAME:"));
            // 既有模块不要求确认 id，也不输出 MODULE_ID。
            assert!(!prompt.contains("MODULE_ID:"));
        }
    }

    #[test]
    fn kind_specific_fields_present() {
        let root = build_grill_prompt(ModuleKind::Root, "p", None, "", "", None, None);
        assert!(root.contains("架构决策记录"));
        assert!(root.contains("术语表"));
        let logic = build_grill_prompt(ModuleKind::Logic, "m", None, "", "", None, None);
        assert!(logic.contains("export"));
        assert!(logic.contains("内部数据结构"));
        let ui = build_grill_prompt(ModuleKind::Ui, "m", None, "", "", None, None);
        assert!(ui.contains("高保真"));
        assert!(ui.contains("ui-ux-pro-max"));
        assert!(ui.contains("assets"));
        let container = build_grill_prompt(ModuleKind::Container, "m", None, "", "", None, None);
        assert!(container.contains("不允许有直接代码"));
        assert!(container.contains("容器模块"));
    }

    #[test]
    fn prompt_orders_ai_to_persist_intent_itself() {
        // 落盘由 AI 直接完成（会话可写）：必须明确要求写 AGENTS.md、
        // 更新 duang.json、只提交意图文件，并以标记行作为落盘完成信号。
        for new_parent in [None, Some(".")] {
            let prompt = build_grill_prompt(
                ModuleKind::Container, "m", None, "", "", None, new_parent,
            );
            assert!(prompt.contains("写权限"), "应告知有写权限");
            assert!(prompt.contains("必须自己落盘"));
            assert!(prompt.contains("AGENTS.md"));
            assert!(prompt.contains("duang.json"));
            assert!(prompt.contains("buildState"));
            assert!(prompt.contains("绝不夹带任何代码文件"));
            assert!(prompt.contains("不要 git init"));
            assert!(prompt.contains("没有真正写盘就不要输出它们"));
        }
        // 新建草稿要先建文件夹；既有模块不得另建目录。
        let draft = build_grill_prompt(
            ModuleKind::Container, "new_container_1", None, "", "", None, Some("ui_shell"),
        );
        assert!(draft.contains("这是新建模块"));
        assert!(draft.contains("文件夹名必须严格等于 id"));
        let existing = build_grill_prompt(
            ModuleKind::Logic, "http_kit", None, "", "", None, None,
        );
        assert!(existing.contains("模块文件夹已存在"));
        assert!(existing.contains("不要另建目录"));
    }

    #[test]
    fn skill_text_replaces_builtin_checklist() {
        let prompt = build_grill_prompt(
            ModuleKind::Logic, "m", Some("名称"), "", "", Some("自定义技能包规则"), None,
        );
        assert!(prompt.contains("自定义技能包规则"));
        assert!(!prompt.contains("内部数据结构"));
        assert!(prompt.contains("名称"));
    }

    #[test]
    fn draft_prompt_asks_for_id_and_outputs_module_id() {
        let prompt = build_grill_prompt(
            ModuleKind::Logic, "new_logic_1", None, "", "新建模块", None, Some("ui_shell"),
        );
        assert!(prompt.contains("确认模块 id"));
        assert!(prompt.contains("[a-z_]+"));
        assert!(prompt.contains("ui_shell"));
        assert!(prompt.contains("MODULE_ID:"));
        assert!(prompt.contains("MODULE_NAME:"));
        // 根下新建：父路径为 "."。
        let at_root = build_grill_prompt(
            ModuleKind::Container, "new_container_1", None, "", "", None, Some("."),
        );
        assert!(at_root.contains("`.` 表示项目根"));
    }

    #[test]
    fn extract_name_from_converged_output() {
        assert_eq!(
            extract_confirmed_name("# 新意图\n正文\nMODULE_NAME: 学习应用").as_deref(),
            Some("学习应用")
        );
        assert_eq!(extract_confirmed_name("MODULE_NAME:  \n"), None);
        assert_eq!(extract_confirmed_name("没有名称行"), None);
    }

    #[test]
    fn extract_id_validates_new_id_rules() {
        assert_eq!(
            extract_confirmed_id("正文\nMODULE_ID: learn_kit\nMODULE_NAME: 学习套件").as_deref(),
            Some("learn_kit")
        );
        // 非法 id 视为未确认。
        assert_eq!(extract_confirmed_id("MODULE_ID: Learn-Kit"), None);
        assert_eq!(extract_confirmed_id("MODULE_ID: a1"), None);
        assert_eq!(extract_confirmed_id("MODULE_ID:  "), None);
        assert_eq!(extract_confirmed_id("没有 id 行"), None);
    }

    #[test]
    fn extract_spec_prefers_markdown_fence() {
        let out = "说明文字\n```markdown\n# 新意图\n正文\n```\nMODULE_NAME: 名称";
        assert_eq!(extract_final_spec(out), "# 新意图\n正文");
    }

    #[test]
    fn extract_spec_falls_back_to_full_text_minus_name_line() {
        let out = "# 新意图\n正文\nMODULE_NAME: 名称";
        assert_eq!(extract_final_spec(out), "# 新意图\n正文");
        // 草稿收敛：MODULE_ID 标记行同样不进正文。
        let draft = "# 新意图\n正文\nMODULE_NAME: 名称\nMODULE_ID: new_mod";
        assert_eq!(extract_final_spec(draft), "# 新意图\n正文");
    }

    #[test]
    fn blank_spec_matches_kind_skeleton() {
        let container = blank_spec(ModuleKind::Container, "new_container_1");
        assert!(container.starts_with("# new_container_1"));
        assert!(crate::data::scan::is_container_spec(&container.split("## 其它").next().unwrap()));
        let logic = blank_spec(ModuleKind::Logic, "new_logic_1");
        assert!(logic.contains("## 导出对象和导出函数的声明"));
        let ui = blank_spec(ModuleKind::Ui, "new_ui_1");
        assert!(ui.contains("## 界面绑定对象和绑定函数的说明"));
        assert!(ui.contains("## 模块高保真"));
        let root = blank_spec(ModuleKind::Root, "new_root");
        assert!(root.contains("## 架构决策记录（ADR）"));
    }
}