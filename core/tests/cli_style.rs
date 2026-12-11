use lingonberry_core::style::render_brief;
use lingonberry_core::types::BriefResponse;

fn resp(abstained: bool) -> BriefResponse {
    let hits = if abstained {
        serde_json::json!([])
    } else {
        serde_json::json!([{"id":"a:1","kind":"skill","name":"systematic-debugging",
            "one_line":"Use when a test fails ".repeat(20),"path":"/x/SKILL.md","why":"debug","score":12.5}])
    };
    serde_json::from_value(serde_json::json!({"task":"fix flaky test","hits":hits,"abstained":abstained,"reranked":false})).unwrap()
}

#[test]
fn plain_output_has_name_kind_and_no_escapes() {
    let out = render_brief(&resp(false), false);
    assert!(out.contains("systematic-debugging") && out.contains("skill"), "{out}");
    assert!(out.contains("lingonberry"), "{out}");
    assert!(!out.contains('\x1b'), "{out:?}");
    assert!(out.lines().all(|l| l.chars().count() <= 80), "{out}");
}

#[test]
fn colour_output_uses_berry_truecolor_and_resets() {
    let out = render_brief(&resp(false), true);
    assert!(out.contains("\x1b[38;2;255;85;120m"), "berry #ff5578: {out:?}");
    assert!(out.contains("\x1b[0m"));
}

#[test]
fn abstain_says_nothing_needed() {
    assert!(render_brief(&resp(true), false).contains("no playbook needed"));
}

#[test]
fn fallback_reason_is_shown_even_when_abstaining() {
    for abstained in [false, true] {
        let mut r = resp(abstained);
        r.fallback = Some("model step over 4s".into());
        let out = render_brief(&r, false);
        assert!(out.contains("word search: model step over 4s"), "{out}");
    }
}
