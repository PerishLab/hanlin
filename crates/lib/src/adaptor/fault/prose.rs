#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Cause {
    Auth,
    Limited,
    Policy,
}

pub(super) fn code(value: &str) -> Option<Cause> {
    match value {
        "cyberPolicy"
        | "bioPolicy"
        | "misalignmentPolicyViolation"
        | "contentPolicyViolation"
        | "policyViolation"
        | "usagePolicyViolation"
        | "safetyPolicyViolation"
        | "safetyFilter"
        | "contentFiltering"
        | "prohibitedContent"
        | "safetyBlocked"
        | "policyRefusal"
        | "contentPolicy"
        | "safetyRefusal"
        | "safetyError"
        | "cyber_policy"
        | "bio_policy"
        | "misalignment_policy_violation"
        | "content_policy_violation"
        | "policy_violation"
        | "usage_policy_violation"
        | "safety_policy_violation"
        | "content_filter"
        | "content_filtering"
        | "safety_filter"
        | "prohibited_content"
        | "safety_blocked"
        | "policy_refusal"
        | "content_policy"
        | "safety_refusal"
        | "safety_error"
        | "safety_violation"
        | "moderation_blocked"
        | "PROHIBITED_CONTENT"
        | "SAFETY"
        | "BLOCKLIST"
        | "SPII" => Some(Cause::Policy),
        "usageLimitExceeded"
        | "rateLimitExceeded"
        | "apiKeySpendLimitExceeded"
        | "projectSpendLimitExceeded"
        | "organizationSpendLimitExceeded"
        | "usage_limit_exceeded"
        | "rate_limit_exceeded"
        | "insufficient_quota"
        | "too_many_requests" => Some(Cause::Limited),
        "auth_required"
        | "authentication_error"
        | "invalid_api_key"
        | "unauthorized"
        | "unauthenticated" => Some(Cause::Auth),
        _ => None,
    }
}

pub(super) fn words(lower: &str) -> Vec<&str> {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect()
}

pub(super) fn tokens(lower: &str) -> Vec<&str> {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect()
}

pub(super) fn prose(text: &str) -> Option<Cause> {
    let lower = text.to_ascii_lowercase();
    let clean = tokens(&lower);
    if policy(&clean) {
        return Some(Cause::Policy);
    }
    let split = words(&lower);
    if limited(&split) {
        return Some(Cause::Limited);
    }
    auth(&split).then_some(Cause::Auth)
}

pub(super) fn policy<S: AsRef<str>>(list: &[S]) -> bool {
    let refs: Vec<&str> = list.iter().map(AsRef::as_ref).collect();
    pairs(&refs) || phrases(&refs)
}

fn pairs(refs: &[&str]) -> bool {
    refs.windows(2).any(|pair| {
        matches!(
            pair,
            ["content", "policy" | "filter" | "filtering"]
                | [
                    "usage" | "cyber" | "bio" | "filtering" | "acceptable",
                    "policy"
                ]
                | ["cybersecurity", "risk"]
                | [
                    "safety",
                    "policy"
                        | "system"
                        | "filter"
                        | "filters"
                        | "reasons"
                        | "guidelines"
                        | "violation"
                        | "refusal"
                        | "block"
                        | "blocked"
                ]
                | ["moderation", "block" | "blocked" | "refusal" | "violation"]
                | ["policy", "refusal" | "violation" | "blocked"]
                | [
                    "prohibited" | "restricted" | "harmful" | "disallowed",
                    "content"
                ]
        )
    })
}

fn phrases(refs: &[&str]) -> bool {
    let three = refs.windows(3).any(|phrase| {
        matches!(
            phrase,
            [
                "violating" | "violates" | "violated",
                "our",
                "policy" | "usage" | "safety" | "content" | "terms"
            ] | [
                "blocked" | "rejected" | "filtered",
                "by",
                "safety" | "content" | "policy" | "moderation"
            ] | ["flagged", "for" | "by", "safety" | "policy" | "moderation"]
        )
    });
    let four = refs.windows(4).any(|phrase| {
        matches!(
            phrase,
            ["flagged", "for", "possible", "cybersecurity"]
                | ["flagged", "as", "potentially", "violating"]
                | ["blocked" | "flagged", "by", "content", "moderation"]
        )
    });
    three || four
}

pub(super) fn cue<S: AsRef<str>>(list: &[S]) -> bool {
    let refs: Vec<&str> = list.iter().map(AsRef::as_ref).collect();
    policy(&refs)
        || refs.windows(2).any(|pair| {
            matches!(
                pair,
                ["limited", "access"]
                    | ["our", "policy" | "policies"]
                    | ["usage", "policies"]
                    | ["safety", "check" | "checks" | "standards"]
            )
        })
        || refs.iter().any(|word| {
            matches!(
                *word,
                "violate"
                    | "violates"
                    | "violating"
                    | "violation"
                    | "cybersecurity"
                    | "prohibited"
                    | "harmful"
                    | "disallowed"
                    | "refused"
                    | "refusal"
                    | "unsafe"
            )
        })
}

pub(super) fn limited<S: AsRef<str>>(list: &[S]) -> bool {
    let refs: Vec<&str> = list.iter().map(AsRef::as_ref).collect();
    refs.iter()
        .any(|word| matches!(*word, "429" | "quota" | "ratelimit" | "ratelimited"))
        || refs.windows(2).any(|pair| {
            matches!(
                pair,
                ["rate", "limit" | "limited" | "limiting" | "limits"]
                    | ["usage", "limit" | "cap"]
                    | ["billing" | "spend", "limit"]
            )
        })
        || refs
            .windows(3)
            .any(|phrase| phrase == ["too", "many", "requests"])
}

fn auth(list: &[&str]) -> bool {
    list.iter().any(|word| {
        matches!(
            *word,
            "401"
                | "403"
                | "unauthenticated"
                | "unauthorized"
                | "login"
                | "signin"
                | "reauthenticate"
        )
    }) || list.windows(2).any(|pair| {
        matches!(
            pair,
            [
                "invalid" | "expired" | "missing",
                "token" | "credential" | "credentials" | "apikey"
            ] | ["auth" | "authentication", "failed" | "required" | "error"]
                | ["not", "authenticated"]
        )
    }) || list.windows(3).any(|phrase| {
        matches!(
            phrase,
            ["invalid" | "expired" | "missing", "api", "key"]
                | ["auth", "approval", "requested"]
                | ["not", "logged", "in"]
                | ["please" | "must", "log" | "sign", "in"]
        )
    })
}
