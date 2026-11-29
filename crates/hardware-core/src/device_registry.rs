use crate::device_provider::DeviceProvider;
use serde::Serialize;
use shookshmam_device_model::DeviceRecord;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Per-provider outcome of a device discovery pass.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceProviderStatus {
    pub provider_id: String,
    pub devices_found: usize,
    pub ok: bool,
    pub last_error: Option<String>,
}

/// Result of discovering devices from all registered providers.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceCollectResult {
    pub discovered_at_unix_ms: i64,
    pub devices: Vec<DeviceRecord>,
    pub providers: Vec<DeviceProviderStatus>,
}

/// Owns the set of device providers and aggregates their discoveries.
///
/// A single failing (or panicking) provider marks itself not-ok and records the
/// error, but never aborts discovery of the others. This follows the same
/// isolation pattern as the sensor registry.
#[derive(Default)]
pub struct DeviceRegistry {
    providers: Vec<Box<dyn DeviceProvider>>,
}

impl DeviceRegistry {
    pub fn new() -> Self {
        DeviceRegistry { providers: Vec::new() }
    }

    pub fn register(&mut self, provider: Box<dyn DeviceProvider>) {
        self.providers.push(provider);
    }

    pub fn provider_ids(&self) -> Vec<&'static str> {
        self.providers.iter().map(|p| p.provider_id()).collect()
    }

    /// Discover devices across all providers (panic/error isolated).
    pub fn discover(&self, now_ms: i64) -> DeviceCollectResult {
        let mut all_devices: Vec<DeviceRecord> = Vec::new();
        let mut statuses: Vec<DeviceProviderStatus> = Vec::with_capacity(self.providers.len());

        for provider in &self.providers {
            let pid = provider.provider_id();
            let outcome = catch_unwind(AssertUnwindSafe(|| provider.discover()));

            let status = match outcome {
                Ok(Ok(devices)) => {
                    let count = devices.len();
                    all_devices.extend(devices);
                    DeviceProviderStatus {
                        provider_id: pid.to_string(),
                        devices_found: count,
                        ok: true,
                        last_error: None,
                    }
                }
                Ok(Err(e)) => DeviceProviderStatus {
                    provider_id: pid.to_string(),
                    devices_found: 0,
                    ok: false,
                    last_error: Some(e.to_string()),
                },
                Err(_) => DeviceProviderStatus {
                    provider_id: pid.to_string(),
                    devices_found: 0,
                    ok: false,
                    last_error: Some("provider panicked".to_string()),
                },
            };
            statuses.push(status);
        }

        DeviceCollectResult { discovered_at_unix_ms: now_ms, devices: all_devices, providers: statuses }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device_provider::{DeviceProvider, DeviceProviderError};
    use shookshmam_device_model::{DeviceType, ValidationStatus};

    struct GoodDeviceProvider;
    impl DeviceProvider for GoodDeviceProvider {
        fn provider_id(&self) -> &'static str {
            "good"
        }
        fn discover(&self) -> Result<Vec<DeviceRecord>, DeviceProviderError> {
            Ok(vec![DeviceRecord::new("dev1", "Test Device", DeviceType::Other, "good", 100)])
        }
    }

    struct FailingDeviceProvider;
    impl DeviceProvider for FailingDeviceProvider {
        fn provider_id(&self) -> &'static str {
            "failing"
        }
        fn discover(&self) -> Result<Vec<DeviceRecord>, DeviceProviderError> {
            Err(DeviceProviderError::Unavailable)
        }
    }

    struct PanickingDeviceProvider;
    impl DeviceProvider for PanickingDeviceProvider {
        fn provider_id(&self) -> &'static str {
            "panicky"
        }
        fn discover(&self) -> Result<Vec<DeviceRecord>, DeviceProviderError> {
            panic!("provider panic");
        }
    }

    #[test]
    fn discovers_from_good_provider() {
        let mut reg = DeviceRegistry::new();
        reg.register(Box::new(GoodDeviceProvider));
        let result = reg.discover(100);
        assert_eq!(result.devices.len(), 1);
        assert!(result.providers[0].ok);
    }

    #[test]
    fn failing_provider_is_isolated() {
        let mut reg = DeviceRegistry::new();
        reg.register(Box::new(GoodDeviceProvider));
        reg.register(Box::new(FailingDeviceProvider));
        let result = reg.discover(100);
        assert_eq!(result.devices.len(), 1);
        let failing = result.providers.iter().find(|p| p.provider_id == "failing").unwrap();
        assert!(!failing.ok);
        assert!(failing.last_error.as_deref().unwrap().contains("unavailable"));
    }

    #[test]
    fn panicking_provider_does_not_crash() {
        let mut reg = DeviceRegistry::new();
        reg.register(Box::new(GoodDeviceProvider));
        reg.register(Box::new(PanickingDeviceProvider));
        let result = reg.discover(100);
        assert_eq!(result.devices.len(), 1);
        let p = result.providers.iter().find(|p| p.provider_id == "panicky").unwrap();
        assert!(!p.ok);
        assert_eq!(p.last_error.as_deref(), Some("provider panicked"));
    }

    #[test]
    fn empty_discovery_is_not_an_error() {
        struct EmptyProvider;
        impl DeviceProvider for EmptyProvider {
            fn provider_id(&self) -> &'static str {
                "empty"
            }
            fn discover(&self) -> Result<Vec<DeviceRecord>, DeviceProviderError> {
                Ok(vec![])
            }
        }
        let mut reg = DeviceRegistry::new();
        reg.register(Box::new(EmptyProvider));
        let result = reg.discover(100);
        assert_eq!(result.devices.len(), 0);
        assert!(result.providers[0].ok);
    }

    #[test]
    fn device_records_preserve_metadata() {
        let dev = DeviceRecord::new("id1", "My Device", DeviceType::LightingZone, "provider", 100)
            .with_capability(
                shookshmam_device_model::Capability::RgbEffectWrite,
                ValidationStatus::Unvalidated,
            );

        assert_eq!(dev.id, "id1");
        assert_eq!(dev.name, "My Device");
        assert_eq!(dev.provider, "provider");
        assert_eq!(dev.capabilities.len(), 1);
    }
}
