use super::*;

/// One `assistantMessageEvent` as pi sends it inside `message_update`.
fn assistant_event(buffers: &mut TurnBuffers, event: Value) -> Option<PiEvent> {
    buffers.apply_assistant_event(&event)
}

fn thought_of(event: Option<PiEvent>) -> (String, usize, Option<u64>) {
    match event {
        Some(PiEvent::SegmentClosed {
            kind,
            text,
            after_tools,
            duration_ms,
        }) => {
            assert_eq!(kind, SEGMENT_THOUGHT, "a thinking block is a thought");
            (text, after_tools, duration_ms)
        }
        other => panic!("expected a thought segment, got {other:?}"),
    }
}

#[test]
fn two_thinking_blocks_of_one_turn_stay_two_segments() {
    let mut buffers = TurnBuffers::with_policy(masking::MaskingPolicy::default());

    // Step 1: think, close the block, then call a tool.
    assistant_event(&mut buffers, json!({ "type": "thinking_start" }));
    assistant_event(
        &mut buffers,
        json!({ "type": "thinking_delta", "delta": "first thought" }),
    );
    let (first_text, first_after, first_duration) = thought_of(assistant_event(
        &mut buffers,
        json!({ "type": "thinking_end" }),
    ));
    assert_eq!(first_text, "first thought");
    assert_eq!(first_after, 0, "no tool had started yet");
    assert!(first_duration.is_some(), "a closed block has a duration");
    assert!(
        buffers.thinking.is_empty(),
        "the buffer is emptied per block"
    );

    // The tool call of step 1, then step 2's own thinking.
    buffers.tool_call_count += 1;
    assistant_event(&mut buffers, json!({ "type": "thinking_start" }));
    assistant_event(
        &mut buffers,
        json!({ "type": "thinking_delta", "delta": "second thought" }),
    );
    let (second_text, second_after, _) = thought_of(assistant_event(
        &mut buffers,
        json!({ "type": "thinking_end" }),
    ));
    assert_eq!(second_text, "second thought");
    assert_eq!(second_after, 1, "one tool call had started");

    assert_eq!(buffers.timeline.len(), 2, "{:?}", buffers.timeline);
    assert_eq!(buffers.timeline[0].kind, SEGMENT_THOUGHT);
    assert_eq!(buffers.timeline[1].kind, SEGMENT_THOUGHT);
    assert_eq!(buffers.timeline[0].text, "first thought");
    assert_eq!(buffers.timeline[1].text, "second thought");
    assert!(
        !buffers.timeline[0].text.contains(&buffers.timeline[1].text)
            && !buffers.timeline[1].text.contains(&buffers.timeline[0].text),
        "two blocks must never be glued: {:?}",
        buffers.timeline
    );
}

#[test]
fn a_thought_is_masked_before_it_reaches_the_chronology() {
    let mut buffers = TurnBuffers::with_policy(masking::MaskingPolicy::default());
    assistant_event(&mut buffers, json!({ "type": "thinking_start" }));
    assistant_event(
        &mut buffers,
        json!({ "type": "thinking_delta", "delta": "the contact is a.sokolova@corp.local\n" }),
    );
    let (text, _, _) = thought_of(assistant_event(
        &mut buffers,
        json!({ "type": "thinking_end" }),
    ));

    assert!(text.contains('•'), "the thought was not masked: {text}");
    assert!(!text.contains("a.sokolova@corp.local"), "{text}");
}

#[test]
fn an_unclosed_thinking_block_is_closed_by_the_end_of_the_turn() {
    let mut buffers = TurnBuffers::with_policy(masking::MaskingPolicy::default());
    assistant_event(&mut buffers, json!({ "type": "thinking_start" }));
    assistant_event(
        &mut buffers,
        json!({ "type": "thinking_delta", "delta": "no end arrived" }),
    );

    let (text, _, _) = thought_of(buffers.close_thought(None));
    assert_eq!(text, "no end arrived");
    assert!(
        buffers.close_thought(None).is_none(),
        "closing twice must not duplicate the segment"
    );
    assert_eq!(buffers.timeline.len(), 1, "{:?}", buffers.timeline);
}

#[test]
fn a_second_thinking_start_closes_the_previous_block_instead_of_merging() {
    let mut buffers = TurnBuffers::with_policy(masking::MaskingPolicy::default());
    assistant_event(&mut buffers, json!({ "type": "thinking_start" }));
    assistant_event(
        &mut buffers,
        json!({ "type": "thinking_delta", "delta": "first" }),
    );
    // No `thinking_end`: the next block must not extend this one.
    let (text, _, _) = thought_of(assistant_event(
        &mut buffers,
        json!({ "type": "thinking_start" }),
    ));
    assert_eq!(text, "first");
    assistant_event(
        &mut buffers,
        json!({ "type": "thinking_delta", "delta": "second" }),
    );
    // The streaming masker holds an unterminated line back, so the block is
    // measured when it closes.
    let (second, _, _) = thought_of(buffers.close_thought(None));
    assert_eq!(second, "second");

    assert_eq!(buffers.timeline.len(), 2, "{:?}", buffers.timeline);
    assert_eq!(buffers.timeline[0].text, "first");
    assert_eq!(buffers.timeline[1].text, "second");
}

#[test]
fn a_narrated_step_stays_a_note_next_to_a_thought() {
    let mut buffers = TurnBuffers::with_policy(masking::MaskingPolicy::default());
    assistant_event(&mut buffers, json!({ "type": "thinking_start" }));
    assistant_event(
        &mut buffers,
        json!({ "type": "thinking_delta", "delta": "look first" }),
    );
    buffers.close_thought(None).expect("thought");
    // A finished line is released by the masker at once; an unterminated one
    // waits for the end of the segment.
    assistant_event(
        &mut buffers,
        json!({ "type": "text_delta", "delta": "I will look first.\n" }),
    );
    buffers.close_segment("intermediate", None).expect("note");

    let kinds: Vec<&str> = buffers
        .timeline
        .iter()
        .map(|segment| segment.kind.as_str())
        .collect();
    assert_eq!(kinds, vec![SEGMENT_THOUGHT, SEGMENT_NOTE]);
}

#[test]
fn a_thought_never_becomes_the_answer_of_a_turn_without_one() {
    let mut buffers = TurnBuffers::with_policy(masking::MaskingPolicy::default());
    buffers.timeline.push(TimelineSegment::thought(
        "a private thought".into(),
        0,
        Some(5),
    ));

    assert_eq!(buffers.answer(), "", "a thought is not an answer");
    assert_eq!(buffers.timeline.len(), 1, "and it stays in the chronology");
}

#[test]
fn timeline_rows_written_before_kind_existed_are_notes() {
    let legacy: TimelineSegment =
        serde_json::from_value(json!({ "text": "old step", "afterTools": 2 })).expect("legacy row");

    assert_eq!(legacy.kind, SEGMENT_NOTE);
    assert_eq!(legacy.duration_ms, None);
    assert_eq!(legacy.after_tools, 2);
    // A note writes no duration: the field is absent, not zero.
    assert_eq!(
        serde_json::to_value(TimelineSegment::note("step".into(), 1)).expect("json"),
        json!({ "text": "step", "afterTools": 1, "kind": "note" })
    );
}

fn server(id: &str, name: &str) -> McpServer {
    McpServer {
        id: id.to_string(),
        name: name.to_string(),
        short_name: name.to_string(),
        description: String::new(),
        transport: "http".into(),
        endpoint: String::new(),
        exposure: "direct".into(),
        tools: vec!["lookup_page".into()],
        command: None,
        args: Vec::new(),
        headers: serde_json::json!({}),
        env: serde_json::json!({}),
        enabled: true,
        requires_key: false,
        status: "unknown".into(),
        status_detail: None,
        latency_ms: None,
        last_checked_at: None,
        badge: None,
        category: None,
    }
}

#[test]
fn parses_json_table_from_mcp_content() {
    let result = json!({
        "content": [{
            "type": "text",
            "text": "{\"columns\":[\"store_id\",\"fact_rub\"],\"rows\":[[\"RTL-0417\",8120400],[\"RTL-0283\",12880000]]}"
        }],
        "details": {}
    });
    let parsed = normalize_tool_result(&result, 80, 120, &masking::MaskingPolicy::default());
    assert_eq!(parsed.kind, "table");
    assert_eq!(parsed.columns, vec!["store_id", "fact_rub"]);
    assert_eq!(parsed.row_count, 2);
}

#[test]
fn parses_array_of_objects_as_table() {
    let result = json!({
        "content": [{
            "type": "text",
            "text": "[{\"field\":\"store_id\",\"table\":\"fact_sales\"},{\"field\":\"amount_rub\",\"table\":\"fact_sales\"}]"
        }]
    });
    let parsed = normalize_tool_result(&result, 80, 120, &masking::MaskingPolicy::default());
    assert_eq!(parsed.kind, "table");
    assert_eq!(parsed.columns, vec!["field", "table"]);
    assert_eq!(parsed.row_count, 2);
}

#[test]
fn maps_normalized_mcp_tool_names() {
    let servers = vec![server("docs-mcp", "Docs MCP")];
    let (server_id, server_name, tool) =
        find_mcp_tool("mcp__docs_mcp__lookup_page", &servers).expect("mapped");
    assert_eq!(server_id, "docs-mcp");
    assert_eq!(server_name, "Docs MCP");
    assert_eq!(tool, "lookup_page");
}

#[test]
fn appends_attachment_metadata_to_prompt() {
    let attachments = vec![Attachment {
        name: "sales.csv".into(),
        path: "C:/tmp/sales.csv".into(),
        size: 42,
        kind: "csv".into(),
    }];
    let prompt = prompt_with_attachments("Summarize", &attachments);
    assert!(prompt.contains("Summarize"));
    assert!(prompt.contains("sales.csv"));
}

#[test]
fn only_supported_image_extensions_become_prompt_images() {
    assert_eq!(image_mime("a.PNG"), Some("image/png"));
    assert_eq!(image_mime("b.jpg"), Some("image/jpeg"));
    assert_eq!(image_mime("c.JPEG"), Some("image/jpeg"));
    assert_eq!(image_mime("d.webp"), Some("image/webp"));
    assert_eq!(image_mime("e.gif"), Some("image/gif"));
    assert_eq!(image_mime("f.csv"), None);
    assert_eq!(image_mime("no-extension"), None);
}

#[test]
fn a_missing_image_file_is_an_error_not_an_empty_list() {
    let attachment = Attachment {
        name: "x.png".into(),
        path: "C:/does/not/exist.png".into(),
        size: 1,
        kind: "image".into(),
    };
    assert!(prompt_images(&[attachment]).is_err());
}

#[test]
fn an_unsupported_image_kind_is_an_error_not_a_silent_text_attachment() {
    let attachment = Attachment {
        name: "scan.tiff".into(),
        path: "C:/tmp/scan.tiff".into(),
        size: 1,
        kind: "image".into(),
    };
    let error = prompt_images(&[attachment]).expect_err("unsupported image must fail");
    let message = error.to_string();
    assert!(message.contains("scan.tiff"), "{message}");
    assert!(message.contains("png"), "{message}");
}

#[test]
fn an_oversized_image_is_rejected_by_the_size_limit() {
    // Faking a >10 MiB file on disk would make the test slow; the limit is
    // asserted through the same unit `prompt_images` calls.
    assert!(check_image_size(MAX_IMAGE_BYTES, MAX_IMAGE_BYTES).is_ok());
    assert!(check_image_size(MAX_IMAGE_BYTES + 1, MAX_IMAGE_BYTES).is_err());
}

#[test]
fn an_image_file_becomes_a_base64_block() {
    let dir = std::env::temp_dir().join(format!("gh-image-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("shot.PNG");
    let bytes: &[u8] = b"\x89PNG\r\n\x1a\nnot-really-a-png";
    std::fs::write(&path, bytes).expect("write");
    let attachment = Attachment {
        name: "shot.PNG".into(),
        path: path.display().to_string(),
        size: bytes.len() as u64,
        kind: "image".into(),
    };
    let images = prompt_images(&[attachment]).expect("images");
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].mime_type, "image/png");
    use base64::Engine as _;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&images[0].data)
        .expect("base64");
    assert_eq!(decoded, bytes);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn non_image_attachments_are_not_prompt_images() {
    let attachment = Attachment {
        name: "sales.csv".into(),
        path: "C:/tmp/sales.csv".into(),
        size: 42,
        kind: "csv".into(),
    };
    // The file does not exist, yet a non-image attachment is simply skipped:
    // only images are read, broken or not.
    assert_eq!(prompt_images(&[attachment]).expect("images").len(), 0);
}

#[test]
fn project_policy_applies_to_the_final_message() {
    // The authoritative `message_end` replaces the streamed text; it must be
    // masked with the same project policy, or `done` reloads SQLite and the
    // live mask disappears (personalId on) / a disabled category comes back.
    let message = json!({
        "role": "assistant",
        "content": [
            { "type": "text", "text": "write to a.sokolova@corp.local, id 77012345678901" },
            { "type": "thinking", "thinking": "the contact is a.sokolova@corp.local" }
        ]
    });
    let project = masking::MaskingPolicy {
        email: false,
        personal_id: true,
        ..masking::MaskingPolicy::default()
    };
    let (text, thinking) = authoritative_segments(&message, &project);
    assert!(text.contains("a.sokolova@corp.local"), "{text}");
    assert!(!text.contains("77012345678901"), "{text}");
    assert!(thinking.contains("a.sokolova@corp.local"), "{thinking}");

    // The built-in default is the other direction: email is masked, the
    // personal id is left alone.
    let (text, _) = authoritative_segments(&message, &masking::MaskingPolicy::default());
    assert!(!text.contains("a.sokolova@corp.local"), "{text}");
    assert!(text.contains("77012345678901"), "{text}");
}

/// A finished assistant message, the way pi reports it in `message_end`.
fn assistant_message(text: &str, stop_reason: &str) -> Value {
    json!({
        "role": "assistant",
        "stopReason": stop_reason,
        "content": [{ "type": "text", "text": text }]
    })
}

fn close(buffers: &mut TurnBuffers, message: &Value, kind: &str) {
    let policy = masking::MaskingPolicy::default();
    let (text, _) = authoritative_segments(message, &policy);
    buffers.close_segment(kind, Some(text));
}

#[test]
fn the_answer_is_the_final_segment_and_the_steps_are_a_timeline() {
    // Two steps before the answer: a model that narrates each one must not
    // end up with everything glued into `content`.
    let mut buffers = TurnBuffers {
        tool_call_count: 1,
        ..TurnBuffers::default()
    };
    close(
        &mut buffers,
        &assistant_message("I will inspect the file first.", "toolUse"),
        "intermediate",
    );
    buffers.tool_call_count = 2;
    close(
        &mut buffers,
        &assistant_message("Now the tests.", "toolUse"),
        "intermediate",
    );
    close(
        &mut buffers,
        &assistant_message("The file is valid.", "stop"),
        "final",
    );

    assert_eq!(buffers.answer(), "The file is valid.");
    assert_eq!(
        buffers
            .timeline
            .iter()
            .map(|segment| (segment.text.as_str(), segment.after_tools))
            .collect::<Vec<_>>(),
        vec![("I will inspect the file first.", 1), ("Now the tests.", 2),]
    );
}

#[test]
fn a_turn_that_stops_without_an_answer_keeps_its_last_step() {
    let mut buffers = TurnBuffers {
        tool_call_count: 1,
        ..TurnBuffers::default()
    };
    close(
        &mut buffers,
        &assistant_message("I will inspect the file first.", "toolUse"),
        "intermediate",
    );
    // Aborted mid-answer: the partial segment is not an answer either.
    close(
        &mut buffers,
        &assistant_message("The file is", "aborted"),
        "intermediate",
    );

    assert_eq!(buffers.answer(), "The file is");
    // The fragment is not shown twice: it is taken out of the chronology.
    assert_eq!(buffers.timeline.len(), 1);
    assert_eq!(buffers.timeline[0].text, "I will inspect the file first.");
}

#[test]
fn the_answer_never_glues_two_segments_without_a_separator() {
    // The regression: "...planning.There's..." came from concatenating the
    // streamed segments. The answer is one segment, so there is no join.
    let mut buffers = TurnBuffers::default();
    close(
        &mut buffers,
        &assistant_message("I'm planning.", "toolUse"),
        "intermediate",
    );
    close(
        &mut buffers,
        &assistant_message("There's one more step.", "stop"),
        "final",
    );
    let answer = buffers.answer();
    assert_eq!(answer, "There's one more step.");
    assert!(!answer.contains("planning.There"), "{answer}");
}

#[test]
fn the_checklist_arguments_are_validated() {
    let steps = plan_steps_from_args(&json!({
        "steps": [
            { "title": "Read the contract", "status": "done" },
            { "title": "Fix the bridge", "status": "in_progress" },
        ]
    }))
    .expect("valid checklist");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[1].status, "in_progress");

    let missing = plan_steps_from_args(&json!({ "steps": [{ "title": "x" }] }))
        .expect_err("a step without a status is not a checklist");
    assert!(missing.contains("status"), "{missing}");

    let unknown = plan_steps_from_args(&json!({
        "steps": [{ "title": "x", "status": "running" }]
    }))
    .expect_err("unknown status");
    assert!(unknown.contains("expected one of"), "{unknown}");

    let too_many: Vec<Value> = (0..MAX_STEPS + 1)
        .map(|index| json!({ "title": format!("step {index}"), "status": "pending" }))
        .collect();
    let overflow =
        plan_steps_from_args(&json!({ "steps": too_many })).expect_err("the limit is real");
    assert!(overflow.contains("limit"), "{overflow}");
}

#[test]
fn a_live_output_chunk_is_masked_before_it_reaches_the_ui() {
    // A command that echoes a token must not leak it into the terminal panel.
    let partial = json!({ "content": [{ "type": "text", "text": "curl -H 'Authorization: Bearer sk-abcdef0123456789abcdef'" }] });
    let chunk = masked_tool_output(&partial, 40, 40, &masking::MaskingPolicy::default());
    assert!(!chunk.contains("sk-abcdef0123456789abcdef"), "{chunk}");
    assert!(chunk.contains("curl"), "{chunk}");
}

#[test]
fn error_text_is_masked_with_the_turn_policy() {
    // stderr and provider messages never pass through the streaming masker,
    // so they have to be masked explicitly with the same project categories
    // as the streamed answer before they are persisted or emitted.
    let project = masking::MaskingPolicy {
        email: false,
        personal_id: true,
        ..masking::MaskingPolicy::default()
    };
    let detail = "stderr: password=hunter2 for a.sokolova@corp.local id 77012345678901";
    let masked = masked_error_text(detail, &project);
    assert!(!masked.contains("hunter2"), "{masked}");
    assert!(masked.contains("a.sokolova@corp.local"), "{masked}");
    assert!(!masked.contains("77012345678901"), "{masked}");

    let text = append_error_detail("the answer".to_string(), &masked);
    assert!(text.starts_with("the answer\n\n"), "{text}");
    assert!(!text.contains("hunter2"), "{text}");
    // An empty answer is replaced by the detail, never left empty.
    assert_eq!(append_error_detail(String::new(), &masked), masked);

    // The built-in default is the other direction, so the assertion above
    // really proves the turn policy was used.
    let default_masked = masked_error_text(detail, &masking::MaskingPolicy::default());
    assert!(
        !default_masked.contains("a.sokolova@corp.local"),
        "{default_masked}"
    );
    assert!(
        default_masked.contains("77012345678901"),
        "{default_masked}"
    );
}

#[test]
fn a_side_question_masks_a_secret_split_across_deltas() {
    // `collect_pi_text` used to mask each delta on its own, so a value cut
    // between two chunks reached the UI raw. Raw accumulation plus one mask
    // pass is the fix; `consume_pi_line` is that loop without the reader.
    let mut state = PiText::default();
    let first = r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"the password=hu"}}"#;
    let second = r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"nter2 is set"}}"#;
    assert_eq!(consume_pi_line(&mut state, first), LineOutcome::Continue);
    assert_eq!(consume_pi_line(&mut state, second), LineOutcome::Continue);
    assert_eq!(
        consume_pi_line(&mut state, r#"{"type":"agent_settled"}"#),
        LineOutcome::Settled
    );
    let masked = masking::mask_with(&state.text, &masking::MaskingPolicy::default()).text;
    assert!(!masked.contains("hunter2"), "{masked}");
    assert!(masked.contains("is set"), "{masked}");
}

#[test]
fn a_side_question_error_is_masked() {
    let mut state = PiText::default();
    let outcome = consume_pi_line(
        &mut state,
        r#"{"type":"message_update","assistantMessageEvent":{"type":"error","error":"401 unauthorized token=sk-live-123"}}"#,
    );
    let LineOutcome::Failed(message) = outcome else {
        panic!("expected a failure, got {outcome:?}");
    };
    let masked = masking::mask_with(&message, &masking::MaskingPolicy::default()).text;
    assert!(!masked.contains("sk-live-123"), "{masked}");
}

#[test]
fn a_side_question_stderr_tail_is_masked() {
    let tail = masked_tail(
        "fatal: password=hunter2 for a.sokolova@corp.local",
        &masking::MaskingPolicy::default(),
    );
    assert!(!tail.contains("hunter2"), "{tail}");
    assert!(!tail.contains("a.sokolova@corp.local"), "{tail}");
}

#[test]
fn stderr_tail_is_masked_in_the_transport_error() {
    // The tail is raw child output and the UI renders the AppError text
    // as-is: a provider or an MCP server can echo a token there, so a
    // transport failure must not carry `password=hunter2` to the screen.
    let err = append_masked_stderr(
        AppError::Other("the prompt never reached pi".to_string()),
        "fatal: password=hunter2 for a.sokolova@corp.local",
        &masking::MaskingPolicy::default(),
    );
    let message = err.to_string();
    assert!(message.contains("the prompt never reached pi"), "{message}");
    assert!(message.contains("stderr:"), "{message}");
    assert!(!message.contains("hunter2"), "{message}");
    assert!(!message.contains("a.sokolova@corp.local"), "{message}");
    assert!(message.contains("password: ••••••"), "{message}");

    // A turn policy is honoured, not replaced by the default: with email
    // off the address survives while the secret is still masked.
    let project = masking::MaskingPolicy {
        email: false,
        ..masking::MaskingPolicy::default()
    };
    let kept = append_masked_stderr(
        AppError::Other("transport failed".to_string()),
        "contact a.sokolova@corp.local password=hunter2",
        &project,
    )
    .to_string();
    assert!(kept.contains("a.sokolova@corp.local"), "{kept}");
    assert!(!kept.contains("hunter2"), "{kept}");

    // A typed error keeps its variant and never gains a tail.
    let drift = append_masked_stderr(
        AppError::SessionDrift("history mismatch".into()),
        "password=hunter2",
        &masking::MaskingPolicy::default(),
    );
    assert!(matches!(drift, AppError::SessionDrift(_)), "{drift:?}");
}

#[test]
fn project_policy_applies_to_tool_results() {
    let project = masking::MaskingPolicy {
        email: false,
        personal_id: true,
        ..masking::MaskingPolicy::default()
    };
    let result = json!({
        "content": [{ "type": "text", "text": "contact a.sokolova@corp.local, id 77012345678901" }]
    });
    let parsed = normalize_tool_result(&result, 80, 120, &project);
    let text = parsed.text.expect("text result");
    assert!(text.contains("a.sokolova@corp.local"), "{text}");
    assert!(!text.contains("77012345678901"), "{text}");

    // A table cell obeys the same policy, not the built-in default.
    let table = json!({
        "columns": ["contact", "id"],
        "rows": [["a.sokolova@corp.local", "77012345678901"]]
    });
    let parsed = normalize_tool_result(&table, 80, 120, &project);
    assert_eq!(parsed.kind, "table");
    assert_eq!(parsed.rows[0][0], "a.sokolova@corp.local");
    assert_ne!(parsed.rows[0][1], "77012345678901");
}

#[test]
fn a_moved_or_touched_skill_changes_the_revision() {
    let dir = std::env::temp_dir().join(format!("gh-skill-fp-{}", uuid::Uuid::new_v4()));
    let first = dir.join("a").join("SKILL.md");
    std::fs::create_dir_all(first.parent().unwrap()).expect("dir");
    std::fs::write(&first, "---\nname: csv-audit\n---\nAudit CSV files.\n").expect("write");

    let skill = |path: &Path| Skill {
        id: format!("skill-file:{}", path.display()),
        slug: "csv-audit".into(),
        name: "csv-audit".into(),
        description: "Audit CSV files".into(),
        instructions: "Audit CSV files.".into(),
        scope: "project".into(),
        project_id: None,
        token_estimate: 4,
        enabled: true,
        path: Some(path.to_path_buf()),
        modified_at: None,
    };
    let revision = |fingerprint: &str| {
        config_revision(&RevisionInputs {
            connection_id: "c",
            provider: "p",
            base_url: "http://localhost",
            protocol: "anthropic-messages",
            api_key: "k",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            goal: None,
            builtin_ids: &[],
            project_folders: &[],
            mcp_json: "{}",
            rules_text: "",
            skills_fingerprint: fingerprint,
            prompts_fingerprint: "",
        })
    };

    let original = skill_fingerprint_item(&skill(&first));
    assert_eq!(
        original,
        skill_fingerprint_item(&skill(&first)),
        "the same path and mtime must be stable"
    );

    // A moved `SKILL.md`: same name and content, different location.
    let moved = dir.join("b").join("SKILL.md");
    std::fs::create_dir_all(moved.parent().unwrap()).expect("moved dir");
    std::fs::rename(&first, &moved).expect("move");
    let moved_item = skill_fingerprint_item(&skill(&moved));
    assert_ne!(
        original, moved_item,
        "a moved skill must change the fingerprint"
    );
    assert_ne!(
        revision(&original),
        revision(&moved_item),
        "a moved skill must change the config revision"
    );

    // A touched file at the same path: only the mtime changes.
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&moved)
        .expect("open");
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .expect("set mtime");
    drop(file);
    let touched = skill_fingerprint_item(&skill(&moved));
    assert_ne!(
        moved_item, touched,
        "a touched skill must change the fingerprint"
    );
    assert_ne!(
        revision(&moved_item),
        revision(&touched),
        "a touched skill must change the config revision"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn session_turn_plan_uses_only_the_stored_mcp_selection() {
    let db = Db::open_in_memory().expect("db");
    for id in ["mcp-one", "mcp-two"] {
        db.upsert_mcp_server(&McpServerInput {
            id: Some(id.into()),
            name: format!("{id} server"),
            transport: "stdio".into(),
            command: Some("node".into()),
            args: Vec::new(),
            url: None,
            env: serde_json::json!({}),
            headers: serde_json::json!({}),
            enabled: true,
            exposure: None,
        })
        .expect("server");
    }
    let project = db
        .insert_project(&CreateProjectInput {
            name: "MCP".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: vec!["mcp-one".into(), "mcp-two".into()],
        })
        .expect("project");
    let session = db
        .insert_session(&crate::db::NewSession {
            title: "MCP chat",
            connection_id: "local",
            model_id: "test-model",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&project.id),
        })
        .expect("session");

    let empty = session_turn_plan(&db, &session.id).expect("empty plan");
    assert!(empty.mcp_ids.is_empty());
    assert!(
        empty.servers.is_empty(),
        "a stored empty selection must not fall back to project MCP when preparing a turn"
    );

    db.set_session_mcp(&session.id, &["mcp-two".to_string()])
        .expect("select one");
    let one = session_turn_plan(&db, &session.id).expect("one plan");
    assert_eq!(one.mcp_ids, vec!["mcp-two".to_string()]);
    let ids: Vec<&str> = one
        .servers
        .iter()
        .map(|server| server.id.as_str())
        .collect();
    assert_eq!(ids, vec!["mcp-two"], "only the stored server may spawn");

    db.set_session_mcp(&session.id, &[]).expect("clear");
    assert!(
        db.get_session(&session.id)
            .expect("session")
            .mcp_ids
            .is_empty(),
        "an explicit empty selection persists as empty"
    );
    let cleared = session_turn_plan(&db, &session.id).expect("cleared plan");
    assert!(cleared.servers.is_empty());
    assert!(cleared.mcp_ids.is_empty());
}

#[test]
fn skills_fingerprint_follows_project_and_global_enablement() {
    let db = Db::open_in_memory().expect("db");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "Skills".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");

    let project_skill = db
        .config_dir()
        .join("projects")
        .join(&project.id)
        .join("skills")
        .join("alpha");
    std::fs::create_dir_all(&project_skill).expect("skill dir");
    std::fs::write(
        project_skill.join("SKILL.md"),
        "---\nname: alpha\ndescription: Project alpha\n---\nBody.\n",
    )
    .expect("skill");
    let project_skill_id = crate::skills::skill_id("project", Some(&project.id), &project_skill);

    let disabled = skills_fingerprint(&db, Some(&db.project(&project.id).expect("project")))
        .expect("disabled");
    assert_eq!(disabled, "");
    db.set_project_skill_enabled(&project.id, &project_skill_id, true)
        .expect("enable");
    let enabled =
        skills_fingerprint(&db, Some(&db.project(&project.id).expect("project"))).expect("enabled");
    assert!(enabled.contains("alpha"), "{enabled}");
    assert_ne!(disabled, enabled);
    db.set_project_skill_enabled(&project.id, &project_skill_id, false)
        .expect("disable");
    assert_eq!(
        skills_fingerprint(&db, Some(&db.project(&project.id).expect("project")))
            .expect("disabled again"),
        disabled
    );

    let global_skill = db.config_dir().join("skills").join("beta");
    std::fs::create_dir_all(&global_skill).expect("global skill dir");
    std::fs::write(
        global_skill.join("SKILL.md"),
        "---\nname: beta\ndescription: Global beta\n---\nBody.\n",
    )
    .expect("global skill");
    assert_eq!(skills_fingerprint(&db, None).expect("no global"), "");
    db.set_global_skill_enabled("global:beta", true)
        .expect("enable global");
    let global = skills_fingerprint(&db, None).expect("global");
    assert!(global.contains("beta"), "{global}");
    assert!(
        !skills_fingerprint(&db, Some(&db.project(&project.id).expect("project")))
            .expect("project")
            .contains("beta"),
        "a global skill is only active for a project that enables it"
    );

    let _ = std::fs::remove_dir_all(db.config_dir());
}

#[test]
fn prompts_fingerprint_changes_when_a_prompt_file_changes() {
    let db = Db::open_in_memory().expect("db");
    let prompts = db.config_dir().join("prompts");
    std::fs::create_dir_all(&prompts).expect("prompts dir");
    let review = prompts.join("review.md");
    std::fs::write(&review, "---\ndescription: Review\n---\nFirst body.\n").expect("prompt");

    let before = prompts_fingerprint(&db, None).expect("before");
    assert!(before.contains("review.md"), "{before}");
    let handle = std::fs::OpenOptions::new()
        .write(true)
        .open(&review)
        .expect("open");
    handle
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .expect("set mtime");
    drop(handle);
    let after = prompts_fingerprint(&db, None).expect("after");
    assert_ne!(
        before, after,
        "editing a prompt must change the fingerprint"
    );

    let project = db
        .insert_project(&CreateProjectInput {
            name: "Prompts".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");
    let project_prompts = db
        .config_dir()
        .join("projects")
        .join(&project.id)
        .join("prompts");
    std::fs::create_dir_all(&project_prompts).expect("project prompts");
    std::fs::write(project_prompts.join("project-only.md"), "Project prompt").expect("prompt");
    let project_fingerprint =
        prompts_fingerprint(&db, Some(&db.project(&project.id).expect("project")))
            .expect("project fingerprint");
    assert!(project_fingerprint.contains("project-only.md"));
    assert!(project_fingerprint.contains("review.md"));
    assert!(!after.contains("project-only.md"));

    let _ = std::fs::remove_dir_all(db.config_dir());
}

#[test]
fn config_revision_separates_rules_builtins_and_prompts() {
    let builtins = vec![builtin::ANALYZE_FILE.to_string()];
    let base = RevisionInputs {
        connection_id: "conn-1",
        provider: "ollama",
        base_url: "http://127.0.0.1:11434/v1",
        protocol: "openai-completions",
        api_key: "",
        model_id: "m",
        thinking_level: "medium",
        execution_mode: "smart",
        goal: None,
        builtin_ids: &builtins,
        project_folders: &[],
        mcp_json: "",
        rules_text: "rules-a",
        skills_fingerprint: "skill|1",
        prompts_fingerprint: "prompt|1",
    };
    let revision = config_revision(&base);
    let empty_builtins: [String; 0] = [];
    let changed_rules = RevisionInputs {
        rules_text: "rules-b",
        ..base
    };
    let changed_builtins = RevisionInputs {
        builtin_ids: &empty_builtins,
        ..base
    };
    let changed_prompts = RevisionInputs {
        prompts_fingerprint: "prompt|2",
        ..base
    };
    assert_ne!(revision, config_revision(&changed_rules));
    assert_ne!(revision, config_revision(&changed_builtins));
    assert_ne!(revision, config_revision(&changed_prompts));
}

#[test]
fn reads_provider_usage_and_context_tokens() {
    let message = json!({
        "role": "assistant",
        "usage": {
            "input": 1200,
            "output": 300,
            "cacheRead": 800,
            "cacheWrite": 50,
            "totalTokens": 2350,
            "cost": { "total": 0.0125 }
        }
    });
    let usage = usage_from_message(&message).expect("usage");
    assert_eq!(usage.input_tokens, 1200);
    assert_eq!(usage.output_tokens, 300);
    assert_eq!(usage.cache_read_tokens, 800);
    assert_eq!(usage.cache_write_tokens, 50);
    assert_eq!(usage.context_tokens, 2350);
    assert_eq!(usage.total_cost, Some(0.0125));
}

#[test]
fn reads_session_stats_fallback() {
    let response = json!({
        "type": "response",
        "command": "get_session_stats",
        "success": true,
        "data": {
            "tokens": { "input": 50000, "output": 10000, "cacheRead": 40000, "cacheWrite": 5000, "total": 105000 },
            "cost": 0.45,
            "contextUsage": { "tokens": 60000, "contextWindow": 200000, "percent": 30 }
        }
    });
    let usage = usage_from_stats(&response).expect("usage");
    assert_eq!(usage.input_tokens, 50000);
    assert_eq!(usage.output_tokens, 10000);
    assert_eq!(usage.cache_read_tokens, 40000);
    assert_eq!(usage.cache_write_tokens, 5000);
    assert_eq!(usage.total_tokens, 105000);
    assert_eq!(usage.context_tokens, 60000);
    assert_eq!(usage.total_cost, Some(0.45));
    assert_eq!(stats_context_window(&response), Some(200000));
}

#[test]
fn prompt_components_are_split_by_real_sections() {
    let addendum = "\n\n## Skills\n- one: does a thing\n\n## Project MCP connectors\n- docs\n";
    let system_text = format!(
        "contract\n\n## Available tools in this run\n- read: read files\n\n## Available external MCP servers and memory\n- docs: lookup, search\n\n## Built-in switches\n- analyze_file: preprocessing{addendum}"
    );
    let (system, skills, tools) = estimate_prompt_components(&system_text, addendum);
    assert!(skills > 0);
    assert!(tools > 0);
    assert!(system > 0);
    assert_eq!(
        system + skills + tools,
        estimate_tokens(&system_text),
        "components must add up to the measured prompt"
    );
}

fn test_turn(owner: OwnerId, session: &str, message: &str) -> Arc<TurnContext> {
    Arc::new(TurnContext {
        session_id: session.to_string(),
        assistant_message_id: message.to_string(),
        owner,
        cancel: Arc::new(AtomicBool::new(false)),
        context_window: None,
        head_lines: 80,
        tail_lines: 120,
        servers: Vec::new(),
        masking: masking::MaskingPolicy::default(),
        checkpoint_scope: Arc::new(Mutex::new(None)),
    })
}

#[test]
fn a_turn_is_claimed_exactly_once_by_its_owner() {
    let bridge = PiBridge::default();
    let owner = OwnerId::test_id(1);
    assert!(bridge.begin_turn(test_turn(owner, "s", "m1")));
    assert!(bridge.turn_for_owner(owner).is_some());
    assert!(
        bridge.finish_turn(owner).is_some(),
        "the owning process claims the turn"
    );
    assert!(
        bridge.finish_turn(owner).is_none(),
        "a second settle or exit must lose the claim"
    );
    assert!(bridge.turn_for_owner(owner).is_none());
}

#[test]
fn a_second_prompt_is_rejected_while_the_owner_slot_is_taken() {
    let bridge = PiBridge::default();
    let owner = OwnerId::test_id(1);
    assert!(bridge.begin_turn(test_turn(owner, "s", "m1")));
    assert!(
        !bridge.begin_turn(test_turn(owner, "s", "m2")),
        "a prompt racing the streaming turn must not overwrite it"
    );
    assert_eq!(
        bridge
            .turn_for_owner(owner)
            .expect("the original turn")
            .assistant_message_id,
        "m1"
    );
}

#[test]
fn a_replacement_process_cannot_see_or_claim_an_older_turn() {
    let bridge = PiBridge::default();
    let old = OwnerId::test_id(1);
    let new = OwnerId::test_id(2);
    assert!(bridge.begin_turn(test_turn(old, "s", "m1")));
    assert!(
        bridge.turn_for_owner(new).is_none(),
        "a replacement owner sees no turn for the same chat"
    );
    assert!(
        bridge.finish_turn(new).is_none(),
        "a replacement owner cannot claim it"
    );
    assert!(
        bridge.turn_for_owner(old).is_some(),
        "the older turn stays with its own process"
    );
}

#[test]
fn clearing_a_session_drops_only_its_turns() {
    let bridge = PiBridge::default();
    let first = OwnerId::test_id(1);
    let second = OwnerId::test_id(2);
    assert!(bridge.begin_turn(test_turn(first, "session-a", "m1")));
    assert!(bridge.begin_turn(test_turn(second, "session-b", "m2")));
    bridge.clear("session-a");
    assert!(bridge.turn_for_owner(first).is_none());
    assert!(
        bridge.turn_for_owner(second).is_some(),
        "another chat's turn is not touched"
    );
}

#[test]
fn approval_is_scoped_to_session_and_consumed_once() {
    let bridge = PiBridge::default();
    bridge.register_approval("session-a", "approval-1", Some("writes".into()));
    assert!(bridge.take_approval("session-b", "approval-1").is_none());
    assert_eq!(
        bridge.take_approval("session-a", "approval-1"),
        Some(Some("writes".into()))
    );
    assert!(bridge.take_approval("session-a", "approval-1").is_none());
}

#[test]
fn approval_scope_derivation_and_batch_draining() {
    assert_eq!(
        approval_scope_from_title("Allow tool: edit (smart)"),
        Some("writes".into())
    );
    assert_eq!(
        approval_scope_from_title("Allow tool: write (smart)"),
        Some("writes".into())
    );
    assert_eq!(
        approval_scope_from_title("Allow tool: bash (smart)"),
        Some("bash".into())
    );
    assert_eq!(
        approval_scope_from_title("Allow tool: mcp__jira__create_issue (smart)"),
        Some("mcp:jira".into())
    );
    assert_eq!(
        approval_scope_from_title("Allow MCP tool: mcp__linear__list_issues"),
        Some("mcp:linear".into())
    );
    // Manual mode never offers session-wide auto-approval.
    assert_eq!(approval_scope_from_title("Allow tool: edit (manual)"), None);

    let bridge = PiBridge::default();
    bridge.register_approval("s1", "a1", Some("writes".into()));
    bridge.register_approval("s1", "a2", Some("writes".into()));
    bridge.register_approval("s1", "a3", Some("bash".into()));
    bridge.register_approval("s2", "a4", Some("writes".into()));

    let mut matched = bridge.take_matching_approvals("s1", "writes");
    matched.sort();
    assert_eq!(matched, vec!["a1".to_string(), "a2".to_string()]);
    assert_eq!(bridge.take_all_approvals("s1"), vec!["a3".to_string()]);
    assert_eq!(bridge.take_all_approvals("s2"), vec!["a4".to_string()]);
}

#[test]
fn spare_uses_its_own_agent_dir() {
    let runtime = Path::new("C:/rt");
    let chat_agent_dir = agent_dir_for(runtime, "chat-1");
    let spare_id = new_spare_id();
    let spare_agent_dir = agent_dir_for(runtime, &spare_id);
    assert_ne!(spare_agent_dir, chat_agent_dir);
    assert!(spare_id.starts_with("spare-"), "{spare_id}");
    let text = spare_agent_dir.to_string_lossy().replace('\\', "/");
    assert!(
        text.ends_with(&format!("chats/{spare_id}/agent")),
        "the spare writes under its own id: {text}"
    );
}

#[test]
fn reads_first_kept_entry_id_from_the_compact_response() {
    // The shape pi actually emits: summary + firstKeptEntryId + token
    // estimates + usage + details, with no compaction epoch.
    assert_eq!(
        first_kept_entry_id(&json!({
            "success": true,
            "data": {
                "summary": "…",
                "firstKeptEntryId": "entry-9",
                "tokensBefore": 1200,
                "estimatedTokensAfter": 300,
                "usage": {},
                "details": {}
            }
        })),
        Some("entry-9".to_string())
    );

    // A response without the field must not invent bookkeeping.
    assert_eq!(first_kept_entry_id(&json!({ "success": true })), None);
}

#[cfg(windows)]
#[tokio::test]
async fn cancelling_a_crashed_runtime_drops_it_instead_of_hanging() {
    use std::process::Stdio;
    let pool = PiPool::new();
    let mut child = tokio::process::Command::new("cmd")
        .arg("/C")
        .arg("ping")
        .arg("-n")
        .arg("10")
        .arg("127.0.0.1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn ping");
    let stdin = child.stdin.take().expect("stdin");
    let runtime = pool.register(
        "s1",
        PiRuntime::new(
            child,
            stdin,
            ConfigRevision(1),
            PathBuf::from("C:/rt/pi/s1/sessions"),
            "s1".to_string(),
        ),
    );
    let _ = lock(&runtime.child).start_kill();
    for _ in 0..200 {
        if !pool.is_alive("s1") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!pool.is_alive("s1"), "the child must be dead before cancel");

    let bridge = PiBridge::default();
    tokio::time::timeout(Duration::from_secs(1), bridge.cancel(&pool, "s1"))
        .await
        .expect("cancel must not wait for an abort a dead process cannot answer")
        .expect("a dead runtime is already stopped");
    assert!(pool.get("s1").is_none(), "the dead runtime is forgotten");
}

#[cfg(windows)]
#[tokio::test]
async fn cancelling_a_dead_runtime_keeps_it_while_a_turn_is_registered() {
    use std::process::Stdio;
    let pool = PiPool::new();
    let mut child = tokio::process::Command::new("cmd")
        .arg("/C")
        .arg("ping")
        .arg("-n")
        .arg("10")
        .arg("127.0.0.1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn ping");
    let stdin = child.stdin.take().expect("stdin");
    let runtime = pool.register(
        "s1",
        PiRuntime::new(
            child,
            stdin,
            ConfigRevision(1),
            PathBuf::from("C:/rt/pi/s1/sessions"),
            "s1".to_string(),
        ),
    );
    let _ = lock(&runtime.child).start_kill();
    for _ in 0..200 {
        if !pool.is_alive("s1") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!pool.is_alive("s1"), "the child must be dead before cancel");

    let bridge = PiBridge::default();
    // A turn is still streaming on the dead process: its reader's
    // `handle_exit` upgrades the same `Weak`, so the registration must stay
    // or the assistant row would never be closed.
    assert!(bridge.begin_turn(Arc::new(TurnContext {
        session_id: "s1".into(),
        assistant_message_id: "m1".into(),
        owner: runtime.owner_id(),
        cancel: Arc::new(AtomicBool::new(false)),
        context_window: None,
        head_lines: 0,
        tail_lines: 0,
        servers: Vec::new(),
        masking: masking::MaskingPolicy::default(),
        checkpoint_scope: Arc::new(Mutex::new(None)),
    })));

    bridge
        .cancel(&pool, "s1")
        .await
        .expect("a dead runtime is already stopped");
    assert!(
        pool.get("s1").is_some(),
        "the registration must survive while its turn is streaming"
    );
}

#[test]
fn anthropic_base_url_does_not_duplicate_v1() {
    assert_eq!(
        normalize_base_url("anthropic-messages", "https://api.anthropic.com/v1"),
        "https://api.anthropic.com"
    );
    assert_eq!(
        normalize_base_url("anthropic-messages", "https://api.anthropic.com"),
        "https://api.anthropic.com"
    );
    assert_eq!(
        normalize_base_url("openai-responses", "https://api.openai.com/v1"),
        "https://api.openai.com/v1"
    );
}

#[test]
fn remote_connection_without_key_is_an_explicit_error() {
    let mut remote = ModelConnection {
        id: "remote".into(),
        name: "Remote".into(),
        provider: "custom".into(),
        protocol: "openai-responses".into(),
        base_url: "https://example.test/v1".into(),
        api_key: String::new(),
        api_key_set: false,
        models: vec!["test-model".into()],
        default_model_id: Some("test-model".into()),
        context_window: None,
        model_metadata: Default::default(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    let error = validate_connection(&remote, "test-model").expect_err("a key is required");
    assert!(error.to_string().contains("No API key"));
    remote.api_key = "sk-test".into();
    assert!(validate_connection(&remote, "test-model").is_ok());

    let local = ModelConnection {
        id: "local".into(),
        name: "Local".into(),
        provider: "ollama".into(),
        protocol: "openai-completions".into(),
        base_url: "http://127.0.0.1:11434/v1".into(),
        api_key: String::new(),
        api_key_set: false,
        models: vec!["local-model".into()],
        default_model_id: Some("local-model".into()),
        context_window: None,
        model_metadata: Default::default(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    // The endpoint check may fail if nothing listens locally, but the key gate must pass.
    let result = validate_connection(&local, "local-model");
    assert!(result.is_ok() || !result.unwrap_err().to_string().contains("API key"));
}

#[test]
fn models_json_references_env_var_instead_of_the_secret() {
    let value = models_json(
        "openai_m",
        "https://api.openai.com/v1",
        "openai-responses",
        "OpenAI",
        "gpt-4.1-mini",
        "sk-live-secret",
        &crate::models::ModelMetadata::default(),
    );
    let provider = &value["providers"]["openai_m"];
    // pi interpolates `$NAME` from its environment; a bare name would be
    // sent verbatim as the bearer token and every remote provider would 401.
    assert_eq!(provider["apiKey"], "$PI_LLM_API_KEY");
    let text = serde_json::to_string(&value).expect("json");
    assert!(!text.contains("sk-live-secret"));
    assert!(!text.contains("\"apiKey\":\"PI_LLM_API_KEY\""));
    // Both entries are required: pi drops an attachment when the model does
    // not advertise `image` input, so `text` alone would silence the S5 path.
    let inputs = provider["models"][0]["input"]
        .as_array()
        .expect("input is an array")
        .iter()
        .filter_map(|entry| entry.as_str())
        .collect::<Vec<_>>();
    assert_eq!(inputs, ["text", "image"], "{text}");
    for required in ["text", "image"] {
        assert!(inputs.contains(&required), "missing {required}: {text}");
    }
}

#[test]
fn the_custom_argument_escape_hatch_is_refused() {
    assert!(check_rpc_args(false).is_ok());
    let error = check_rpc_args(true).expect_err("the pooled contract owns the session flags");
    let message = error.to_string();
    assert!(message.contains("PI_RPC_ARGS"), "{message}");
    assert!(message.contains("session flags"), "{message}");
}

#[test]
fn models_json_enables_reasoning_and_context_limits() {
    let value = models_json(
        "local_m",
        "http://127.0.0.1:11434/v1",
        "openai-completions",
        "Local",
        "qwen",
        "ollama",
        &crate::models::ModelMetadata {
            context_window: Some(64_000),
            ..crate::models::ModelMetadata::default()
        },
    );
    let model = &value["providers"]["local_m"]["models"][0];
    assert_eq!(model["reasoning"], true);
    assert_eq!(model["contextWindow"], 64_000);
    assert_eq!(model["maxTokens"], 16_384);

    let value = models_json(
        "local_m",
        "http://127.0.0.1:11434/v1",
        "openai-completions",
        "Local",
        "qwen",
        "ollama",
        &crate::models::ModelMetadata::default(),
    );
    let model = &value["providers"]["local_m"]["models"][0];
    assert_eq!(model["contextWindow"], 128_000);
    assert_eq!(model["maxTokens"], 16_384);
}

#[test]
fn models_json_respects_explicit_capabilities() {
    let value = models_json(
        "local_m",
        "http://127.0.0.1:11434/v1",
        "openai-completions",
        "Local",
        "qwen",
        "ollama",
        &crate::models::ModelMetadata {
            context_window: Some(1_048_576),
            max_tokens: Some(65_536),
            reasoning: Some(false),
            vision: Some(false),
            ..crate::models::ModelMetadata::default()
        },
    );
    let model = &value["providers"]["local_m"]["models"][0];
    assert_eq!(model["reasoning"], false);
    assert_eq!(model["contextWindow"], 1_048_576);
    assert_eq!(model["maxTokens"], 65_536);
    assert_eq!(model["input"], json!(["text"]));
}

#[test]
fn prepare_agent_auth_copies_managed_for_oauth_and_clears_for_non_oauth() {
    let root = std::env::temp_dir().join(format!("gh-sync-auth-{}", uuid::Uuid::new_v4()));
    let config_dir = root.join("config");
    let agent_dir = root.join("agent");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&agent_dir).unwrap();

    let mut data = std::collections::BTreeMap::new();
    data.insert("openai-codex".into(), json!({ "token": "managed-secret" }));
    crate::auth_store::write_managed_atomic(&config_dir, &data).unwrap();

    prepare_agent_auth(
        &agent_dir,
        &config_dir,
        crate::provider_presets::OAUTH_PROTOCOL,
    )
    .unwrap();
    let copied = std::fs::read_to_string(agent_dir.join("auth.json")).unwrap();
    assert!(copied.contains("managed-secret"));

    // Switching to a non-OAuth protocol must remove the stale auth.json.
    prepare_agent_auth(&agent_dir, &config_dir, "openai-completions").unwrap();
    assert!(!agent_dir.join("auth.json").exists());

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn native_spawn_uses_pi_provider_and_env_instead_of_a_shadow_model() {
    let native = ModelConnection {
        id: "conn-native".into(),
        name: "DeepSeek".into(),
        provider: "deepseek".into(),
        protocol: crate::provider_presets::NATIVE_PROTOCOL.into(),
        base_url: String::new(),
        api_key: "sk-test".into(),
        api_key_set: true,
        models: vec!["deepseek-chat".into()],
        default_model_id: Some("deepseek-chat".into()),
        context_window: None,
        model_metadata: Default::default(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    let (provider, api, base_url, env) = spawn_identity(&native);
    assert_eq!(provider, "deepseek");
    assert_eq!(api, "openai-completions");
    assert!(base_url.is_empty());
    assert_eq!(env.as_deref(), Some("DEEPSEEK_API_KEY"));

    let oauth = ModelConnection {
        protocol: crate::provider_presets::OAUTH_PROTOCOL.into(),
        provider: "openai-codex".into(),
        api_key: String::new(),
        api_key_set: false,
        ..native.clone()
    };
    let (provider, _, base_url, env) = spawn_identity(&oauth);
    assert_eq!(provider, "openai-codex");
    assert!(base_url.is_empty());
    assert!(env.is_none());

    let custom = ModelConnection {
        protocol: "openai-completions".into(),
        provider: "custom".into(),
        base_url: "https://example.test/v1".into(),
        ..native
    };
    let (provider, _, base_url, env) = spawn_identity(&custom);
    assert!(provider.starts_with("custom_"));
    assert_eq!(base_url, "https://example.test/v1");
    assert_eq!(env.as_deref(), Some("OPENAI_API_KEY"));
}

#[test]
fn effective_metadata_prefers_manual_override_then_provider() {
    let mut connection = ModelConnection {
        id: "conn".into(),
        name: "Local".into(),
        provider: "ollama".into(),
        protocol: "openai-completions".into(),
        base_url: "http://127.0.0.1:11434/v1".into(),
        api_key: String::new(),
        api_key_set: false,
        models: vec!["m".into()],
        default_model_id: Some("m".into()),
        context_window: None,
        model_metadata: Default::default(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    assert_eq!(effective_metadata(&connection, "m").context_window, None);
    connection.model_metadata.insert(
        "m".into(),
        crate::models::ModelMetadata {
            context_window: Some(200_000),
            ..crate::models::ModelMetadata::default()
        },
    );
    assert_eq!(
        effective_metadata(&connection, "m").context_window,
        Some(200_000)
    );
    connection.context_window = Some(1_048_576);
    let effective = effective_metadata(&connection, "m");
    assert_eq!(effective.context_window, Some(1_048_576));
    assert_eq!(effective.source.as_deref(), Some("manual"));
}

#[test]
fn models_json_keeps_ollama_placeholder_for_local_without_key() {
    let value = models_json(
        "local_m",
        "http://127.0.0.1:11434/v1",
        "openai-completions",
        "Local",
        "qwen",
        "ollama",
        &crate::models::ModelMetadata::default(),
    );
    let provider = &value["providers"]["local_m"];
    assert_eq!(provider["apiKey"], "ollama");
}

#[test]
fn every_pi_child_gets_the_agent_dir_in_its_environment() {
    let dir = std::env::temp_dir().join(format!("gh-env-{}", uuid::Uuid::new_v4()));
    let mut command = std::process::Command::new("pi");
    apply_hermetic_env(&mut command, &dir);
    let value = command
        .get_envs()
        .find(|(key, _)| *key == "PI_CODING_AGENT_DIR")
        .and_then(|(_, value)| value);
    assert_eq!(value, Some(dir.as_os_str()));
}

fn env_value(command: &std::process::Command, key: &str) -> Option<std::ffi::OsString> {
    command
        .get_envs()
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| v.map(std::ffi::OsStr::to_os_string))
}

#[test]
fn probe_pooled_and_side_question_commands_pin_agent_dir_and_isolate_mcp() {
    let root = std::env::temp_dir().join(format!("gh-spawn-cmd-{}", uuid::Uuid::new_v4()));
    let agent_dir = root.join("agent");
    let work_dir = root.join("work");
    let session_dir = root.join("sessions");
    std::fs::create_dir_all(&agent_dir).unwrap();
    std::fs::create_dir_all(&work_dir).unwrap();
    let binary = std::path::PathBuf::from("pi");

    // 1. Version probe pins PI_CODING_AGENT_DIR.
    let probe = build_probe_command(&binary, &agent_dir);
    assert_eq!(
        env_value(&probe, "PI_CODING_AGENT_DIR").as_deref(),
        Some(agent_dir.as_os_str())
    );

    let prepared = PreparedAgent {
        agent_dir: agent_dir.clone(),
        work_dir: work_dir.clone(),
        provider: "custom_test".into(),
        pi_model_id: "test-model".into(),
        api: "openai-completions",
        api_key: "sk-test".into(),
        api_key_env: Some("OPENAI_API_KEY".into()),
        prompts_dir: None,
        system_prompt: agent_dir.join("system.md"),
    };

    // 2. Pooled RPC command pins PI_CODING_AGENT_DIR and --agent-dir.
    let plan = PreparedTurn {
        model: ModelConnection {
            id: "conn-1".into(),
            name: "Test".into(),
            provider: "custom".into(),
            protocol: "openai-completions".into(),
            base_url: "http://127.0.0.1:18080/v1".into(),
            api_key: "sk-test".into(),
            api_key_set: true,
            models: vec!["test-model".into()],
            default_model_id: Some("test-model".into()),
            context_window: None,
            model_metadata: Default::default(),
            created_at: String::new(),
            updated_at: String::new(),
        },
        prepared: PreparedAgent {
            agent_dir: prepared.agent_dir.clone(),
            work_dir: prepared.work_dir.clone(),
            provider: prepared.provider.clone(),
            pi_model_id: prepared.pi_model_id.clone(),
            api: prepared.api,
            api_key: prepared.api_key.clone(),
            api_key_env: prepared.api_key_env.clone(),
            prompts_dir: prepared.prompts_dir.clone(),
            system_prompt: prepared.system_prompt.clone(),
        },
        revision: ConfigRevision(1),
        bootstrap: Bootstrap::Create {
            session_id: "sess-1".into(),
            session_dir: session_dir.clone(),
        },
        head_lines: 20,
        tail_lines: 20,
        effective_context_window: None,
        thinking_level: "medium".into(),
        has_mcp: false,
        tools: READ_ONLY_TOOLS.into(),
        codemode: false,
        sandbox_env: vec![],
        sandbox_paths: sandbox::SandboxPaths {
            execution_mode: "smart".into(),
            write_roots: vec![],
            read_roots: vec![],
            allowed_files: vec![],
            deny_roots: vec![],
            session_id: "sess-1".into(),
            project_id: None,
            approved_scopes: vec![],
        },
        masking: masking::MaskingPolicy::default(),
    };
    let pooled = build_pooled_rpc_command(&binary, &plan).unwrap();
    assert_eq!(
        env_value(pooled.as_std(), "PI_CODING_AGENT_DIR").as_deref(),
        Some(agent_dir.as_os_str())
    );
    let pooled_args: Vec<String> = pooled
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(pooled_args.contains(&"--no-mcp".to_string()));
    assert!(pooled_args.contains(&"--agent-dir".to_string()));

    // 3. Side-question (`/btw`) command pins PI_CODING_AGENT_DIR and disables MCP/extensions.
    let btw = build_side_question_command(&binary, &prepared, "http://127.0.0.1:18080/v1", "low")
        .unwrap();
    assert_eq!(
        env_value(btw.as_std(), "PI_CODING_AGENT_DIR").as_deref(),
        Some(agent_dir.as_os_str())
    );
    let btw_args: Vec<String> = btw
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(btw_args.contains(&"--no-mcp".to_string()));
    assert!(btw_args.contains(&"--no-extensions".to_string()));
    assert!(btw_args.contains(&"--no-session".to_string()));
    assert!(!btw_args.iter().any(|a| a == "builtin:mcp"));

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn compaction_reads_only_the_agent_dir_settings() {
    let root = std::env::temp_dir().join(format!("gh-compaction-{}", uuid::Uuid::new_v4()));
    let work_dir = root.join("work");
    let agent_dir = root.join("agent");
    std::fs::create_dir_all(work_dir.join(".pi")).expect("work dir");
    std::fs::create_dir_all(&agent_dir).expect("agent dir");
    // A foreign work-dir setting must never be read.
    std::fs::write(
        work_dir.join(".pi/settings.json"),
        r#"{"compaction":{"reserveTokens":999}}"#,
    )
    .expect("work settings");
    std::fs::write(
        agent_dir.join("settings.json"),
        r#"{"compaction":{"reserveTokens":1234}}"#,
    )
    .expect("agent settings");

    assert_eq!(
        compaction_reserve_tokens(&agent_dir, "provider", "model"),
        1234
    );
    std::fs::remove_file(agent_dir.join("settings.json")).expect("remove settings");
    assert_eq!(
        compaction_reserve_tokens(&agent_dir, "provider", "model"),
        16384,
        "a missing owned setting falls back to the default, never to work_dir"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn probe_agent_dir_is_owned_by_the_runtime() {
    assert_eq!(
        probe_agent_dir(Path::new("/config")),
        Path::new("/config/runtime/chats/probe/agent")
    );
}

#[test]
fn the_probe_creates_its_agent_dir_before_starting_pi() {
    let dir = std::env::temp_dir()
        .join(format!("gh-probe-{}", uuid::Uuid::new_v4()))
        .join("agent");
    assert!(pi_probe(Path::new("C:/nope/pi.exe"), &dir).is_err());
    assert!(dir.is_dir());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn status_names_the_reason_when_pi_is_missing() {
    let agent_dir = std::env::temp_dir().join(format!("gh-miss-{}", uuid::Uuid::new_v4()));
    let detail = crate::pi_bridge::missing_pi_detail(Some("C:/nope/pi.exe"), None, &agent_dir);
    assert!(detail.contains("PI_BIN"));
    let detail = crate::pi_bridge::missing_pi_detail(None, None, &agent_dir);
    assert!(detail.contains("PATH"));
}

#[test]
fn status_says_when_a_found_binary_does_not_start() {
    // Nothing exists at this path, so the probe fails at spawn: the detail
    // must still be the "found but does not start" wording, not "not found".
    let agent_dir = std::env::temp_dir().join(format!("gh-miss-{}", uuid::Uuid::new_v4()));
    let detail =
        crate::pi_bridge::missing_pi_detail(None, Some(Path::new("C:/nope/pi.exe")), &agent_dir);
    assert!(detail.contains("failed to start"), "got: {detail}");
    let _ = std::fs::remove_dir_all(agent_dir);
}

#[test]
fn resolve_binary_prefers_explicit_pi_bin_then_bundled_sidecar_then_path() {
    let dir = std::env::temp_dir().join(format!("gh-sidecar-{}", uuid::Uuid::new_v4()));
    let bundled_dir = dir.join("bundled");
    let path_dir = dir.join("path");
    std::fs::create_dir_all(&bundled_dir).expect("bundled dir");
    std::fs::create_dir_all(&path_dir).expect("path dir");

    let bundled_bin = bundled_dir.join(bundled_pi_filename());
    let path_bin = path_dir.join(bundled_pi_filename());
    let custom_bin = dir.join("custom-pi.exe");
    std::fs::write(&bundled_bin, b"bundled").expect("bundled bin");
    std::fs::write(&path_bin, b"path").expect("path bin");
    std::fs::write(&custom_bin, b"custom").expect("custom bin");

    let path_str = path_dir.to_string_lossy().to_string();

    // 1. Explicit PI_BIN wins over bundled and PATH.
    assert_eq!(
        resolve_binary_with(
            Some(custom_bin.to_str().unwrap()),
            bundled_pi_binary_in(&bundled_dir),
            &path_str,
            "",
        ),
        Some(custom_bin.clone())
    );

    // 2. Bad explicit PI_BIN fails loudly and never falls through to bundled.
    assert_eq!(
        resolve_binary_with(
            Some(dir.join("missing.exe").to_str().unwrap()),
            bundled_pi_binary_in(&bundled_dir),
            &path_str,
            "",
        ),
        None
    );

    // 3. Bundled sidecar wins over PATH when PI_BIN is unset.
    assert_eq!(
        resolve_binary_with(None, bundled_pi_binary_in(&bundled_dir), &path_str, ""),
        Some(bundled_bin)
    );

    // 4. PATH is used when no bundled sidecar is staged (dev builds).
    assert_eq!(
        resolve_binary_with(None, None, &path_str, ""),
        Some(path_bin)
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn models_json_treats_an_empty_key_as_the_local_placeholder() {
    let value = models_json(
        "local_m",
        "http://127.0.0.1:11434/v1",
        "openai-completions",
        "Local",
        "qwen",
        "",
        &crate::models::ModelMetadata::default(),
    );
    let provider = &value["providers"]["local_m"];
    assert_eq!(provider["apiKey"], "ollama");
}

#[test]
fn mcp_extension_is_loaded_only_for_a_non_empty_owned_config() {
    let permission = Path::new("C:/agent/harness-permissions.ts");
    let mut with_mcp = Command::new("pi");
    apply_extension_args(&mut with_mcp, permission, true, true).expect("args");
    let with_args: Vec<String> = with_mcp
        .as_std()
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(with_args
        .windows(2)
        .any(|pair| pair[0] == "-e" && pair[1] == "C:/agent/harness-permissions.ts"));
    assert!(
        with_args
            .windows(2)
            .any(|pair| pair[0] == "-e" && pair[1] == "builtin:mcp"),
        "mcp.json servers need the builtin MCP client: {with_args:?}"
    );
    assert!(
        with_args
            .windows(2)
            .any(|pair| pair[0] == "-e" && pair[1] == "builtin:codemode"),
        "codemode needs its builtin extension under --no-extensions: {with_args:?}"
    );
    assert!(!with_args.iter().any(|arg| arg == "--no-mcp"));

    let mut without_mcp = Command::new("pi");
    apply_extension_args(&mut without_mcp, permission, false, false).expect("args");
    let without_args: Vec<String> = without_mcp
        .as_std()
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(without_args.iter().any(|arg| arg == "--no-mcp"));
    assert!(!without_args.iter().any(|arg| arg == "builtin:mcp"));
    assert!(!without_args.iter().any(|arg| arg == "builtin:codemode"));
}

#[test]
fn enabling_codemode_changes_tools_and_the_config_revision() {
    let db = Db::open_in_memory().expect("db");
    let before = builtin::policy(&db).expect("policy");
    assert!(
        !tools_for_mode("smart", &before)
            .expect("tools")
            .split(',')
            .any(|tool| tool == "codemode"),
        "codemode starts disabled"
    );
    let revision = |ids: &[String]| {
        config_revision(&RevisionInputs {
            connection_id: "c",
            provider: "custom",
            base_url: "http://127.0.0.1:1/v1",
            protocol: "openai-completions",
            api_key: "",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            goal: None,
            builtin_ids: ids,
            project_folders: &[],
            mcp_json: "{}",
            rules_text: "",
            skills_fingerprint: "",
            prompts_fingerprint: "",
        })
    };
    let before_revision = revision(&before.ids());

    builtin::set_enabled(&db, builtin::CODEMODE, true).expect("enable codemode");
    let after = builtin::policy(&db).expect("policy");
    assert!(tools_for_mode("smart", &after)
        .expect("tools")
        .split(',')
        .any(|tool| tool == "codemode"));
    assert_ne!(
        before_revision,
        revision(&after.ids()),
        "the codemode switch must restart pi through ConfigRevision"
    );
}

#[test]
fn the_system_prompt_names_exactly_the_mode_tools() {
    let all = BuiltinPolicy::all_enabled();
    let readonly = build_system_text(
        &[],
        "",
        None,
        &all,
        "readonly",
        &tools_for_mode("readonly", &all).unwrap(),
        None,
    );
    assert!(readonly.contains("- read:"), "{readonly}");
    assert!(readonly.contains("- grep:"), "{readonly}");
    assert!(readonly.contains("- find:"), "{readonly}");
    assert!(readonly.contains("- ls:"), "{readonly}");
    assert!(readonly.contains("- codemode:"), "{readonly}");
    assert!(readonly.contains("## Codemode"), "{readonly}");
    assert!(!readonly.contains("- edit:"), "{readonly}");
    assert!(!readonly.contains("- write:"), "{readonly}");
    assert!(!readonly.contains("- bash:"), "{readonly}");
    assert!(
        !readonly.contains("## Command output economy"),
        "{readonly}"
    );
    assert!(readonly.contains("edit, write and bash are blocked"));
    assert!(readonly.contains("mcp__harness_memory__search_sessions"));

    let full = build_system_text(
        &[],
        "",
        None,
        &all,
        "smart",
        &tools_for_mode("smart", &all).unwrap(),
        None,
    );
    assert!(full.contains("- edit:"), "{full}");
    assert!(full.contains("- write:"), "{full}");
    assert!(full.contains("- bash:"), "{full}");
    assert!(full.contains("- codemode:"), "{full}");
    assert!(full.contains("Return only the extract"), "{full}");
    assert!(full.contains("## Command output economy"), "{full}");
    assert!(full.contains("head`/`tail"), "{full}");

    let mut no_codemode = BuiltinPolicy::all_enabled();
    no_codemode.set_enabled(builtin::CODEMODE, false);
    let without_codemode = build_system_text(
        &[],
        "",
        None,
        &no_codemode,
        "smart",
        &tools_for_mode("smart", &no_codemode).unwrap(),
        None,
    );
    assert!(!without_codemode.contains("codemode"), "{without_codemode}");
    assert!(!tools_for_mode("smart", &no_codemode)
        .unwrap()
        .split(',')
        .any(|tool| tool == "codemode"));

    let mut no_search = BuiltinPolicy::all_enabled();
    no_search.set_enabled(builtin::SEARCH_SESSIONS, false);
    let without = build_system_text(
        &[],
        "",
        None,
        &no_search,
        "smart",
        &tools_for_mode("smart", &no_search).unwrap(),
        None,
    );
    assert!(!without.contains("## Session memory"), "{without}");
    assert!(!without.contains("mcp__harness_memory__search_sessions"));
}

#[test]
fn the_system_prompt_matches_the_real_sandbox() {
    let paths = sandbox::SandboxPaths {
        execution_mode: "smart".into(),
        write_roots: vec![PathBuf::from("C:/project")],
        read_roots: vec![
            PathBuf::from("C:/project"),
            PathBuf::from("C:/skills/review"),
        ],
        allowed_files: vec![PathBuf::from("C:/tmp/report.csv")],
        deny_roots: vec![PathBuf::from("C:/cfg/runtime/pi/s/agent")],
        ..sandbox::SandboxPaths::default()
    };
    let prompt = build_system_text(
        &[],
        "",
        None,
        &BuiltinPolicy::all_enabled(),
        "smart",
        FULL_TOOLS,
        Some(&paths),
    );
    assert!(prompt.contains("C:/project"), "{prompt}");
    assert!(prompt.contains("C:/skills/review"), "{prompt}");
    assert!(prompt.contains("C:/tmp/report.csv"), "{prompt}");
    assert!(prompt.contains("denied in every mode"), "{prompt}");
}

#[test]
fn execution_modes_gate_pi_tools() {
    let all = BuiltinPolicy::all_enabled();
    assert_eq!(
        tools_for_mode("readonly", &all).unwrap(),
        format!(
            "{READ_ONLY_TOOLS},codemode,mcp__*,{EXPLORE_TOOL},{ASK_ORACLE_TOOL},{UPDATE_STEPS_TOOL},{SHOW_PREVIEW_TOOL}"
        )
    );
    // Checklist and preview are UI-only tools: every mode declares them, readonly included.
    for mode in ["readonly", "manual", "smart", "auto"] {
        let declared = tools_for_mode(mode, &all).unwrap();
        assert!(
            declared.split(',').any(|tool| tool == UPDATE_STEPS_TOOL),
            "{mode}"
        );
        assert!(
            declared.split(',').any(|tool| tool == SHOW_PREVIEW_TOOL),
            "{mode}"
        );
    }
    for mode in ["manual", "smart", "auto"] {
        assert_eq!(
            tools_for_mode(mode, &all).unwrap(),
            format!(
                "{FULL_TOOLS},{RUN_BG_TASK_TOOL},{MANAGE_BG_TASK_TOOL},codemode,mcp__*,{EXPLORE_TOOL},{ASK_ORACLE_TOOL},{UPDATE_STEPS_TOOL},{SHOW_PREVIEW_TOOL}"
            ),
            "{mode}"
        );
    }
    assert!(tools_for_mode("warp", &all).is_err());
    let mut read_only_builtins = BuiltinPolicy::all_enabled();
    read_only_builtins.set_enabled(builtin::GREP_PROJECT, false);
    read_only_builtins.set_enabled(builtin::LIST_FILES, false);
    assert_eq!(
        tools_for_mode("readonly", &read_only_builtins).unwrap(),
        format!(
            "read,codemode,mcp__*,{EXPLORE_TOOL},{ASK_ORACLE_TOOL},{UPDATE_STEPS_TOOL},{SHOW_PREVIEW_TOOL}"
        )
    );
    let mut no_codemode = BuiltinPolicy::all_enabled();
    no_codemode.set_enabled(builtin::CODEMODE, false);
    assert_eq!(
        tools_for_mode("smart", &no_codemode).unwrap(),
        format!(
            "{FULL_TOOLS},{RUN_BG_TASK_TOOL},{MANAGE_BG_TASK_TOOL},mcp__*,{EXPLORE_TOOL},{ASK_ORACLE_TOOL},{UPDATE_STEPS_TOOL},{SHOW_PREVIEW_TOOL}"
        )
    );
    for tool in ["edit", "write", "bash"] {
        assert!(!READ_ONLY_TOOLS.split(',').any(|value| value == tool));
        assert!(FULL_TOOLS.split(',').any(|value| value == tool));
    }
}

#[test]
fn system_prompt_is_a_file_path_not_multiline_text() {
    let agent_dir = Path::new("C:/config/runtime/pi/sess/agent");
    let prompt = system_prompt_path(agent_dir, "sess-1");
    assert_eq!(
        prompt,
        agent_dir.join("system-sess-1.md"),
        "pi resolves an existing --system-prompt value as a file"
    );
    let command = {
        let mut command = Command::new("pi");
        command.arg("--system-prompt").arg(&prompt);
        command
    };
    for arg in command.as_std().get_args() {
        assert!(
            !arg.to_string_lossy().contains('\n'),
            "no argv value may contain a newline: {arg:?}"
        );
    }
}

#[test]
fn dynamic_pi_arguments_reject_cmd_reparsing() {
    for unsafe_value in [
        "line\nbreak",
        "line\rbreak",
        "nul\0byte",
        "quote\"value",
        "percent%PATH%",
        "chain&whoami",
        "pipe|whoami",
        "redirect>out",
        "caret^escape",
        "bang!value",
    ] {
        assert!(
            checked_pi_arg(std::ffi::OsStr::new(unsafe_value)).is_err(),
            "{unsafe_value:?} must not reach cmd.exe"
        );
    }
    assert!(checked_pi_arg(std::ffi::OsStr::new("C:\\work\\ok-file.md")).is_ok());
}

/// Skills reach the prompt as absolute `SKILL.md` paths, so `read` must be
/// available even when the chat has no project folder to walk.
#[test]
fn the_read_only_tool_set_is_always_granted() {
    let mut command = Command::new("pi");
    apply_read_only_tools(&mut command);
    let args: Vec<String> = command
        .as_std()
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(
        args.windows(2)
            .any(|pair| pair[0] == "--tools" && pair[1] == READ_ONLY_TOOLS),
        "expected --tools {READ_ONLY_TOOLS}, got {args:?}"
    );
    for forbidden in ["write", "edit", "bash"] {
        assert!(
            !READ_ONLY_TOOLS.split(',').any(|tool| tool == forbidden),
            "{forbidden} must stay out of the read-only contour"
        );
    }
}

#[test]
fn system_prompt_has_g_harness_identity_and_zero_pi_leaks() {
    let root = std::env::temp_dir().join(format!("gh-id-{}", uuid::Uuid::new_v4()));
    let config = root.join("config");
    let runtime = config.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();

    let all = BuiltinPolicy::all_enabled();
    let standalone_pi = regex::Regex::new(r"(?i)\bpi\b").unwrap();

    for mode in ["readonly", "manual", "smart", "auto"] {
        let paths = sandbox::build(&config, &runtime, "sess-id", mode, &[], &[], &[]).unwrap();
        let tools = tools_for_mode(mode, &all).unwrap();
        let prompt = build_system_text(&[], "", None, &all, mode, &tools, Some(&paths));

        assert!(
            prompt.contains("G Harness"),
            "mode={mode}: prompt must establish G Harness identity"
        );
        if mode != "readonly" {
            assert!(
                !prompt.contains("- run_background_task: pi tool"),
                "mode={mode}: run_background_task must not use generic pi description"
            );
            assert!(
                !prompt.contains("- manage_background_task: pi tool"),
                "mode={mode}: manage_background_task must not use generic pi description"
            );
        }
        // Assert zero standalone "pi" token in prompt or workspace path.
        // Only check the portion outside any user-controlled temp prefix.
        let normalized_root = std::fs::canonicalize(&root).unwrap().display().to_string();
        let scrubbed = prompt.replace(&normalized_root, "<TMP>");
        let matches: Vec<&str> = standalone_pi
            .find_iter(&scrubbed)
            .map(|m| m.as_str())
            .collect();
        assert!(
            matches.is_empty(),
            "mode={mode}: system prompt leaked standalone pi tokens {matches:?} in:\n{scrubbed}"
        );
    }

    let _ = std::fs::remove_dir_all(&root);
}
