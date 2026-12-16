use super::{Event, Session, event};
use serde_json::json;

pub(super) fn examples(session: &mut Session) {
    let refusal = "This content was flagged for possible cybersecurity risk... If you're doing authorized security work...";
    let ordinary = "The operator couldn't generate or iterate over the crate, migrate or enumerate its accurate records, or find the authorized author or authority";
    for (message, expected) in [
        (refusal, "policy"),
        ("Safety policy blocked (401, quota exceeded)", "policy"),
        (ordinary, "failed"),
        ("error log in crate x401, identifier 4290", "failed"),
        ("429", "limited"),
        ("RATE-limit exceeded", "limited"),
        ("quota exhausted", "limited"),
        ("Too many requests", "limited"),
        ("Usage cap reached", "limited"),
        ("401", "auth"),
        ("403", "auth"),
        ("unauthorized", "auth"),
        ("invalid API key", "auth"),
        ("authentication required", "auth"),
        ("please login", "auth"),
        ("not logged in", "auth"),
    ] {
        verdict(session, &json!({"message": message}).to_string(), expected);
    }
    for (code, message, expected) in [
        ("usageLimitExceeded", "401", "limited"),
        ("unauthorized", "429", "auth"),
        ("cyberPolicy", "429", "policy"),
        ("policy_violation", "Blocked by safety filter", "policy"),
        ("PROHIBITED_CONTENT", "Response blocked", "policy"),
        ("SAFETY", "blocked", "policy"),
        (
            "invalidPrompt",
            "Prompt rejected due to safety guidelines",
            "policy",
        ),
        (
            "invalid_prompt",
            "Invalid prompt: we've limited access to this content for safety reasons.",
            "policy",
        ),
        (
            "invalid_prompt",
            "prompt must be a non-empty string",
            "failed",
        ),
    ] {
        let error = json!({"codexErrorInfo": code, "message": message});
        verdict(session, &error.to_string(), expected);
    }
    let upstream = r#"{"codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":429}}}"#;
    verdict(session, upstream, "limited");
    for (error, expected) in [
        (
            r#"{"rpc":{"code":-32000,"data":{"requestId":429}}}"#,
            "failed",
        ),
        (r#"{"rpc":{"code":-32603,"data":{"status":401}}}"#, "auth"),
        (
            r#"{"rpc":{"code":-32600,"data":{"error":{"type":"invalid_request_error","code":"invalid_prompt","message":"Invalid prompt: your prompt was flagged as potentially violating our usage policy."}}}}"#,
            "policy",
        ),
        (
            r#"{"rpc":{"code":-32600,"data":{"error":{"type":"invalid_request_error","code":"invalid_prompt","message":"missing required field: input"}}}}"#,
            "failed",
        ),
        (
            r#"{"rpc":{"code":-32600,"data":{"error":{"type":"invalid_request_error","message":"Output blocked by content filtering policy"}}}}"#,
            "policy",
        ),
        (
            r#"{"codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":503}},"message":"upstream moderation service 503"}"#,
            "failed",
        ),
        (
            r#"{"rpc":{"code":-32603,"data":{"httpStatusCode":429,"message":"moderation service rate limit exceeded"}}}"#,
            "limited",
        ),
        (
            r#"{"codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":429}},"message":"safety filter rate limit exceeded"}"#,
            "limited",
        ),
        (
            r#"{"rpc":{"code":-32600,"data":{"error":{"type":"invalid_request_error","code":"invalid_prompt","message":"Invalid type for safety_identifier"}}}}"#,
            "failed",
        ),
        (
            r#"{"rpc":{"code":-32600,"data":{"error":{"type":"invalid_request_error","code":"invalid_prompt","message":"Invalid value for safety settings"}}}}"#,
            "failed",
        ),
        (
            r#"{"codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":503}},"message":"moderation service unavailable"}"#,
            "failed",
        ),
    ] {
        verdict(session, error, expected);
    }
    let refusal = r#"{"message":"policy refusal: blocked"}"#;
    session.send(refusal).expect("send");
    assert!(
        matches!(event(session), Event::Policy(detail) if detail == "policy refusal [stage=turn/completed]: blocked")
    );
    session.send(r#"{"hold":true}"#).expect("start");
    verdict(
        session,
        r#"{"code":403,"message":"safety system"}"#,
        "policy",
    );
    assert!(!session.busy());
    session.send(r#"{"hold":true}"#).expect("start");
    session
        .send(r#"{"code":"invalid_prompt","message":"Invalid prompt: we've limited access to this content for safety reasons."}"#)
        .expect("steer");
    assert!(
        matches!(event(session), Event::Policy(detail) if detail.contains("stage=turn/steer") && detail.contains("code=invalid_prompt"))
    );
    assert!(!session.busy());
}

fn verdict(session: &mut Session, error: &str, expected: &str) {
    session.send(error).expect("send");
    let kind = match event(session) {
        Event::Auth(_) => "auth",
        Event::Limited(_) => "limited",
        Event::Policy(detail) if detail.starts_with("policy refusal") => "policy",
        Event::Failed(_) => "failed",
        other => panic!("unexpected event for {error}: {other:?}"),
    };
    assert_eq!(kind, expected, "{error}");
}
