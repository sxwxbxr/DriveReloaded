use std::fmt;

/// Fehlerarten nach `error.code` im Vertrag. Unbekannte Codes landen bei `Internal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    InvalidInput,
    Unauthorized,
    Forbidden,
    VaultLocked,
    NotFound,
    Conflict,
    PreconditionFailed,
    PayloadTooLarge,
    Maintenance,
    Internal,
    /// Server nicht erreichbar oder Antwort nicht lesbar.
    Unreachable,
    /// Der Endpunkt fehlt im Server (noch `planned` im Vertrag).
    NotAvailable,
}

impl ErrorKind {
    pub fn from_code(code: &str) -> Self {
        match code {
            "invalid_input" => Self::InvalidInput,
            "unauthorized" => Self::Unauthorized,
            "forbidden" => Self::Forbidden,
            "vault_locked" => Self::VaultLocked,
            "not_found" => Self::NotFound,
            "conflict" => Self::Conflict,
            "precondition_failed" => Self::PreconditionFailed,
            "payload_too_large" => Self::PayloadTooLarge,
            "maintenance" => Self::Maintenance,
            _ => Self::Internal,
        }
    }

    /// Erklärung für den KI-Client, damit er sinnvoll reagieren kann.
    fn describe(self) -> &'static str {
        match self {
            Self::InvalidInput => "ungültige Eingabe",
            Self::Unauthorized => "Zugangstoken ungültig oder abgelaufen",
            Self::Forbidden => "keine Berechtigung",
            Self::VaultLocked => "dieser Bereich ist für KI-Zugriff gesperrt",
            Self::NotFound => "nicht gefunden",
            Self::Conflict => "Ziel existiert schon",
            Self::PreconditionFailed => "die Datei wurde inzwischen geändert",
            Self::PayloadTooLarge => "zu gross",
            Self::Maintenance => "der Server ist in Wartung, später erneut versuchen",
            Self::Internal => "Serverfehler",
            Self::Unreachable => "Server nicht erreichbar",
            Self::NotAvailable => "der Server bietet das noch nicht an",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub kind: ErrorKind,
    pub message: String,
}

impl ApiError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            f.write_str(self.kind.describe())
        } else {
            write!(f, "{}: {}", self.kind.describe(), self.message)
        }
    }
}

impl std::error::Error for ApiError {}

pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_codes_and_treats_unknown_as_internal() {
        assert_eq!(ErrorKind::from_code("vault_locked"), ErrorKind::VaultLocked);
        assert_eq!(ErrorKind::from_code("neu_erfunden"), ErrorKind::Internal);
    }

    #[test]
    fn display_explains_kind_and_message() {
        assert_eq!(
            ApiError::new(ErrorKind::NotFound, "a.txt").to_string(),
            "nicht gefunden: a.txt"
        );
        assert_eq!(
            ApiError::new(ErrorKind::Maintenance, "").to_string(),
            "der Server ist in Wartung, später erneut versuchen"
        );
    }
}
