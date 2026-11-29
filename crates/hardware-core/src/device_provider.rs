use shookshmam_device_model::DeviceRecord;
use std::fmt;

/// Typed error returned across the device provider adapter boundary.
#[derive(Debug, Clone)]
pub enum DeviceProviderError {
    /// Feature/provider not implemented on this platform or build.
    NotImplemented,
    /// The process lacks permission to read from the device.
    PermissionDenied,
    /// The connection to the device or service is unavailable.
    Unavailable,
    /// An I/O error occurred while talking to the device/service.
    Io(String),
    /// Data could not be parsed or failed validation.
    InvalidData(String),
    /// The operation exceeded its deadline.
    Timeout,
    /// The service or device returned a protocol error.
    ProtocolError(String),
}

impl fmt::Display for DeviceProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceProviderError::NotImplemented => {
                write!(f, "not implemented on this platform")
            }
            DeviceProviderError::PermissionDenied => write!(f, "permission denied"),
            DeviceProviderError::Unavailable => write!(f, "service or device unavailable"),
            DeviceProviderError::Io(e) => write!(f, "I/O error: {e}"),
            DeviceProviderError::InvalidData(e) => write!(f, "invalid data: {e}"),
            DeviceProviderError::Timeout => write!(f, "operation timed out"),
            DeviceProviderError::ProtocolError(e) => write!(f, "protocol error: {e}"),
        }
    }
}

impl std::error::Error for DeviceProviderError {}

/// A read-only source of device discovery and capability information.
///
/// Implementations must be `Send + Sync` so they can be used across threads.
/// Implementations must never panic for ordinary error conditions — return a
/// [`DeviceProviderError`] instead. Device discovery is optional; if unavailable,
/// the application continues to work normally.
pub trait DeviceProvider: Send + Sync {
    /// Short stable identifier, e.g., `"openrgb"`, `"lian-li"`.
    fn provider_id(&self) -> &'static str;

    /// Minimum polling interval this provider tolerates, in milliseconds.
    fn min_interval_ms(&self) -> u64 {
        5000
    }

    /// Discover devices from this provider. Returns an empty vector if no devices
    /// are found, but should return an error if the connection failed or is
    /// unavailable. Only read-only information is returned; no state is modified.
    fn discover(&self) -> Result<Vec<DeviceRecord>, DeviceProviderError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_display() {
        let err = DeviceProviderError::Io("test error".to_string());
        assert_eq!(err.to_string(), "I/O error: test error");

        let err = DeviceProviderError::ProtocolError("bad frame".to_string());
        assert_eq!(err.to_string(), "protocol error: bad frame");
    }
}
