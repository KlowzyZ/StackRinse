use crate::containers::{
    BuildCache, Container, ContainerError as Error, ContainerReport, Image, Volume,
};
use serde::Deserialize;
use std::collections::HashSet;

const DISPLAY: usize = 12;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Response {
    layers_size: Option<i64>,
    images: Option<Vec<RawImage>>,
    containers: Option<Vec<RawContainer>>,
    volumes: Option<Vec<RawVolume>>,
    build_cache: Option<Vec<RawCache>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawImage {
    id: String,
    repo_tags: Option<Vec<String>>,
    size: Option<i64>,
    shared_size: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawContainer {
    id: String,
    names: Option<Vec<String>>,
    state: String,
    size_rw: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawVolume {
    name: String,
    driver: String,
    labels: Option<Marker>,
    usage_data: Option<VolumeUsage>,
}

#[derive(Deserialize)]
struct Marker {
    #[serde(rename = "com.docker.volume.anonymous")]
    anonymous: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct VolumeUsage {
    size: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawCache {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "Type")]
    kind: String,
    size: Option<i64>,
    shared: Option<bool>,
    in_use: Option<bool>,
}

fn bytes(input: Option<i64>) -> Option<u64> {
    input.and_then(|value| u64::try_from(value).ok())
}

fn label(input: &str) -> String {
    input
        .chars()
        .filter(|character| !character.is_control())
        .take(240)
        .collect()
}

fn rank<T>(
    mut items: Vec<T>,
    size: impl Fn(&T) -> Option<u64>,
    name: impl Fn(&T) -> &str,
) -> Vec<T> {
    let order = |a: &T, b: &T| size(b).cmp(&size(a)).then_with(|| name(a).cmp(name(b)));
    if items.len() > DISPLAY {
        items.select_nth_unstable_by(DISPLAY, order);
        items.truncate(DISPLAY);
    }
    items.sort_by(order);
    items
}

pub(super) fn parse(payload: &[u8], endpoint: String) -> Result<ContainerReport, Error> {
    let raw: Response = serde_json::from_slice(payload).map_err(|_| Error::Response)?;
    if raw.images.is_none()
        && raw.containers.is_none()
        && raw.volumes.is_none()
        && raw.build_cache.is_none()
    {
        return Err(Error::Response);
    }
    let mut seen = HashSet::new();
    let images: Vec<_> = raw
        .images
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| {
            if !seen.insert(item.id) {
                return None;
            }
            let tag = item
                .repo_tags
                .as_deref()
                .and_then(|tags| tags.iter().filter(|tag| *tag != "<none>:<none>").min());
            Some(Image {
                label: tag.map_or_else(|| "Untagged image".into(), |value| label(value)),
                logical_bytes: bytes(item.size),
                shared_bytes: bytes(item.shared_size),
            })
        })
        .collect();
    seen.clear();
    let mut running_count = 0;
    let mut stopped_count = 0;
    let mut other_count = 0;
    let containers: Vec<_> = raw
        .containers
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| {
            if !seen.insert(item.id) {
                return None;
            }
            let state = match item.state.as_str() {
                "running" | "paused" | "restarting" => {
                    running_count += 1;
                    item.state
                }
                "created" | "exited" | "dead" => {
                    stopped_count += 1;
                    item.state
                }
                _ => {
                    other_count += 1;
                    "other".into()
                }
            };
            let name = item.names.as_deref().and_then(|names| names.iter().min());
            Some(Container {
                label: name.map_or_else(
                    || "Unnamed container".into(),
                    |value| label(value.trim_start_matches('/')),
                ),
                state,
                writable_bytes: bytes(item.size_rw),
            })
        })
        .collect();
    seen.clear();
    let volumes: Vec<_> = raw
        .volumes
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| {
            if !seen.insert(item.name.clone()) {
                return None;
            }
            Some(Volume {
                label: label(&item.name),
                driver: label(&item.driver),
                anonymous_marker: item.labels.is_some_and(|marker| marker.anonymous.is_some()),
                reported_bytes: bytes(item.usage_data.and_then(|usage| usage.size)),
            })
        })
        .collect();
    seen.clear();
    let build_cache: Vec<_> = raw
        .build_cache
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| {
            if !seen.insert(item.id) {
                return None;
            }
            Some(BuildCache {
                kind: label(&item.kind),
                reported_bytes: bytes(item.size),
                shared: item.shared,
                in_use: item.in_use,
            })
        })
        .collect();
    Ok(ContainerReport {
        endpoint,
        image_layers_bytes: bytes(raw.layers_size),
        image_count: images.len(),
        running_count,
        stopped_count,
        other_count,
        volume_count: volumes.len(),
        build_cache_count: build_cache.len(),
        images: rank(images, |row| row.logical_bytes, |row| &row.label),
        containers: rank(containers, |row| row.writable_bytes, |row| &row.label),
        volumes: rank(volumes, |row| row.reported_bytes, |row| &row.label),
        build_cache: rank(build_cache, |row| row.reported_bytes, |row| &row.kind),
    })
}
