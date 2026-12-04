//! Grill Me：意图拷问的提示词模板与收敛结果落盘。
//!
//! 多轮对话由 codex 会话驱动（plan_phase_03/04 接线）；本模块提供：
//! - 四类模块（root / logic / ui / container）的追问清单模板，均含「确认模块名称」；
//! - 收敛后的落盘链：写 AGENTS.md → name 回写 duang.json → 仅意图文件 commit。

pub mod persist;

use crate::data::ModuleKind;

/// 组装发给 codex 的 grill 提示词：追问规则 + 当前模块 AGENTS.md + 用户新对话。
///
/// 收敛条件是「清单每个字段都有确定值」，而非轮数。
/// 技能包（duang-develop-skill）整理完成后经 `skill_text` 注入替换内置模板。
pub fn build_grill_prompt(
    kind: ModuleKind,
    id: &str,
    name: Option<&str>,
    current_spec: &str,
    user_message: &str,
    skill_text: Option<&str>,
) -> String {
    let checklist = match kind {
        ModuleKind::Root => ROOT_CHECKLIST,
        ModuleKind::Logic => LOGIC_CHECKLIST,
        ModuleKind::Ui => UI_CHECKLIST,
        ModuleKind::Container => CONTAINER_CHECKLIST,
    };
    let rules = skill_text.unwrap_or(checklist);
    let name_line = name.unwrap_or("（尚未确定，需要向用户确认）");
    format!(
        "你是 duang-agent 的意图拷问助手（Grill Me）。目标：通过多轮追问把模块意图钉死，\n\
         直到追问清单中每个字段都有确定值。一次只问最关键的 1-2 个问题，不要替用户假设答案。\n\n\
         ## 当前模块\n\
         - 模块 id：`{id}`（严格等于文件夹名）\n\
         - 模块名称（显示名）：{name_line}\n\n\
         ## 追问清单\n{rules}\n\n\
         ## 当前 AGENTS.md\n```markdown\n{current_spec}\n```\n\n\
         ## 用户的新对话\n{user_message}\n\n\
         ## 收敛后输出\n\
         当清单全部字段确定后，输出完整的新 AGENTS.md（Markdown），并在末尾单独一行输出\n\
         `MODULE_NAME: <确认后的模块名称>`。模块名称必须是易读的显示名（可中文），与 id 区分。\n"
    )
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
    output.lines().rev().find_map(|line| {
        let name = line.trim().strip_prefix("MODULE_NAME:")?.trim();
        (!name.is_empty()).then(|| name.to_string())
    })
}

/// 从收敛输出中提取新 AGENTS.md 正文：
/// 优先取 ```markdown 围栏代码块；否则取全文去掉 MODULE_NAME 行。
pub fn extract_final_spec(output: &str) -> String {
    if let Some(start) = output.find("```markdown") {
        let body_start = start + "```markdown".len();
        if let Some(rel_end) = output[body_start..].find("```") {
            return output[body_start..body_start + rel_end].trim().to_string();
        }
    }
    output
        .lines()
        .filter(|l| !l.trim_start().starts_with("MODULE_NAME:"))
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
            let prompt = build_grill_prompt(kind, "learn_app", None, "# 旧意图", "做个学习应用", None);
            assert!(prompt.contains("确认模块名称"), "{kind:?} 缺少名称确认");
            assert!(prompt.contains("learn_app"));
            assert!(prompt.contains("做个学习应用"));
            assert!(prompt.contains("MODULE_NAME:"));
        }
    }

    #[test]
    fn kind_specific_fields_present() {
        let root = build_grill_prompt(ModuleKind::Root, "p", None, "", "", None);
        assert!(root.contains("架构决策记录"));
        assert!(root.contains("术语表"));
        let logic = build_grill_prompt(ModuleKind::Logic, "m", None, "", "", None);
        assert!(logic.contains("export"));
        assert!(logic.contains("内部数据结构"));
        let ui = build_grill_prompt(ModuleKind::Ui, "m", None, "", "", None);
        assert!(ui.contains("高保真"));
        assert!(ui.contains("ui-ux-pro-max"));
        assert!(ui.contains("assets"));
        let container = build_grill_prompt(ModuleKind::Container, "m", None, "", "", None);
        assert!(container.contains("不允许有直接代码"));
        assert!(container.contains("容器模块"));
    }

    #[test]
    fn skill_text_replaces_builtin_checklist() {
        let prompt = build_grill_prompt(
            ModuleKind::Logic, "m", Some("名称"), "", "", Some("自定义技能包规则"),
        );
        assert!(prompt.contains("自定义技能包规则"));
        assert!(!prompt.contains("内部数据结构"));
        assert!(prompt.contains("名称"));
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
    fn extract_spec_prefers_markdown_fence() {
        let out = "说明文字\n```markdown\n# 新意图\n正文\n```\nMODULE_NAME: 名称";
        assert_eq!(extract_final_spec(out), "# 新意图\n正文");
    }

    #[test]
    fn extract_spec_falls_back_to_full_text_minus_name_line() {
        let out = "# 新意图\n正文\nMODULE_NAME: 名称";
        assert_eq!(extract_final_spec(out), "# 新意图\n正文");
    }
}