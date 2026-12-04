//! ReBuild：按意图重建模块代码。
//!
//! 提示词组装：根 AGENTS.md 约束 + 模块 AGENTS.md + 上游依赖的 export 契约。
//! 代码只落在模块文件夹内；跨模块只经由对方 AGENTS.md 声明的 exports 符号。
//! 约束验证由 codex 在重建末尾执行（命令执行事件在进度面板可见），
//! 应用侧在 turn 完成后把 buildState/lastBuild 回写 duang.json。

use crate::data::ModuleMeta;

/// 一个上游依赖的契约（id + 其 AGENTS.md 全文）。
pub struct UpstreamSpec<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub spec: &'a str,
}

/// 组装重建提示词。
pub fn build_rebuild_prompt(
    root_spec: &str,
    module: &ModuleMeta,
    module_spec: &str,
    upstreams: &[UpstreamSpec<'_>],
) -> String {
    let mut prompt = format!(
        "你是 duang-agent 的代码重建器（ReBuild）。依据模块意图重新生成模块代码。\n\n\
         ## 硬规则\n\
         1. 代码只允许写在模块文件夹 `{path}` 内（相对项目根），不得改动其它模块的文件。\n\
         2. 跨模块只能使用上游模块 AGENTS.md 中声明的 export 符号，不得绕过契约。\n\
         3. 遵循根 AGENTS.md 的框架、约束、UI 规范与术语表。\n\
         4. 完成后必须执行根 AGENTS.md 约束要求的验证（lint / 类型检查 / 测试等），\n\
            逐项报告实际运行结果；验证不通过要修复后重跑。\n\
         5. 全部完成且验证通过后，最后单独一行输出 `REBUILD_DONE`；\n\
            无法完成时最后单独一行输出 `REBUILD_FAILED: <原因>`。\n\n\
         ## 目标模块\n\
         - id：`{id}`\n\
         - 名称：{name}\n\
         - 类型：{kind}\n\n\
         ## 模块意图（{path}/AGENTS.md）\n```markdown\n{module_spec}\n```\n\n\
         ## 项目全局意图（根 AGENTS.md）\n```markdown\n{root_spec}\n```\n",
        path = module.path,
        id = module.id,
        name = module.display_name(),
        kind = match module.kind {
            crate::data::ModuleKind::Root => "根模块",
            crate::data::ModuleKind::Logic => "逻辑模块",
            crate::data::ModuleKind::Ui => "UI 模块",
        },
    );
    if !upstreams.is_empty() {
        prompt.push_str("\n## 上游依赖契约（只可使用其 export 符号）\n");
        for up in upstreams {
            prompt.push_str(&format!(
                "\n### {}（{}）\n```markdown\n{}\n```\n",
                up.name, up.id, up.spec
            ));
        }
    }
    prompt.push_str("\n现在开始重建。先简述计划，然后写代码、跑验证。\n");
    prompt
}

/// 从重建输出判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebuildOutcome {
    Done,
    Failed(String),
    /// 没有标记（turn 结束但未见 REBUILD_DONE/FAILED）：按失败保守处理。
    Unknown,
}

pub fn parse_outcome(output: &str) -> RebuildOutcome {
    for line in output.lines().rev() {
        let t = line.trim();
        if t == "REBUILD_DONE" {
            return RebuildOutcome::Done;
        }
        if let Some(reason) = t.strip_prefix("REBUILD_FAILED:") {
            return RebuildOutcome::Failed(reason.trim().to_string());
        }
    }
    RebuildOutcome::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{BuildState, ModuleKind};

    fn meta() -> ModuleMeta {
        ModuleMeta {
            id: "http_kit".into(),
            name: Some("HTTP 客户端".into()),
            path: "modules/http_kit".into(),
            kind: ModuleKind::Logic,
            is_container: false,
            deps: vec!["config".into()],
            build_state: BuildState::Outdated,
            last_build: None,
        }
    }

    #[test]
    fn prompt_contains_rules_specs_and_upstreams() {
        let m = meta();
        let p = build_rebuild_prompt(
            "# 根意图\n约束：cargo test",
            &m,
            "# HTTP 客户端意图",
            &[UpstreamSpec { id: "config", name: "配置", spec: "# config 契约\nexport: load" }],
        );
        assert!(p.contains("modules/http_kit"));
        assert!(p.contains("HTTP 客户端"));
        assert!(p.contains("cargo test"));
        assert!(p.contains("export: load"));
        assert!(p.contains("REBUILD_DONE"));
        assert!(p.contains("只允许写在模块文件夹"));
    }

    #[test]
    fn parse_done_and_failed() {
        assert_eq!(parse_outcome("过程…\nREBUILD_DONE"), RebuildOutcome::Done);
        assert_eq!(
            parse_outcome("REBUILD_FAILED: 测试未通过"),
            RebuildOutcome::Failed("测试未通过".into())
        );
        assert_eq!(parse_outcome("没有标记"), RebuildOutcome::Unknown);
        // 取最后一个标记（中途失败后修复完成）。
        assert_eq!(
            parse_outcome("REBUILD_FAILED: x\n修复…\nREBUILD_DONE"),
            RebuildOutcome::Done
        );
    }
}