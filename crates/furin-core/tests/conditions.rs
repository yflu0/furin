use furin_core::{
    condition::{Condition, History},
    Observation,
};
use serde_json::json;

fn obs(at: i64, text: &str) -> Observation {
    let mut o = Observation::new(
        json!({"exit":0,"status":202,"exists":true,"selectors":{"#status":false},"json":{"steps":[{"state":"done"},{"state":"queued"}],"count":2}}),
        Some(text.into()),
    );
    o.at = at;
    o
}
fn hit(s: &str) -> bool {
    let mut h = History::default();
    h.observe(
        &Condition::parse(s).unwrap(),
        &obs(500, "Build / done"),
        1,
        0,
    )
}

#[test]
fn precedence_and_negation() {
    assert!(hit("exit == 0 || status == 0 && !exists()"));
    assert!(!hit("(exit == 0 || status == 0) && !(status >= 200)"));
}
#[test]
fn json_paths_and_operators() {
    for expr in [
        r#"json($.steps[*].state) in ["done","error"]"#,
        r#"json($.steps[0].state) ~ /^do/"#,
        "json($.count) >= 2",
        "json($.count) != 3",
        r#"json($.steps[?(@.state == 'done')].state) == "done""#,
    ] {
        assert!(hit(expr), "{expr}");
    }
    assert!(!hit("json($.missing) != 1"));
}
#[test]
fn text_and_presence() {
    for expr in [
        r#"text contains "Build /""#,
        r#"text ~ /Build \/ done/"#,
        "exists()",
        r##"gone("#status")"##,
        "exists($.steps[0])",
        "gone($.missing)",
    ] {
        assert!(hit(expr), "{expr}")
    }
}
#[test]
fn malformed_is_rejected() {
    for expr in [
        "",
        "exit == 0 garbage",
        "(changed",
        "text ~ /[/",
        "stable(foo)",
        "json(bad) == 5",
        "exit not 2",
    ] {
        assert!(Condition::parse(expr).is_err(), "{expr}");
    }
}
#[test]
fn changed_confirmation_survives_serialization() {
    let c = Condition::parse("changed").unwrap();
    let mut h = History::default();
    assert!(!h.observe(&c, &obs(1, "a"), 2, 0));
    assert!(!h.observe(&c, &obs(2, "b"), 2, 0));
    let mut h: History = serde_json::from_value(serde_json::to_value(h).unwrap()).unwrap();
    assert!(h.observe(&c, &obs(3, "b"), 2, 0));
    assert!(!h.observe(&c, &obs(4, "b"), 2, 0));
}
#[test]
fn stable_resets_on_change_and_repeat_cools() {
    let c = Condition::parse("stable(100ms)").unwrap();
    let mut h = History::default();
    for (t, s, yes) in [
        (1, "a", false),
        (70, "b", false),
        (169, "b", false),
        (170, "b", true),
        (200, "b", false),
        (220, "b", true),
    ] {
        assert_eq!(h.observe(&c, &obs(t, s), 1, 50), yes);
    }
}
#[test]
fn consecutive_hits_reset_on_miss() {
    let c = Condition::parse(r#"text contains "ok""#).unwrap();
    let mut h = History::default();
    for (t, s, yes) in [
        (1, "ok", false),
        (2, "no", false),
        (3, "ok", false),
        (4, "ok", true),
    ] {
        assert_eq!(h.observe(&c, &obs(t, s), 2, 0), yes);
    }
}
