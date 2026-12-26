use super::generated;
use crate::workspace::Result;
use serde_json::Value;
use std::{fs, path::Path, time::Duration};

pub fn validate_endpoint(endpoint: &str) -> Result<()> {
    let uri: ureq::http::Uri = endpoint.parse()?;
    if endpoint.contains(['@', '#', '?'])
        || uri.authority().is_none()
        || uri.path().trim_end_matches('/') != "/agent-company"
        || !(uri.scheme_str() == Some("https")
            || (uri.scheme_str() == Some("http")
                && matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]"))))
    {
        return Err("Endpoint must be HTTPS or loopback HTTP ending in /agent-company, without credentials, query or fragment".into());
    }
    Ok(())
}

pub fn connection(
    endpoint: &str,
    credential: &Path,
    route: &str,
    seconds: u64,
) -> Result<(ureq::Agent, String, String)> {
    validate_endpoint(endpoint)?;
    let token = fs::read_to_string(credential)?;
    let authorization = format!("Bearer {}", token.trim());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into();
    let url = format!("{}/api/{route}", endpoint.trim_end_matches('/'));
    Ok((agent, url, authorization))
}

pub(super) const TIMED_OUT: &str = "Controller timed out after 2 seconds.";

// The hook may display this error in a terminal. Keep paths, headers and bodies private.
pub(super) fn hook(
    endpoint: &str,
    credential: &Path,
    route: &str,
    payload: Value,
    recover: bool,
) -> std::result::Result<Value, String> {
    let problem = |error| match error {
        ureq::Error::Timeout(_) => TIMED_OUT,
        ureq::Error::Json(_) => "Invalid controller JSON.",
        _ => "Controller request failed.",
    };
    let (http, url, key) = connection(endpoint, credential, route, 2)
        .map_err(|_| "Local endpoint or credential is unavailable.")?;
    // Only the read can cross a controller restart. A claim may already have taken effect.
    let start = std::time::Instant::now();
    use std::io::ErrorKind::{ConnectionRefused, ConnectionReset, UnexpectedEof};
    let mut response = loop {
        let remaining = Duration::from_secs(2)
            .checked_sub(start.elapsed())
            .ok_or_else(|| problem(ureq::Error::Timeout(ureq::Timeout::Global)))?;
        match http
            .post(&url)
            .config()
            .timeout_global(Some(remaining))
            .build()
            .header("authorization", &key)
            .send_json(&payload)
        {
            Err(ureq::Error::Io(ref e))
                if matches!(
                    e.kind(),
                    ConnectionRefused | ConnectionReset | UnexpectedEof
                ) && let Some(at) =
                    generated::hook_retry(route, recover, start.elapsed().as_millis() as u64) =>
            {
                std::thread::sleep(Duration::from_millis(at).saturating_sub(start.elapsed()));
            }
            result => break result.map_err(problem)?,
        }
    };
    if !response.status().is_success() {
        return Err(format!(
            "Controller returned HTTP {}.",
            response.status().as_u16()
        ));
    }
    response
        .body_mut()
        .read_json()
        .map_err(|e| problem(e).to_owned())
}
