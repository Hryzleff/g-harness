pub fn truncate_output(text: &str, max_lines: usize) -> String {
    let head = (max_lines / 2).max(1);
    let tail = max_lines.saturating_sub(head).max(1);
    truncate_output_with(text, head, tail)
}

pub fn truncate_output_with(text: &str, head_len: usize, tail_len: usize) -> String {
    if head_len == 0 && tail_len == 0 {
        return String::new();
    }
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    if lines.len() <= head_len + tail_len {
        return normalized;
    }
    let hidden = lines.len().saturating_sub(head_len + tail_len);
    let mut out = String::new();
    for line in lines.iter().take(head_len) {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(&format!(
        "… {hidden} lines hidden (first {head_len} and last {tail_len} of {total} shown) …\n",
        total = lines.len()
    ));
    let start = lines.len().saturating_sub(tail_len);
    for line in &lines[start..] {
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_head_and_tail_and_reports_hidden_lines() {
        let text = (1..=100)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let out = truncate_output(&text, 10);
        assert!(out.starts_with("line 1\n"));
        assert!(out.contains("line 100"));
        assert!(out.contains("90 lines hidden"));
        assert!(!out.contains("line 50"));
    }

    #[test]
    fn short_output_is_untouched() {
        assert_eq!(truncate_output("a\nb", 10), "a\nb");
    }
}
