use crate::error::AppError;
use crate::masking::SessionVault;
use crate::models::{AuditEvent, ChatMessage, Session};

/// Formats audit events as newline-delimited JSON objects (JSONL).
pub fn format_audit_jsonl(events: &[AuditEvent]) -> Result<String, AppError> {
    let mut out = String::new();
    for event in events {
        let line = serde_json::to_string(event)?;
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        let escaped = field.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        field.to_string()
    }
}

/// Formats audit events as RFC-4180 CSV with header
/// `created_at,kind,session_id,project_id,payload,id`.
pub fn format_audit_csv(events: &[AuditEvent]) -> String {
    let mut out = String::from("created_at,kind,session_id,project_id,payload,id\r\n");
    for event in events {
        let row = [
            csv_escape(&event.created_at),
            csv_escape(&event.kind),
            csv_escape(event.session_id.as_deref().unwrap_or("")),
            csv_escape(event.project_id.as_deref().unwrap_or("")),
            csv_escape(&event.payload),
            csv_escape(&event.id),
        ]
        .join(",");
        out.push_str(&row);
        out.push_str("\r\n");
    }
    out
}

/// Formats a chat session and its messages as Markdown.
/// When `vault` is `Some`, reversible tokens in titles and message contents are
/// restored locally; otherwise masked tokens remain intact.
pub fn format_session_markdown(
    session: &Session,
    project_name: Option<&str>,
    messages: &[ChatMessage],
    vault: Option<&SessionVault>,
) -> String {
    let restore = |text: &str| -> String {
        match vault {
            Some(v) => v.unmask(text),
            None => text.to_string(),
        }
    };

    let title = restore(&session.title);
    let mode_label = if vault.is_some() {
        "unmasked"
    } else {
        "masked"
    };

    let mut out = String::new();
    out.push_str(&format!("# {title}\n\n"));
    out.push_str(&format!("- **Session ID:** `{}`\n", session.id));
    if let Some(project) = project_name {
        out.push_str(&format!("- **Project:** {project}\n"));
    }
    if !session.model_id.trim().is_empty() {
        out.push_str(&format!("- **Model:** `{}`\n", session.model_id));
    }
    out.push_str(&format!("- **Created:** `{}`\n", session.created_at));
    out.push_str(&format!("- **Updated:** `{}`\n", session.updated_at));
    out.push_str(&format!("- **Export mode:** `{mode_label}`\n"));

    for msg in messages {
        let role_heading = match msg.role.as_str() {
            "user" => "User",
            "assistant" => "Assistant",
            other => other,
        };
        out.push_str(&format!("\n---\n\n## {role_heading}\n\n"));
        out.push_str(&format!("*{}*\n\n", msg.created_at));

        if !msg.attachments.is_empty() {
            let names: Vec<String> = msg
                .attachments
                .iter()
                .map(|att| format!("`{}`", restore(&att.name)))
                .collect();
            out.push_str(&format!("Attachments: {}\n\n", names.join(", ")));
        }

        let body = restore(&msg.content);
        if !body.trim().is_empty() {
            out.push_str(body.trim_end());
            out.push('\n');
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Attachment, VaultEntry};

    fn sample_session() -> Session {
        Session {
            id: "sess-1".into(),
            title: "Договор с {{CLIENT_1}}".into(),
            connection_id: "conn-1".into(),
            model_id: "gpt-4.1".into(),
            thinking_level: "medium".into(),
            execution_mode: "smart".into(),
            pinned: false,
            preview: String::new(),
            mcp_ids: Vec::new(),
            project_id: Some("proj-1".into()),
            goal: None,
            worktree_path: None,
            worktree_branch: None,
            worktree_repo_root: None,
            message_count: 2,
            created_at: "2026-12-15T00:00:00Z".into(),
            updated_at: "2026-12-15T00:05:00Z".into(),
        }
    }

    fn sample_messages() -> Vec<ChatMessage> {
        vec![
            ChatMessage {
                id: "m-1".into(),
                session_id: "sess-1".into(),
                role: "user".into(),
                content: "Проверь {{CLIENT_1}} и ИНН {{TAX_ID_1}}".into(),
                thinking: None,
                tool_calls: Vec::new(),
                timeline: Vec::new(),
                steps: Vec::new(),
                attachments: vec![Attachment {
                    name: "реестр_{{CLIENT_1}}.xlsx".into(),
                    path: "C:/work/file.xlsx".into(),
                    size: 1024,
                    kind: "file".into(),
                }],
                created_at: "2026-12-15T00:01:00Z".into(),
                status: "done".into(),
            },
            ChatMessage {
                id: "m-2".into(),
                session_id: "sess-1".into(),
                role: "assistant".into(),
                content: "Проверено для {{CLIENT_1}}.".into(),
                thinking: Some("hidden internal thought".into()),
                tool_calls: Vec::new(),
                timeline: Vec::new(),
                steps: Vec::new(),
                attachments: Vec::new(),
                created_at: "2026-12-15T00:02:00Z".into(),
                status: "done".into(),
            },
        ]
    }

    #[test]
    fn csv_escapes_commas_quotes_newlines_and_cyrillic() {
        let events = vec![AuditEvent {
            id: "audit-1".into(),
            session_id: Some("sess-1".into()),
            project_id: None,
            kind: "dlp_masked".into(),
            payload: "Клиент \"Альфа\", строка 1\nстрока 2".into(),
            created_at: "2026-12-15T01:00:00Z".into(),
        }];

        let csv = format_audit_csv(&events);
        assert_eq!(
            csv,
            "created_at,kind,session_id,project_id,payload,id\r\n\
             2026-12-15T01:00:00Z,dlp_masked,sess-1,,\"Клиент \"\"Альфа\"\", строка 1\nстрока 2\",audit-1\r\n"
        );
    }

    #[test]
    fn jsonl_round_trips_audit_events() {
        let events = vec![
            AuditEvent {
                id: "a1".into(),
                session_id: None,
                project_id: Some("p1".into()),
                kind: "project_created".into(),
                payload: "Alpha".into(),
                created_at: "2026-12-15T01:00:00Z".into(),
            },
            AuditEvent {
                id: "a2".into(),
                session_id: Some("s1".into()),
                project_id: None,
                kind: "session_exported".into(),
                payload: "masked".into(),
                created_at: "2026-12-15T02:00:00Z".into(),
            },
        ];

        let jsonl = format_audit_jsonl(&events).expect("jsonl formatting");
        let parsed: Vec<AuditEvent> = jsonl
            .lines()
            .map(|line| serde_json::from_str(line).expect("valid jsonl line"))
            .collect();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, "a1");
        assert_eq!(parsed[1].payload, "masked");
    }

    #[test]
    fn markdown_export_keeps_tokens_masked_by_default_and_unmasks_with_vault() {
        let session = sample_session();
        let messages = sample_messages();

        let masked = format_session_markdown(&session, Some("Финансы"), &messages, None);
        assert!(masked.contains("# Договор с {{CLIENT_1}}"));
        assert!(masked.contains("- **Project:** Финансы"));
        assert!(masked.contains("- **Export mode:** `masked`"));
        assert!(masked.contains("Проверь {{CLIENT_1}} и ИНН {{TAX_ID_1}}"));
        assert!(!masked.contains("ООО Ромашка"));

        let vault = SessionVault::from_entries(
            "sess-1",
            &[
                VaultEntry {
                    session_id: "sess-1".into(),
                    token: "{{CLIENT_1}}".into(),
                    original: "ООО Ромашка".into(),
                    category: "CLIENT".into(),
                    source: "regex".into(),
                    created_at: "2026-12-15T00:00:00Z".into(),
                },
                VaultEntry {
                    session_id: "sess-1".into(),
                    token: "{{TAX_ID_1}}".into(),
                    original: "7701234567".into(),
                    category: "TAX_ID".into(),
                    source: "regex".into(),
                    created_at: "2026-12-15T00:00:00Z".into(),
                },
            ],
        );

        let unmasked = format_session_markdown(&session, Some("Финансы"), &messages, Some(&vault));
        assert!(unmasked.contains("# Договор с ООО Ромашка"));
        assert!(unmasked.contains("- **Export mode:** `unmasked`"));
        assert!(unmasked.contains("Проверь ООО Ромашка и ИНН 7701234567"));
        assert!(unmasked.contains("`реестр_ООО Ромашка.xlsx`"));
        assert!(unmasked.contains("Проверено для ООО Ромашка."));
    }
}
