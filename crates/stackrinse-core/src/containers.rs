//! Docker Engine storage observations. The only transport is an explicit
//! local Unix socket with one fixed, read-only API request.
#[cfg(target_os = "linux")]
mod linux;

use serde::Serialize;
use std::sync::atomic::AtomicBool;

#[derive(Debug, thiserror::Error)]
pub enum ContainerError {
    #[error("Container storage is supported on Linux with a local Docker Engine Unix socket.")]
    Unsupported,
    #[error("A Docker context, host, or TLS override is outside the supported local endpoints.")]
    Endpoint,
    #[error("The supported Docker Unix socket is unavailable or inaccessible.")]
    Unavailable,
    #[error("The Docker Unix socket changed or its peer could not be verified.")]
    Peer,
    #[error("Docker storage discovery was cancelled.")]
    Cancelled,
    #[error("The Docker storage request exceeded its time limit.")]
    Timeout,
    #[error("Docker did not provide a supported disk usage response.")]
    Response,
    #[error("The Docker disk usage response exceeded the measurement limit.")]
    TooLarge,
}

#[derive(Debug, Serialize)]
pub struct ContainerReport {
    pub endpoint: String,
    pub image_layers_bytes: Option<u64>,
    pub image_count: usize,
    pub running_count: usize,
    pub stopped_count: usize,
    pub other_count: usize,
    pub volume_count: usize,
    pub build_cache_count: usize,
    pub images: Vec<Image>,
    pub containers: Vec<Container>,
    pub volumes: Vec<Volume>,
    pub build_cache: Vec<BuildCache>,
}

#[derive(Debug, Serialize)]
pub struct Image {
    pub label: String,
    pub logical_bytes: Option<u64>,
    pub shared_bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct Container {
    pub label: String,
    pub state: String,
    pub writable_bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct Volume {
    pub label: String,
    pub driver: String,
    pub anonymous_marker: bool,
    pub reported_bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct BuildCache {
    pub kind: String,
    pub reported_bytes: Option<u64>,
    pub shared: Option<bool>,
    pub in_use: Option<bool>,
}

pub fn measure(cancel: &AtomicBool) -> Result<ContainerReport, ContainerError> {
    #[cfg(target_os = "linux")]
    return linux::measure(cancel);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cancel;
        Err(ContainerError::Unsupported)
    }
}
