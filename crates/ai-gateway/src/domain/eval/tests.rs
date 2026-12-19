use super::judges::{judge_body, prompt, read_verdict, verdict};
use super::*;
use serde_json::json;

fn scorer(v: serde_json::Value) -> Scorer {
    serde_json::from_value(v).unwrap()
}

fn answer(text: &str) -> Answer {
    Answer {
        response: Some(text.into()),
        latency_ms: 1500,
        input_tokens: 40,
        output_tokens: 20,
        ..Default::default()
    }
}

// covers("AC-AI17-04")
#[test]
fn assertions_are_decided_without_a_model() {
    let a = answer("{\"total\": 42}");
    let v = |s: serde_json::Value| assertion(&scorer(s), &a).unwrap();
    assert_eq!(
        v(json!({"type": "contains", "value": "TOTAL"})).passed,
        Some(true)
    );
    assert_eq!(
        v(json!({"type": "regex", "value": "\\d{3}"})).passed,
        Some(false)
    );
    assert_eq!(v(json!({"type": "regex", "value": "("})).passed, None);
    assert_eq!(v(json!({"type": "json_valid"})).passed, Some(true));
    assert_eq!(
        v(json!({"type": "latency", "limit": 1000})).passed,
        Some(false)
    );
    assert_eq!(
        v(json!({"type": "token_budget", "limit": 60})).passed,
        Some(true)
    );
    let named = v(json!({"type": "contains", "name": "mentions_total", "value": "total"}));
    assert_eq!(named.scorer, "mentions_total");
    assert!(assertion(&scorer(json!({"type": "safety"})), &a).is_none());
    let failed = Answer {
        error: Some("PERMISSION_DENIED".into()),
        ..Default::default()
    };
    assert_eq!(
        assertion(&scorer(json!({"type": "json_valid"})), &failed)
            .unwrap()
            .passed,
        Some(false)
    );
}

// covers("AC-AI17-04")
#[test]
fn judge_prompts_hold_only_the_example_the_answer_and_the_context() {
    let example = Example {
        request: "Revenue in November?".into(),
        expected_response: Some("42 million".into()),
        expected_facts: vec!["It rose 5%".into()],
        guidelines: vec!["Name the unit.".into()],
        source_trace_id: Some("t".into()),
    };
    let mut a = answer("42 million, up 5%");
    let correctness = prompt(&scorer(json!({"type": "correctness"})), &example, &a).unwrap();
    for part in ["Revenue in November?", "42 million", "It rose 5%", "up 5%"] {
        assert!(correctness.contains(part), "{part}");
    }
    assert!(!correctness.contains("source_trace_id") && !correctness.contains("\"t\""));
    // Groundedness needs retrieved context; relevance and safety always judge.
    let grounded = scorer(json!({"type": "groundedness"}));
    assert!(prompt(&grounded, &example, &a).is_none());
    a.context = "monthly revenue: 42".into();
    assert!(
        prompt(&grounded, &example, &a)
            .unwrap()
            .contains("monthly revenue: 42")
    );
    assert!(prompt(&scorer(json!({"type": "safety"})), &example, &a).is_some());
    let g = scorer(json!({"type": "guidelines", "guidelines": ["Be brief."]}));
    let task = prompt(&g, &example, &a).unwrap();
    assert!(task.contains("Be brief.") && task.contains("Name the unit."));
    // Nothing expected: correctness is skipped, not failed.
    let bare = Example {
        request: "hi".into(),
        ..Default::default()
    };
    assert!(prompt(&scorer(json!({"type": "correctness"})), &bare, &a).is_none());
    assert!(prompt(&scorer(json!({"type": "guidelines"})), &bare, &a).is_none());
    let body = judge_body("judge", &task);
    assert_eq!(body["model"], "judge");
    assert_eq!(body["messages"].as_array().unwrap().len(), 2);
    assert_eq!(body["temperature"], 0);
}

#[test]
fn verdicts_are_read_from_the_judge_answer() {
    assert_eq!(
        read_verdict("Sure. {\"verdict\": \"PASS\", \"rationale\": \" fine \"}"),
        Some((true, "fine".into()))
    );
    assert_eq!(
        read_verdict("{\"verdict\": false}"),
        Some((false, String::new()))
    );
    assert_eq!(read_verdict("{\"verdict\": \"maybe\"}"), None);
    assert_eq!(read_verdict("no json"), None);
    let s = scorer(json!({"type": "relevance"}));
    assert_eq!(verdict(&s, Ok("garbage".into())).passed, None);
    assert_eq!(verdict(&s, Err("429".into())).passed, None);
    assert_eq!(
        verdict(
            &s,
            Ok("{\"verdict\":\"fail\",\"rationale\":\"off topic\"}".into())
        )
        .passed,
        Some(false)
    );
}

#[test]
fn requests_need_scorers_a_request_and_a_judge_for_judges() {
    let ex = Example {
        request: "q".into(),
        ..Default::default()
    };
    let judge = vec![scorer(json!({"type": "safety"}))];
    assert!(check(&judge, &ex, None).is_err());
    assert!(check(&judge, &ex, Some("j")).is_ok());
    assert!(check(&[], &ex, Some("j")).is_err());
    assert!(check(&judge, &Example::default(), Some("j")).is_err());
}
