//! Adapter-owned binding statuses, independent of native binding ABI numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum SessionError {
    MissingEvidence = 11,
    MalformedEvidence = 12,
    BindingMismatch = 13,
    InvalidSignature = 14,
    Rejected = 15,
    Unsupported = 16,
    Configuration = 17,
    Technical = 18,
}
impl SessionError {
    pub fn kind(self) -> &'static str {
        match self {
            Self::MissingEvidence => "missing_evidence",
            Self::MalformedEvidence => "malformed_evidence",
            Self::BindingMismatch => "binding_mismatch",
            Self::InvalidSignature => "invalid_signature",
            Self::Rejected => "rejected",
            Self::Unsupported => "unsupported",
            Self::Configuration => "invalid_configuration",
            Self::Technical => "technical",
        }
    }
}
