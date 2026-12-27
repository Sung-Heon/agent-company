use super::Result;
use std::collections::BTreeMap;

pub(super) const LIMIT: usize = 1024 * 1024;

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn bare_value(raw: &str) -> &str {
    if raw.starts_with('#') {
        return "";
    }
    raw.split_once(" #")
        .map_or(raw, |(value, _)| value)
        .trim_end()
}

pub(super) fn decode(bytes: &[u8], target: &str) -> Result<Option<String>> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Expected UTF-8 .env")?;
    if text.contains('\0') {
        return Err("Unexpected NUL in .env".into());
    }
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    while let Some(line) = lines.next() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line
            .strip_prefix("export")
            .and_then(|s| s.strip_prefix(char::is_whitespace))
            .unwrap_or(line);
        let (name, raw) = line.split_once('=').ok_or("Expected NAME=value")?;
        let name = name.trim();
        let raw = raw.trim_start();
        let value = if let Some(quote @ ('\'' | '"' | '`')) = raw.chars().next() {
            let mut out = String::new();
            let mut part = &raw[1..];
            'quoted: loop {
                let mut escaped = false;
                let mut closed = None;
                for (index, c) in part.char_indices() {
                    if escaped {
                        out.push(match c {
                            'n' => '\n',
                            'r' => '\r',
                            't' => '\t',
                            other => other,
                        });
                        escaped = false;
                    } else if c == '\\' && quote != '\'' {
                        escaped = true;
                    } else if c == quote {
                        closed = Some(index);
                        break;
                    } else {
                        out.push(c);
                    }
                }
                if let Some(index) = closed {
                    let tail = part[index + 1..].trim_start();
                    if !tail.is_empty() && !tail.starts_with('#') {
                        return Err("Unexpected text after quoted value".into());
                    }
                    break 'quoted out;
                }
                if escaped {
                    return Err("Unterminated escape in vault value".into());
                }
                let Some(next) = lines.next() else {
                    return Err("Unterminated quoted value".into());
                };
                out.push('\n');
                part = next;
            }
        } else {
            bare_value(raw).to_owned()
        };
        if name == target {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

pub(super) fn names(input: &[u8], worker: bool) -> Result<BTreeMap<&str, bool>> {
    Ok(settings(input)?
        .into_iter()
        .map(|(name, setting)| {
            (
                name,
                if worker {
                    setting.one_line.is_some()
                } else {
                    setting.ready
                },
            )
        })
        .collect())
}

pub(super) struct Setting<'a> {
    pub(super) ready: bool,
    pub(super) one_line: Option<&'a str>,
}

// Preserve the document verbatim. Skip quoted continuations so a line inside
// a multiline secret can never appear in the public setting names.
pub(super) fn settings(input: &[u8]) -> Result<BTreeMap<&str, Setting<'_>>> {
    let text = std::str::from_utf8(input).map_err(|_| "Expected UTF-8 .env")?;
    if text.contains('\0') {
        return Err("Unexpected NUL in .env".into());
    }
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let mut settings = BTreeMap::new();
    while let Some(line) = lines.next() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line
            .strip_prefix("export")
            .and_then(|s| s.strip_prefix(char::is_whitespace))
            .unwrap_or(line);
        let (name, raw) = line.split_once('=').ok_or("Expected NAME=value")?;
        let name = name.trim();
        if !valid_name(name) {
            return Err("Invalid .env name".into());
        }
        let value = raw.trim_start();
        let mut one_line = None;
        let ready = if let Some(quote @ ('\'' | '"' | '`')) = value.chars().next() {
            let mut first = true;
            let mut part = &value[1..];
            loop {
                let mut escaped = false;
                if let Some(end) = part.find(|c| {
                    let closes = c == quote && !escaped;
                    escaped = c == '\\' && !escaped;
                    closes
                }) {
                    let tail = part[end + 1..].trim_start();
                    if !tail.is_empty() && !tail.starts_with('#') {
                        return Err("Unexpected text after quoted value".into());
                    }
                    if first && end > 0 && quote != '`' && !part[..end].contains('\\') {
                        one_line = Some(&part[..end]);
                    }
                    break !first || end > 0;
                }
                first = false;
                part = lines.next().ok_or("Unterminated quoted value")?;
            }
        } else {
            let bare = bare_value(value);
            let ready = !bare.is_empty();
            let plain = |c: char| !c.is_whitespace() && !"'\"`\\$".contains(c);
            if ready && bare.chars().all(plain) {
                one_line = Some(bare);
            }
            ready
        };
        if settings.insert(name, Setting { ready, one_line }).is_some() || settings.len() > 128 {
            return Err("Expected at most 128 unique .env names".into());
        }
    }
    if settings.is_empty() {
        return Err("No settings found".into());
    }
    Ok(settings)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
