//! Themed terminal renderer for `lingonberry-core brief`.
//! Std-only: no new crate dependencies.

/// Berry accent truecolor: #ff5578 = 255;85;120.
const BERRY: &str = "\x1b[38;2;255;85;120m";
/// Dim attribute for kind tags.
const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

/// Max visible width of any emitted line (in characters).
const MAX_WIDTH: usize = 80;

fn codes(color: bool) -> (&'static str, &'static str, &'static str) {
    if color {
        (BERRY, DIM, RESET)
    } else {
        ("", "", "")
    }
}

/// Truncate `s` to at most `max` visible characters, appending `…` when cut.
fn truncate(s: &str, max: usize) -> String {
    if s.is_empty() || s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max.saturating_sub(1)).collect::<String>() + "…"
}

/// Render a brief response for the terminal.
///
/// Layout:
/// ```text
/// ● lingonberry · brief
///
/// 1 · systematic-debugging
///    [skill] Use when a test fails …
/// ```
///
/// When `color` is true the header/hit name use the berry truecolor accent
/// and kind tags are dimmed. When `color` is false no ANSI escape codes are
/// emitted. Every line is kept at or under `MAX_WIDTH` columns.
pub fn render_brief(resp: &crate::types::BriefResponse, color: bool) -> String {
    let mut out = render_hits(resp, color);
    if let Some(why) = &resp.fallback {
        let (_, dim, reset) = codes(color);
        let room = MAX_WIDTH.saturating_sub(dim.len() + reset.len());
        out.push_str(&format!("{dim}{}{reset}\n", truncate(&format!("word search: {why}"), room)));
    }
    out
}

fn render_hits(resp: &crate::types::BriefResponse, color: bool) -> String {
    let (berry, dim, reset) = codes(color);

    if resp.abstained || resp.hits.is_empty() {
        return format!(
            "{berry}● lingonberry{reset} · brief\n\nno playbook needed\n",
        );
    }

    let mut out = String::new();
    out.push_str(&format!(
        "{berry}● lingonberry{reset} · brief\n\n",
    ));

    for (i, hit) in resp.hits.iter().enumerate() {
        let rank = i + 1;
        // Line 1: "rank · name" — name in berry, escapes counted in the width budget.
        let name_budget = MAX_WIDTH
            .saturating_sub(4) // "rank · "
            .saturating_sub(berry.len())
            .saturating_sub(reset.len());
        let name = truncate(&hit.name, name_budget);
        out.push_str(&format!("{rank} · {berry}{name}{reset}\n"));

        // Line 2: "   [kind] one_line" — kind tag dimmed, one_line truncated so the
        // whole line (escapes included) stays within MAX_WIDTH.
        let kind_tag = format!("[{}]", hit.kind);
        let one_line_budget = MAX_WIDTH
            .saturating_sub(3) // leading indent
            .saturating_sub(dim.len())
            .saturating_sub(reset.len())
            .saturating_sub(1) // space between tag and text
            .saturating_sub(kind_tag.chars().count());
        let one_line = truncate(&hit.one_line, one_line_budget);
        out.push_str(&format!("   {dim}{kind_tag}{reset} {one_line}\n"));
    }

    out
}
