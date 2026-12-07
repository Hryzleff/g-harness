use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Separator fed before every value so neighbouring fields cannot bleed into
/// each other (`"ab" + "c"` must not hash like `"a" + "bc"`).
const SEP: char = '\u{1f}';

/// Fingerprint of everything fixed at spawn time. Different spawn-time inputs
/// produce different revisions (barring 64-bit hash collisions).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ConfigRevision(pub u64);

/// The spawn-time inputs that go into a [`ConfigRevision`].
#[derive(Clone, Copy)]
pub struct RevisionInputs<'a> {
    pub model_id: &'a str,
    pub thinking_level: &'a str,
    pub execution_mode: &'a str,
    pub goal: Option<&'a str>,
    pub builtin_ids: &'a [String],
    pub project_folders: &'a [String],
    pub mcp_json: &'a str,
    pub rules_text: &'a str,
    pub skills_fingerprint: &'a str,
}

fn feed(hasher: &mut DefaultHasher, value: &str) {
    SEP.hash(hasher);
    value.len().hash(hasher);
    value.hash(hasher);
}

fn feed_list(hasher: &mut DefaultHasher, values: &[String]) {
    SEP.hash(hasher);
    values.len().hash(hasher);
    for value in values {
        feed(hasher, value);
    }
}

pub fn config_revision(inputs: &RevisionInputs<'_>) -> ConfigRevision {
    let mut hasher = DefaultHasher::new();
    feed(&mut hasher, inputs.model_id);
    feed(&mut hasher, inputs.thinking_level);
    feed(&mut hasher, inputs.execution_mode);
    match inputs.goal {
        Some(goal) => {
            1u8.hash(&mut hasher);
            feed(&mut hasher, goal);
        }
        None => 0u8.hash(&mut hasher),
    }
    // Order is part of the fingerprint: reordering folders or builtins changes
    // the system prompt, so it must change the revision.
    feed_list(&mut hasher, inputs.builtin_ids);
    feed_list(&mut hasher, inputs.project_folders);
    feed(&mut hasher, inputs.mcp_json);
    feed(&mut hasher, inputs.rules_text);
    feed(&mut hasher, inputs.skills_fingerprint);
    ConfigRevision(hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_clone<'a>(base: &RevisionInputs<'a>) -> RevisionInputs<'a> {
        *base
    }

    #[test]
    fn revision_changes_with_every_spawn_time_input() {
        let folders = vec!["C:/work".to_string()];
        let builtin = vec!["analyze_file".to_string()];
        let base = RevisionInputs {
            model_id: "gpt-4.1",
            thinking_level: "medium",
            execution_mode: "smart",
            goal: Some("ship it"),
            builtin_ids: &builtin,
            project_folders: &folders,
            mcp_json: "{\"mcpServers\":{}}",
            rules_text: "be terse",
            skills_fingerprint: "a|1",
        };
        let original = config_revision(&base);
        assert_eq!(original, config_revision(&base));

        let variants = [
            RevisionInputs {
                model_id: "gpt-5",
                ..base_clone(&base)
            },
            RevisionInputs {
                thinking_level: "high",
                ..base_clone(&base)
            },
            RevisionInputs {
                execution_mode: "auto",
                ..base_clone(&base)
            },
            RevisionInputs {
                goal: None,
                ..base_clone(&base)
            },
            RevisionInputs {
                mcp_json: "{\"mcpServers\":{\"x\":{}}}",
                ..base_clone(&base)
            },
            RevisionInputs {
                rules_text: "be verbose",
                ..base_clone(&base)
            },
            RevisionInputs {
                skills_fingerprint: "a|2",
                ..base_clone(&base)
            },
        ];
        for variant in variants {
            assert_ne!(original, config_revision(&variant));
        }
    }

    #[test]
    fn revision_distinguishes_folder_and_builtin_lists() {
        let a = vec!["C:/a".to_string(), "C:/b".to_string()];
        let b = vec!["C:/b".to_string(), "C:/a".to_string()];
        let builtin = vec![];
        let base = RevisionInputs {
            model_id: "m",
            thinking_level: "off",
            execution_mode: "smart",
            goal: None,
            builtin_ids: &builtin,
            project_folders: &a,
            mcp_json: "",
            rules_text: "",
            skills_fingerprint: "",
        };
        let reordered = RevisionInputs {
            project_folders: &b,
            ..base
        };
        assert_ne!(config_revision(&base), config_revision(&reordered));
    }

    #[test]
    fn revision_distinguishes_builtin_list_contents_and_order() {
        let folders = vec!["C:/work".to_string()];
        let first = vec!["analyze_file".to_string(), "list_files".to_string()];
        let different = vec!["analyze_file".to_string(), "grep_project".to_string()];
        let reordered = vec!["list_files".to_string(), "analyze_file".to_string()];
        let base = RevisionInputs {
            model_id: "m",
            thinking_level: "off",
            execution_mode: "smart",
            goal: None,
            builtin_ids: &first,
            project_folders: &folders,
            mcp_json: "",
            rules_text: "",
            skills_fingerprint: "",
        };
        let original = config_revision(&base);
        let changed_contents = RevisionInputs {
            builtin_ids: &different,
            ..base
        };
        assert_ne!(original, config_revision(&changed_contents));
        let changed_order = RevisionInputs {
            builtin_ids: &reordered,
            ..base
        };
        assert_ne!(original, config_revision(&changed_order));
    }
}
