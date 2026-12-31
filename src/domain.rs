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
