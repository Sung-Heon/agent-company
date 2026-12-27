use std::fmt;

#[derive(Debug)]
pub enum CaptureFailure {
    Unavailable(String),
    Invalid(String),
    ServerExit(String),
    ServerUnavailable(String),
}

impl CaptureFailure {
    pub(crate) fn unavailable(error: impl fmt::Display) -> Self {
        Self::Unavailable(error.to_string())
    }

    pub(crate) fn invalid(error: impl fmt::Display) -> Self {
        Self::Invalid(error.to_string())
    }
}

impl fmt::Display for CaptureFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(error)
            | Self::Invalid(error)
            | Self::ServerExit(error)
            | Self::ServerUnavailable(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for CaptureFailure {}
