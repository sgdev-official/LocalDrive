use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct AppError(pub String);

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for AppError {}

impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> Self {
        Self(format!("System error: {error}"))
    }
}

impl From<String> for AppError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for AppError {
    fn from(message: &str) -> Self {
        Self(message.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(error: serde_json::Error) -> Self {
        Self(format!("Could not read a response: {error}"))
    }
}

impl From<std::time::SystemTimeError> for AppError {
    fn from(error: std::time::SystemTimeError) -> Self {
        Self(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, AppError>;
