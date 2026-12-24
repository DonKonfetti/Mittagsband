//! Errors of the store.
use crate::context::Context;
use anyhow::Result;

#[derive(Debug, Clone)]
pub struct ChangeError {
    pub code: String,
    pub message: String,
}
impl std::fmt::Display for ChangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ChangeError {}
/// `code` steht im Betriebsprotokoll und ist deshalb immer ein fester Text.
pub(super) fn change_error(code: &'static str, message: impl Into<String>) -> anyhow::Error {
    ChangeError {
        code: code.into(),
        message: message.into(),
    }
    .into()
}

pub(super) fn context_result<T>(ctx: &Context, result: Result<T>) -> Result<T> {
    result.map_err(|error| {
        if ctx.is_cancelled() {
            error.context(crate::context::Cancelled)
        } else if ctx.is_expired() {
            error.context(crate::context::DeadlineExceeded)
        } else {
            error
        }
    })
}
