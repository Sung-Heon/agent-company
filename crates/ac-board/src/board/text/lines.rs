use serde_json::Value;

pub(super) const TEXT_CAP: usize = 12;

/// The line-specific drill fragment: quoted jq filter only. The common
/// `ac workspace show ENDPOINT KEY | jq` is printed once in the header.
pub(super) fn drill(jq_filter: &str) -> String {
    format!("'{jq_filter}'")
}

pub(super) fn text(value: &Value) -> String {
    value.as_str().unwrap_or("기록 없음").to_owned()
}

pub(super) fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn len(value: &Value) -> usize {
    array(value).len()
}

/// Item lines under a summary, capped. The summary carries the drill.
pub(super) fn item_lines<T>(
    lines: &mut Vec<String>,
    items: &[T],
    jq_filter: &str,
    cap: usize,
    label: impl Fn(&T) -> String,
) {
    for (shown, item) in items.iter().enumerate() {
        if shown >= cap {
            break;
        }
        lines.push(label(item));
    }
    if items.len() > cap {
        lines.push(format!(
            "... {} more {}",
            items.len() - cap,
            drill(jq_filter)
        ));
    }
}
