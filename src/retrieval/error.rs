use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::request::OperationCancellation;

#[derive(Debug)]
pub(crate) enum SourceError {
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    Index(rusqlite::Error),
    Invalid(String),
    MalformedPdf(String),
    PdfTimeout,
    Cancelled,
    BudgetExhausted,
}

impl SourceError {
    pub(super) fn io(action: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.to_path_buf(),
            source,
        }
    }

    pub(super) fn is_missing_file(&self) -> bool {
        matches!(self, Self::Io { source, .. } if source.kind() == io::ErrorKind::NotFound)
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                action,
                path,
                source,
            } => write!(formatter, "cannot {action} {}: {source}", path.display()),
            Self::Index(source) if super::index::is_damaged(source) => write!(
                formatter,
                "the source index is damaged ({source}); run `magnesium init` to build it again"
            ),
            Self::Index(source) => write!(formatter, "the source index failed: {source}"),
            Self::Invalid(message) | Self::MalformedPdf(message) => formatter.write_str(message),
            Self::PdfTimeout => write!(
                formatter,
                "PDF extraction exceeded the {}-second deadline",
                super::pdf::DEADLINE.as_secs()
            ),
            Self::Cancelled => formatter.write_str(
                "source_operation_cancelled: request cancelled; retry only if retrieval is still wanted",
            ),
            Self::BudgetExhausted => formatter.write_str(
                "source_search_budget_exhausted: retrieval is incomplete; narrow the query or path scope and retry; this is not evidence that no source exists",
            ),
        }
    }
}

impl Error for SourceError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Index(source) => Some(source),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for SourceError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(rusqlite::ErrorCode::OperationInterrupted) => Self::Cancelled,
            _ => Self::Index(error),
        }
    }
}

impl OperationCancellation {
    pub(crate) fn check(&self) -> Result<(), SourceError> {
        if self.is_cancelled() {
            return Err(SourceError::Cancelled);
        }
        Ok(())
    }
}
