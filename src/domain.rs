//! Transport-independent tool results.
use serde_json::Value;

#[derive(Debug)]
pub struct ToolOutput {
    pub data: Value,
    pub image: Option<(Vec<u8>, String)>,
}

impl ToolOutput {
    pub fn json(data: Value) -> Self {
        Self { data, image: None }
    }

    pub fn image(data: Value, bytes: Vec<u8>, mime: impl Into<String>) -> Self {
        Self {
            data,
            image: Some((bytes, mime.into())),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolError {
    pub code: String,
    pub message: String,
}

impl ToolError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ToolError {}

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

tokio::task_local! {
    static OPERATION_CANCEL: Arc<AtomicBool>;
}

/// Cooperative cancellation at async backend boundaries only. A native event
/// already sent cannot be retracted. Outside an operation, no token is bound.
pub fn cancellation_requested() -> bool {
    OPERATION_CANCEL
        .try_with(|token| token.load(Ordering::Acquire))
        .unwrap_or(false)
}

/// A detached bounded sub-operation can retain the parent flag to stop if
/// its initiating caller times out or cancels before receiving the receipt.
pub(crate) fn cancellation_token() -> Option<Arc<AtomicBool>> {
    OPERATION_CANCEL.try_with(Arc::clone).ok()
}

pub(crate) async fn with_cancellation<F: std::future::Future>(
    token: Arc<AtomicBool>,
    task: F,
) -> F::Output {
    OPERATION_CANCEL.scope(token, task).await
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[tokio::test]
    async fn token_scoped_to_current_operation_and_observed_after_await() {
        let token = Arc::new(AtomicBool::new(false));
        assert!(!cancellation_requested());
        let sender = Arc::clone(&token);
        with_cancellation(token, async move {
            assert!(!cancellation_requested());
            let other = tokio::spawn(async {
                assert!(!cancellation_requested());
            });
            sender.store(true, Ordering::Release);
            other.await.unwrap();
            assert!(cancellation_requested());
        })
        .await;
        assert!(!cancellation_requested());
    }
}
