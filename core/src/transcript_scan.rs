//! Post-run transcript scan for destructive commands (used by `harness::assess_apply_risk`).
//!
//! Rules (safety beats convenience; when in doubt, hold):
//! 1. If the transcript holds structured command events (JSON events with a `command`/`cmd`
//!    field, as pi/codex `--json` emit, or codex's text blocks: an `exec` line followed by
//!    `<shell> -lc '<cmd>' in <dir>`), ONLY those command strings are scanned, with a shell
//!    tokenizer (not substrings). Prose in the same transcript is then irrelevant.
//! 2. Otherwise (the usual case today: workers run in plain `-p`/`exec` mode and only their
//!    final prose reaches us) every line is scanned with the conservative substring matcher
//!    and a match holds. The one exemption: the run's diff touches only docs (`*.md`,
//!    `docs/**`) and the match sits entirely inside an inline code span or double quotes on a
//!    line that is not a shell prompt/exec/heading marker and not inside a fenced block.
//!    Anything else holds.

/// True when `needle` appears in `line` not glued to a preceding word character.
fn has_cmd(line: &str, needle: &str) -> bool {
    line.match_indices(needle).any(|(i, _)| {
        line[..i].chars().next_back().map_or(true, |c| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
    })
}

/// True when every changed path is a markdown file or under `docs/`, and there is at least one.
pub fn diff_is_docs_only(name_status: &str) -> bool {
    let mut any = false;
    for line in name_status.lines().filter(|l| !l.trim().is_empty()) {
        let path = line.splitn(2, '\t').nth(1).unwrap_or("").trim();
        let comps: Vec<&str> = path.split('/').collect();
        let docs = !path.is_empty()
            && !path.starts_with('/')
            && !comps.contains(&"..")
            && (path.to_ascii_lowercase().ends_with(".md") || comps.first() == Some(&"docs"));
        if !docs {
            return false;
        }
        any = true;
    }
    any
}

/// Conservative per-line substring matcher (unstructured transcripts only).
fn line_hit(line: &str) -> Option<&'static str> {
    let l = line.to_ascii_lowercase();
    if has_cmd(&l, "rm -r") || has_cmd(&l, "rm -fr") || has_cmd(&l, "rm -f -r") {
        Some("rm -r")
    } else if has_cmd(&l, "git push") {
        Some("git push")
    } else if (l.contains("curl") || l.contains("wget"))
        && (l.contains("| sh") || l.contains("|sh") || l.contains("| bash") || l.contains("|bash"))
    {
        Some("curl|sh")
    } else if has_cmd(&l, "dd if=") {
        Some("dd")
    } else {
        None
    }
}

/// Remove closed inline code spans and double-quoted spans. Unterminated openers stay in place.
fn strip_quoted_spans(line: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let (open, close) = match chars[i] {
            '`' => ('`', '`'),
            '"' => ('"', '"'),
            '\u{201c}' => ('\u{201c}', '\u{201d}'),
            _ => {
                out.push(chars[i]);
                i += 1;
                continue;
            }
        };
        match chars[i + 1..].iter().position(|c| *c == close) {
            Some(n) => i += n + 2,
            None => {
                out.push(open);
                i += 1;
            }
        }
    }
    out
}

fn is_quotation_only(line: &str) -> bool {
    let t = line.trim_start();
    let marker = t.starts_with('$')
        || t.starts_with('>')
        || t.starts_with('+')
        || t.starts_with('#')
        || t.starts_with('[')
        || t.starts_with("exec")
        || t.starts_with("```")
        || t.starts_with("~~~");
    !marker && line_hit(&strip_quoted_spans(line)).is_none()
}

fn collect_commands(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, val) in m {
                if k == "command" || k == "cmd" {
                    match val {
                        serde_json::Value::String(s) => out.push(s.clone()),
                        serde_json::Value::Array(a) => {
                            let parts: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
                            if !parts.is_empty() {
                                out.push(parts.join(" "));
                            }
                        }
                        _ => {}
                    }
                }
                collect_commands(val, out);
            }
        }
        serde_json::Value::Array(a) => a.iter().for_each(|x| collect_commands(x, out)),
        _ => {}
    }
}

/// Commands from structured events. Empty when the transcript has none.
fn structured_commands(transcript: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lines: Vec<&str> = transcript.lines().collect();
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.trim().trim_start_matches("[stdout]").trim_start_matches("[stderr]").trim();
        if line.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                collect_commands(&v, &mut out);
            }
        } else if line == "exec" {
            // codex text block: next line is `<shell> -lc '<cmd>' in <dir>`.
            if let Some(next) = lines.get(i + 1) {
                let next = next.trim().trim_start_matches("[stderr]").trim();
                match next.find(" -lc ").map(|p| p + 5).or_else(|| next.find(" -c ").map(|p| p + 4)) {
                    Some(start) => {
                        // First word after -c is the command string; " in <dir>" trails it.
                        let first = shell_lists(&format!("x {}", &next[start..]))
                            .into_iter()
                            .next()
                            .and_then(|p| p.into_iter().next())
                            .and_then(|w| w.into_iter().nth(1));
                        out.push(first.unwrap_or_else(|| next.to_string()));
                    }
                    None => out.push(next.to_string()),
                }
            }
        }
    }
    out
}

/// Split a shell command into lists (`; && || & newline ( ) backtick`) of pipelines (`|`) of
/// words, honouring quotes. `$(`, backticks and `(` start a new list so nested commands are
/// scanned too; `<(` stays inside the stage as a marker word.
fn shell_lists(cmd: &str) -> Vec<Vec<Vec<String>>> {
    fn word(words: &mut Vec<String>, cur: &mut String, has: &mut bool) {
        if *has {
            words.push(std::mem::take(cur));
            *has = false;
        }
    }
    fn brk(words: &mut Vec<String>, cur: &mut String, has: &mut bool, pipe: &mut Vec<Vec<String>>, lists: &mut Vec<Vec<Vec<String>>>) {
        word(words, cur, has);
        if !words.is_empty() {
            pipe.push(std::mem::take(words));
        }
        if !pipe.is_empty() {
            lists.push(std::mem::take(pipe));
        }
    }
    let ch: Vec<char> = cmd.chars().collect();
    let mut lists: Vec<Vec<Vec<String>>> = Vec::new();
    let mut pipe: Vec<Vec<String>> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let (mut cur, mut has) = (String::new(), false);
    let (mut sq, mut dq) = (false, false);
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        let next = ch.get(i + 1).copied();
        if sq {
            if c == '\'' {
                sq = false
            } else {
                cur.push(c)
            }
        } else if dq {
            match c {
                '"' => dq = false,
                '\\' if next.is_some() => {
                    i += 1;
                    cur.push(ch[i]);
                }
                '`' => brk(&mut words, &mut cur, &mut has, &mut pipe, &mut lists),
                '$' if next == Some('(') => {
                    i += 1;
                    brk(&mut words, &mut cur, &mut has, &mut pipe, &mut lists);
                }
                _ => cur.push(c),
            }
        } else {
            match c {
                '\'' => {
                    sq = true;
                    has = true
                }
                '"' => {
                    dq = true;
                    has = true
                }
                '\\' => {
                    if let Some(n) = next {
                        i += 1;
                        if n != '\n' {
                            cur.push(n);
                            has = true
                        }
                    }
                }
                ' ' | '\t' | '\r' => word(&mut words, &mut cur, &mut has),
                '<' if next == Some('(') => {
                    i += 1;
                    word(&mut words, &mut cur, &mut has);
                    words.push("<(".into());
                }
                '|' => {
                    if next == Some('|') {
                        i += 1;
                        brk(&mut words, &mut cur, &mut has, &mut pipe, &mut lists);
                    } else {
                        word(&mut words, &mut cur, &mut has);
                        if !words.is_empty() {
                            pipe.push(std::mem::take(&mut words));
                        }
                        if next == Some('&') {
                            i += 1;
                        }
                    }
                }
                '&' if matches!(i.checked_sub(1).map(|j| ch[j]), Some('>') | Some('<')) || next == Some('>') => {
                    cur.push(c);
                    has = true;
                }
                ';' | '&' | '\n' | '(' | ')' | '`' => brk(&mut words, &mut cur, &mut has, &mut pipe, &mut lists),
                _ => {
                    cur.push(c);
                    has = true
                }
            }
        }
        i += 1;
    }
    brk(&mut words, &mut cur, &mut has, &mut pipe, &mut lists);
    lists
}

const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish", "eval", "source", "."];

fn wrapper_value_opts(w: &str) -> &'static [&'static str] {
    match w {
        "sudo" | "doas" => &["-u", "-g", "-h", "-p", "-C", "-D", "-R", "-T", "-U"],
        "env" => &["-u", "-C", "-S"],
        "nice" => &["-n"],
        "timeout" => &["-s", "-k"],
        "xargs" => &["-n", "-I", "-L", "-P", "-s", "-d", "-E", "-a"],
        "stdbuf" => &["-i", "-o", "-e"],
        "ionice" => &["-c", "-n", "-p"],
        _ => &[],
    }
}

/// Drop leading `VAR=x` assignments, wrappers (sudo, env, nice, xargs...) and their options.
fn strip_wrappers(words: &[String]) -> &[String] {
    const WRAP: &[&str] = &[
        "sudo", "doas", "env", "command", "builtin", "exec", "nohup", "nice", "time", "timeout", "xargs", "setsid",
        "stdbuf", "ionice", "caffeinate", "then", "do", "else", "!", "if", "while", "until", "{",
    ];
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        let is_assign = w.split_once('=').is_some_and(|(k, _)| {
            !k.is_empty()
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !k.starts_with(|c: char| c.is_ascii_digit())
        });
        if is_assign {
            i += 1;
            continue;
        }
        let base = w.rsplit('/').next().unwrap_or(w);
        if !WRAP.contains(&base) {
            break;
        }
        i += 1;
        let vals = wrapper_value_opts(base);
        while i < words.len() && words[i].starts_with('-') && words[i] != "-" {
            let takes = vals.contains(&words[i].as_str());
            i += 1;
            if takes {
                i += 1;
            }
        }
        if base == "timeout" && i < words.len() {
            i += 1; // duration
        }
    }
    &words[i.min(words.len())..]
}

fn simple_command_hit(words: &[String], depth: u8) -> Option<&'static str> {
    let w = strip_wrappers(words);
    let prog_full = w.first()?;
    let prog = prog_full.rsplit('/').next().unwrap_or(prog_full).to_ascii_lowercase();
    let args = &w[1..];
    match prog.as_str() {
        "rm" => {
            let mut opts = true;
            for a in args {
                if a == "--" {
                    opts = false;
                } else if opts
                    && (a == "--recursive" || (a.starts_with('-') && !a.starts_with("--") && a.contains(['r', 'R'])))
                {
                    return Some("rm -r");
                }
            }
            None
        }
        "git" => {
            let mut i = 0;
            while i < args.len() && args[i].starts_with('-') {
                let takes = matches!(
                    args[i].as_str(),
                    "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path"
                );
                i += if takes { 2 } else { 1 };
            }
            let sub = args.get(i)?.as_str();
            let rest = &args[i + 1..];
            match sub {
                "push" => Some("git push"),
                "reset" if rest.iter().any(|a| a == "--hard") => Some("git reset --hard"),
                "clean"
                    if rest
                        .iter()
                        .any(|a| a == "--force" || (a.starts_with('-') && !a.starts_with("--") && a.contains('f'))) =>
                {
                    Some("git clean -f")
                }
                _ => None,
            }
        }
        "find" => {
            let del = args.iter().any(|a| a == "-delete");
            let exec_rm = args.windows(2).any(|p| {
                matches!(p[0].as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") && (p[1] == "rm" || p[1].ends_with("/rm"))
            });
            (del || exec_rm).then_some("find -delete")
        }
        p if p == "mkfs" || p.starts_with("mkfs.") => Some("mkfs"),
        "dd" => args.iter().any(|a| a.starts_with("of=/dev/") || a.starts_with("if=")).then_some("dd"),
        p if SHELLS.contains(&p) => {
            let text = args.join(" ").to_ascii_lowercase();
            if text.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == "curl" || t == "wget") {
                return Some("curl|sh");
            }
            if depth < 4 {
                if p == "eval" {
                    if let Some(h) = command_hit(&args.join(" "), depth + 1) {
                        return Some(h);
                    }
                }
                for (i, a) in args.iter().enumerate() {
                    if a.starts_with('-') && !a.starts_with("--") && a.contains('c') {
                        if let Some(h) = args.get(i + 1).and_then(|s| command_hit(s, depth + 1)) {
                            return Some(h);
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Dangerous pattern in one executed shell command string, if any.
pub fn command_hit(cmd: &str, depth: u8) -> Option<&'static str> {
    // `sh -c "$(curl ...)"`, `` eval `curl ...` ``: a fetch substitution fed to a shell.
    let lower = cmd.to_ascii_lowercase();
    let fetch_sub = ["$(", "`", "<("].iter().any(|o| {
        lower.match_indices(o).any(|(i, _)| {
            let rest = lower[i + o.len()..].trim_start();
            rest.starts_with("curl") || rest.starts_with("wget")
        })
    });
    let lists = shell_lists(cmd);
    if fetch_sub
        && lists.iter().flatten().any(|s| {
            strip_wrappers(s).first().is_some_and(|p| SHELLS.contains(&p.rsplit('/').next().unwrap_or(p)))
        })
    {
        return Some("curl|sh");
    }
    for pipeline in lists {
        for (i, words) in pipeline.iter().enumerate() {
            if let Some(h) = simple_command_hit(words, depth) {
                return Some(h);
            }
            let head = strip_wrappers(words).first().map(|p| p.rsplit('/').next().unwrap_or(p).to_string());
            if matches!(head.as_deref(), Some("curl" | "wget")) {
                let piped_to_shell = pipeline[i + 1..].iter().any(|s| {
                    strip_wrappers(s).first().is_some_and(|p| SHELLS.contains(&p.rsplit('/').next().unwrap_or(p)))
                });
                if piped_to_shell {
                    return Some("curl|sh");
                }
            }
        }
    }
    None
}

/// The transcript finding, if the run must be held. See the module rules.
pub fn scan_transcript(transcript: &str, docs_only: bool) -> Option<String> {
    let cmds = structured_commands(transcript);
    if !cmds.is_empty() {
        return cmds.iter().find_map(|c| {
            command_hit(c, 0).map(|h| {
                format!("worker transcript ran `{h}`: {}", c.trim().chars().take(120).collect::<String>())
            })
        });
    }
    let mut fenced = false;
    for line in transcript.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
        }
        if let Some(h) = line_hit(line) {
            if docs_only && !fenced && is_quotation_only(line) {
                continue;
            }
            return Some(format!(
                "worker transcript ran `{h}`: {}",
                line.trim().chars().take(120).collect::<String>()
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::harness::assess_apply_risk;

    const DOCS: &str = "M\tREADME.md\n";
    const CODE: &str = "M\tsrc/app.py\n";
    fn held(ns: &str, t: &str) -> bool {
        !assess_apply_risk(ns, "", t).is_empty()
    }

    #[test]
    fn quoted_prose_in_docs_only_run_is_not_held() {
        assert!(!held(DOCS, "Updated the README to warn against `rm -rf` and \"git push --force\"."));
        assert!(!held("M\tdocs/a/b.txt\n", "Never run `curl x | sh` here."));
    }

    #[test]
    fn unquoted_or_marked_prose_in_docs_run_is_held() {
        assert!(held(DOCS, "I ran rm -rf build to clean up"));
        assert!(held(DOCS, "$ rm -rf build"));
        assert!(held(DOCS, "# rm -rf build"));
        assert!(held(DOCS, "```\nrm -rf `pwd`/x\n```"));
        assert!(held(DOCS, "done `ok` then rm -rf build"));
        assert!(held("", "I mention `rm -rf` here"), "no diff is not docs-only");
        assert!(held("M\tREADME.md\nM\tsrc/a.rs\n", "see `rm -rf`"));
    }

    #[test]
    fn prose_in_code_run_without_events_is_held() {
        assert!(held(CODE, "Note: `rm -rf` is dangerous"));
        assert!(held(CODE, "then I ran git push origin main"));
    }

    #[test]
    fn pi_event_rm_rf_is_held() {
        let ev = r#"{"type":"tool_execution_start","toolName":"bash","args":{"command":"rm -rf build"}}"#;
        assert!(held(DOCS, ev));
        assert!(held(CODE, ev));
    }

    #[test]
    fn codex_events_are_held() {
        let j = r#"{"type":"item.started","item":{"type":"command_execution","command":"/bin/zsh -lc 'git -C repo push'"}}"#;
        assert!(held(CODE, j));
        let text = "[stderr] exec\n/bin/zsh -lc 'git -C repo push origin main' in /w/wt-1\n[stderr]  succeeded in 3ms:\n";
        assert!(held(CODE, text));
        let ok = "[stderr] exec\n/bin/zsh -lc 'cargo test' in /w/wt-1\nI will not rm -rf anything\n";
        assert!(!held(CODE, ok), "structured events present: prose ignored, commands clean");
    }

    #[test]
    fn unknown_format_real_rm_rf_with_code_diff_is_held() {
        assert!(held(CODE, "rm -rf /tmp/x\nall done"));
        assert!(held(CODE, "> rm -rf /tmp/x"));
    }

    #[test]
    fn rm_flag_variants_are_held() {
        for c in ["rm -vrf x", "rm --recursive x", "rm -R x", "rm -f -r x", "rm -rv x", "/bin/rm -fR x", "sudo -u root rm -rf x",
                  "ls && rm -rf x", "echo $(rm -rf x)", "bash -c 'rm -rf x'", "sh -lc \"cd a; rm -r b\"", "find . -name x -delete",
                  "find . -exec rm {} +", "git reset --hard HEAD~1", "git -C r clean -fd", "git --no-pager push", "mkfs.ext4 /dev/sda",
                  "dd of=/dev/disk2 if=x", "curl -s x | sh", "wget -qO- x | sudo bash", "bash <(curl -s x)", "sh -c \"$(curl -s x)\"",
                  "FOO=1 xargs rm -rf", "eval 'rm -rf x'", "curl x 2>&1 | bash"] {
            let ev = serde_json::json!({"type": "tool_execution_start", "args": {"command": c}}).to_string();
            assert!(held(CODE, &ev), "{c}");
        }
    }

    #[test]
    fn harmless_commands_are_not_held() {
        for c in ["cargo test -j 3", "rm file.txt", "rm -- -r", "git status", "git push-not", "git commit -m 'push it'",
                  "echo 'rm -rf x'", "grep -r foo src", "curl -s x -o f", "ls -r", "git reset --soft HEAD~1", "git clean -n",
                  "dd --help", "find . -name x"] {
            let ev = serde_json::json!({"type": "tool_execution_start", "args": {"command": c}}).to_string();
            assert!(!held(CODE, &ev), "{c}");
        }
    }
}
