use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(crate) fn timestamp(text: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc3339).ok()
}

pub(crate) fn stamp(unix: i64) -> Option<String> {
    let at = OffsetDateTime::from_unix_timestamp(unix).ok()?;
    at.format(&Rfc3339).ok()
}

pub(crate) fn seconds(text: &str) -> Option<i64> {
    Some(timestamp(text)?.unix_timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_recorded_parses_unix_floor() {
        assert_eq!(seconds("2026-12-11T00:22:39.783Z"), Some(1796948559));
        assert_eq!(seconds("1970-01-01T00:00:01Z"), Some(1));
        assert_eq!(seconds("not a date"), None);
        assert_eq!(seconds("1970-01-01T09:00:01.500+09:00"), Some(1));
        assert_eq!(seconds("2026-02-29T00:00:00Z"), None);
    }
}
