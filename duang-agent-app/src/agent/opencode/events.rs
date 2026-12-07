//! opencode v2 `/api/event` SSE 帧 → 统一 [`AgentEvent`] 的纯映射
//! （移植 wu/crates/agent_harness/src/opencode/v2.rs 的最小子集，
//! 事件结构依据本机 opencode v2.4.5 实测帧）。
//!
//! 只覆盖本应用用到的事件：文本流、消息结束、命令/文件工具、turn 结束、
//! 权限审批、提问表单、错误。未知帧宽容忽略（协议演进不致命）。

use std::collections::HashMap;

use serde_json::Value;

use super::super::AgentEvent;

/// 一个会话的映射状态：工具 id → 工具名（tool.called 只带 input，名字在
/// input.started 里，需要跨帧记住）。
#[derive(Default)]
pub struct FeedState {
    tool_names: HashMap<(String, String), String>,
}

fn s<'a>(data: &'a Value, key: &str) -> &'a str {
    data.get(key).and_then(Value::as_str).unwrap_or("")
}

/// 文本 part 的稳定 id：assistantMessageID + ordinal（与 wu 一致）。
fn text_item_id(data: &Value) -> String {
    format!(
        "{}:t{}",
        s(data, "assistantMessageID"),
        data.get("ordinal").and_then(Value::as_u64).unwrap_or(0)
    )
}

/// 工具帧的唯一键（sessionID, tool id）：provider call id 会跨消息重复。
fn tool_key(data: &Value) -> (String, String) {
    (s(data, "sessionID").to_string(), s(data, "id").to_string())
}

impl FeedState {
    /// 映射一帧。`session_id` 过滤其它会话的事件（serve 是全局总线）。
    pub fn map(&mut self, event: &Value, session_id: &str) -> Vec<AgentEvent> {
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        let data = event.get("data").cloned().unwrap_or(Value::Null);
        // form.created 的会话 id 在 form 里。
        if kind == "form.created" {
            return self.form_created(&data, session_id);
        }
        if s(&data, "sessionID") != session_id {
            return Vec::new();
        }
        match kind {
            "session.text.delta" => {
                let delta = s(&data, "delta");
                if delta.is_empty() {
                    return Vec::new();
                }
                vec![AgentEvent::MessageDelta {
                    item_id: text_item_id(&data),
                    delta: delta.to_string(),
                }]
            }
            "session.text.ended" => vec![AgentEvent::MessageCompleted {
                item_id: text_item_id(&data),
                text: s(&data, "text").to_string(),
            }],
            "session.execution.succeeded" | "session.execution.interrupted" => {
                self.tool_names.retain(|(owner, _), _| owner != session_id);
                vec![AgentEvent::TurnCompleted]
            }
            "session.execution.failed" | "session.step.failed" => {
                // interrupt 会回声一个 aborted step；由 execution.interrupted 收尾。
                let error = data.get("error").cloned().unwrap_or(Value::Null);
                if s(&error, "type") == "aborted" {
                    return Vec::new();
                }
                let message = match s(&error, "message") {
                    "" => s(&error, "type"),
                    m => m,
                };
                let mut out = vec![AgentEvent::Error(if message.is_empty() {
                    "opencode 执行失败".to_string()
                } else {
                    message.to_string()
                })];
                if kind == "session.execution.failed" {
                    self.tool_names.retain(|(owner, _), _| owner != session_id);
                    out.push(AgentEvent::TurnCompleted);
                }
                out
            }
            "session.tool.input.started" => {
                self.tool_names
                    .insert(tool_key(&data), s(&data, "name").to_string());
                Vec::new()
            }
            "session.tool.called" => {
                let name = self
                    .tool_names
                    .get(&tool_key(&data))
                    .cloned()
                    .unwrap_or_default();
                let input = data.get("input").cloned().unwrap_or(Value::Null);
                self.tool_called(&name, &input)
            }
            "session.tool.failed" | "session.tool.error" => {
                self.tool_names.remove(&tool_key(&data));
                let error = data.get("error").cloned().unwrap_or(Value::Null);
                let message = match error.as_str() {
                    Some(m) => m.to_string(),
                    None => s(&error, "message").to_string(),
                };
                vec![AgentEvent::Error(format!("工具执行失败: {message}"))]
            }
            "permission.asked" => {
                let Some(request_id) = data.get("id").cloned() else {
                    return Vec::new();
                };
                vec![AgentEvent::ApprovalRequest {
                    request_id,
                    description: permission_description(&data),
                }]
            }
            "form.replied" | "form.cancelled" => Vec::new(),
            _ => Vec::new(),
        }
    }

    /// 工具开始执行 → 命令/文件进度事件（其余工具不展示）。
    fn tool_called(&self, name: &str, input: &Value) -> Vec<AgentEvent> {
        let field = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("");
        match name {
            "bash" => {
                let command = field("command");
                if command.is_empty() {
                    return Vec::new();
                }
                vec![AgentEvent::CommandExecuted {
                    command: command.to_string(),
                    status: "running".to_string(),
                }]
            }
            "write" | "edit" | "patch" | "apply_patch" => {
                let path = ["filePath", "file_path", "path"]
                    .iter()
                    .map(|k| field(k))
                    .find(|p| !p.is_empty())
                    .unwrap_or("");
                if path.is_empty() {
                    return Vec::new();
                }
                vec![AgentEvent::FileChanged { paths: vec![path.to_string()] }]
            }
            _ => Vec::new(),
        }
    }

    /// form.created：question 类表单 → 提问事件；其它表单 → 拒绝（避免卡死）。
    fn form_created(&mut self, data: &Value, session_id: &str) -> Vec<AgentEvent> {
        let form = data.get("form").unwrap_or(&Value::Null);
        if s(form, "sessionID") != session_id {
            return Vec::new();
        }
        let Some(request_id) = form.get("id").cloned() else {
            return Vec::new();
        };
        let is_question = form
            .pointer("/metadata/kind")
            .and_then(Value::as_str)
            == Some("question");
        let questions: Vec<super::super::AgentQuestion> = if is_question {
            form.get("fields")
                .and_then(Value::as_array)
                .map(|fields| {
                    fields
                        .iter()
                        .enumerate()
                        .filter_map(|(ix, f)| {
                            let text = f
                                .get("description")
                                .and_then(Value::as_str)
                                .or_else(|| f.get("title").and_then(Value::as_str))?;
                            // 回答按 field.key 映射（v2 form reply 的 answer 键）。
                            let key = f.get("key").and_then(Value::as_str).unwrap_or("");
                            Some(super::super::AgentQuestion {
                                id: if key.is_empty() { format!("q{ix}") } else { key.to_string() },
                                text: text.to_string(),
                                options: f
                                    .get("options")
                                    .and_then(Value::as_array)
                                    .map(|os| {
                                        os.iter()
                                            .filter_map(|o| o.get("label").and_then(Value::as_str))
                                            .map(str::to_string)
                                            .collect()
                                    })
                                    .unwrap_or_default(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if questions.is_empty() {
            vec![AgentEvent::OtherRequest {
                request_id,
                method: "form".to_string(),
            }]
        } else {
            vec![AgentEvent::UserInputRequest { request_id, questions }]
        }
    }
}

/// 权限请求的可读描述（对齐 wu 的 permission.asked 文案思路）。
fn permission_description(data: &Value) -> String {
    let permission = s(data, "permission");
    let title = s(data, "title");
    if !title.is_empty() {
        return format!("opencode 请求权限：{title}");
    }
    let patterns: Vec<&str> = data
        .get("patterns")
        .and_then(Value::as_array)
        .map(|ps| ps.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    match (permission.is_empty(), patterns.is_empty()) {
        (true, _) => "opencode 请求权限继续执行，是否允许？".to_string(),
        (false, true) => format!("opencode 请求权限：{permission}，是否允许？"),
        (false, false) => {
            format!("opencode 请求权限：{permission}（{}），是否允许？", patterns.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SID: &str = "ses_1";

    fn frame(kind: &str, data: Value) -> Value {
        json!({"type": kind, "data": data})
    }

    #[test]
    fn text_delta_and_ended_use_stable_item_id() {
        let mut feed = FeedState::default();
        let data = json!({"sessionID": SID, "assistantMessageID": "msg_1", "ordinal": 0, "delta": "你好"});
        let out = feed.map(&frame("session.text.delta", data), SID);
        assert!(matches!(&out[0], AgentEvent::MessageDelta { item_id, delta }
            if item_id == "msg_1:t0" && delta == "你好"));
        let data = json!({"sessionID": SID, "assistantMessageID": "msg_1", "ordinal": 0, "text": "你好世界"});
        let out = feed.map(&frame("session.text.ended", data), SID);
        assert!(matches!(&out[0], AgentEvent::MessageCompleted { item_id, text }
            if item_id == "msg_1:t0" && text == "你好世界"));
    }

    #[test]
    fn other_session_events_ignored() {
        let mut feed = FeedState::default();
        let data = json!({"sessionID": "ses_other", "delta": "x"});
        assert!(feed.map(&frame("session.text.delta", data), SID).is_empty());
    }

    #[test]
    fn execution_lifecycle_maps_turn_completed() {
        let mut feed = FeedState::default();
        for kind in ["session.execution.succeeded", "session.execution.interrupted"] {
            let out = feed.map(&frame(kind, json!({"sessionID": SID})), SID);
            assert!(matches!(out[0], AgentEvent::TurnCompleted), "{kind}");
        }
        // failed：Error + TurnCompleted（本轮收尾，UI 判定失败）。
        let out = feed.map(
            &frame("session.execution.failed",
                json!({"sessionID": SID, "error": {"type": "provider", "message": "boom"}})),
            SID,
        );
        assert!(matches!(&out[0], AgentEvent::Error(m) if m == "boom"));
        assert!(matches!(out[1], AgentEvent::TurnCompleted));
        // aborted step 回声忽略（interrupt 由 execution.interrupted 收尾）。
        let out = feed.map(
            &frame("session.step.failed",
                json!({"sessionID": SID, "error": {"type": "aborted"}})),
            SID,
        );
        assert!(out.is_empty());
    }

    #[test]
    fn bash_tool_maps_command_with_remembered_name() {
        let mut feed = FeedState::default();
        feed.map(
            &frame("session.tool.input.started",
                json!({"sessionID": SID, "id": "tool_1", "name": "bash"})),
            SID,
        );
        let out = feed.map(
            &frame("session.tool.called",
                json!({"sessionID": SID, "id": "tool_1", "input": {"command": "cargo test"}})),
            SID,
        );
        assert!(matches!(&out[0], AgentEvent::CommandExecuted { command, .. }
            if command == "cargo test"));
        // edit → FileChanged。
        feed.map(
            &frame("session.tool.input.started",
                json!({"sessionID": SID, "id": "tool_2", "name": "edit"})),
            SID,
        );
        let out = feed.map(
            &frame("session.tool.called",
                json!({"sessionID": SID, "id": "tool_2", "input": {"filePath": "src/a.rs"}})),
            SID,
        );
        assert!(matches!(&out[0], AgentEvent::FileChanged { paths } if paths == &["src/a.rs"]));
        // 未知工具不展示。
        feed.map(
            &frame("session.tool.input.started",
                json!({"sessionID": SID, "id": "tool_3", "name": "read"})),
            SID,
        );
        let out = feed.map(
            &frame("session.tool.called",
                json!({"sessionID": SID, "id": "tool_3", "input": {"filePath": "x"}})),
            SID,
        );
        assert!(out.is_empty());
    }

    #[test]
    fn permission_asked_maps_approval() {
        let mut feed = FeedState::default();
        let out = feed.map(
            &frame("permission.asked",
                json!({"sessionID": SID, "id": "per_1", "permission": "bash", "patterns": ["rm *"]})),
            SID,
        );
        assert!(matches!(&out[0], AgentEvent::ApprovalRequest { request_id, description }
            if request_id == "per_1" && description.contains("bash") && description.contains("rm *")));
        // 无 id 的帧忽略。
        assert!(feed.map(&frame("permission.asked", json!({"sessionID": SID})), SID).is_empty());
    }

    #[test]
    fn question_form_maps_user_input_and_other_form_rejected() {
        let mut feed = FeedState::default();
        let out = feed.map(
            &frame("form.created", json!({"form": {
                "id": "form_1", "sessionID": SID,
                "metadata": {"kind": "question"},
                "fields": [{"key": "q1", "title": "名称", "description": "模块名称？"}]
            }})),
            SID,
        );
        assert!(matches!(&out[0], AgentEvent::UserInputRequest { request_id, questions }
            if request_id == "form_1" && questions.len() == 1
                && questions[0].id == "q1" && questions[0].text == "模块名称？"));
        let out = feed.map(
            &frame("form.created", json!({"form": {
                "id": "form_2", "sessionID": SID, "metadata": {"kind": "other"}
            }})),
            SID,
        );
        assert!(matches!(&out[0], AgentEvent::OtherRequest { method, .. } if method == "form"));
    }

    #[test]
    fn unknown_frames_ignored() {
        let mut feed = FeedState::default();
        assert!(feed.map(&frame("session.usage.updated", json!({"sessionID": SID})), SID).is_empty());
        assert!(feed.map(&frame("provider.updated", json!({})), SID).is_empty());
    }
}