use serde_json::Value;

const SIGNS: &[&str] = &[
    "usage limit reached",
    "usage limit exceeded",
    "hit your usage limit",
    "usage_limit_reached",
    "quota reached",
    "insufficient balance",
    "insufficient_balance",
];

pub fn refused(line: &str) -> bool {
    let Ok(event) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    let message = match event["type"].as_str().or(event["event"].as_str()) {
        Some("rate_limit_event") => return event["rate_limit_info"]["status"] == "rejected",
        Some("turn.failed") => &event["error"]["message"],
        Some("error") => &event["message"],
        Some("message_end") if event["message"]["stopReason"] == "error" => {
            &event["message"]["errorMessage"]
        }
        Some("result") if event["result"]["status"] == "ERROR" => &event["result"]["error"],
        _ => return false,
    };
    let message = message.as_str().unwrap_or_default().to_ascii_lowercase();
    SIGNS.iter().any(|sign| message.contains(sign))
}
