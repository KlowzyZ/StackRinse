//! Read-only discovery from the one official public release feed.
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read},
    time::Duration,
};

pub const SITE: &str = "https://github.com/KlowzyZ/StackRinse/releases";
const API: &str = "https://api.github.com/repos/KlowzyZ/StackRinse/releases?per_page=50";
const MAX_FEED: u64 = 1024 * 1024;
const MAX_NOTES: usize = 2400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Unsupported,
    NoRelease,
    Available,
    UpToDate,
    InstalledAhead,
}

#[derive(Clone, Copy)]
pub enum Target {
    WindowsX64,
    Unsupported,
}

impl Target {
    pub fn current() -> Self {
        if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Self::WindowsX64
        } else {
            Self::Unsupported
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    installed: String,
    status: Status,
    latest: Option<Release>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Release {
    version: String,
    prerelease: bool,
    notes: String,
}

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
}

type Result<T> = std::result::Result<T, &'static str>;

pub fn check(installed: &str, include_prerelease: bool) -> Result<Check> {
    let target = Target::current();
    if matches!(target, Target::Unsupported) {
        return evaluate(&[], installed, include_prerelease, target);
    }
    let feed = fetch()?;
    evaluate(&feed, installed, include_prerelease, target)
}

fn client() -> ureq::Agent {
    // This metadata-only connection uses the existing classical TLS provider.
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .max_redirects(0)
        .proxy(None)
        .max_response_header_size(32 * 1024)
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_global(Some(Duration::from_secs(8)))
        .max_idle_connections(0)
        .build()
        .into()
}

fn fetch() -> Result<Vec<u8>> {
    let mut response = client()
        .get(API)
        .header("User-Agent", "StackRinse")
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|error| match error {
            ureq::Error::Timeout(_) => "The release check timed out. Try again when connected.",
            ureq::Error::HostNotFound => {
                "Could not resolve GitHub. Check your connection and try again."
            }
            ureq::Error::StatusCode(403 | 429) => {
                "GitHub has limited release checks. Try again later."
            }
            _ => "GitHub release information is unavailable. Try again later.",
        })?;
    if response.status() != 200 {
        return Err("GitHub returned an unexpected release response.");
    }
    bounded(response.body_mut().as_reader())
}

fn bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader
        .take(MAX_FEED + 1)
        .read_to_end(&mut data)
        .map_err(|error| {
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) {
                "The release check timed out. Try again when connected."
            } else {
                "GitHub release data could not be read."
            }
        })?;
    if data.len() as u64 > MAX_FEED {
        return Err("GitHub release data exceeds the supported size.");
    }
    Ok(data)
}

fn evaluate(
    feed: &[u8],
    installed: &str,
    include_prerelease: bool,
    target: Target,
) -> Result<Check> {
    let installed_version =
        Version::parse(installed).map_err(|_| "Installed version could not be read.")?;
    if matches!(target, Target::Unsupported) {
        return Ok(Check {
            installed: installed.into(),
            status: Status::Unsupported,
            latest: None,
        });
    }
    let feed: Vec<Entry> =
        serde_json::from_slice(feed).map_err(|_| "GitHub returned invalid release metadata.")?;
    let latest = feed
        .into_iter()
        .filter_map(|entry| {
            if entry.draft || (entry.prerelease && !include_prerelease) || entry.tag_name.len() > 64
            {
                return None;
            }
            let version = Version::parse(entry.tag_name.strip_prefix('v')?).ok()?;
            if !version.build.is_empty()
                || entry.prerelease == version.pre.is_empty()
                || !has_package(&entry.assets, &version)
            {
                return None;
            }
            let release = Release {
                version: version.to_string(),
                prerelease: entry.prerelease,
                notes: notes(entry.body.as_deref().unwrap_or_default()),
            };
            Some((version, release))
        })
        .max_by(|(first, _), (second, _)| first.cmp_precedence(second));
    let status = match &latest {
        None => Status::NoRelease,
        Some((version, _)) => match installed_version.cmp_precedence(version) {
            std::cmp::Ordering::Less => Status::Available,
            std::cmp::Ordering::Equal => Status::UpToDate,
            std::cmp::Ordering::Greater => Status::InstalledAhead,
        },
    };
    Ok(Check {
        installed: installed.into(),
        status,
        latest: latest.map(|(_, release)| release),
    })
}

fn has_package(assets: &[Asset], version: &Version) -> bool {
    let expected = format!("StackRinse-v{version}-Windows-x64-Portable.zip");
    let mut matching = assets.iter().filter(|asset| asset.name == expected);
    matching
        .next()
        .is_some_and(|asset| asset.state == "uploaded" && asset.size > 0)
        && matching.next().is_none()
}

fn notes(body: &str) -> String {
    let mut safe = body
        .chars()
        .filter(|c| {
            matches!(c, '\n' | '\t')
                || (!c.is_control()
                    && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        })
        .take(MAX_NOTES + 1);
    let mut notes: String = safe.by_ref().take(MAX_NOTES).collect();
    if safe.next().is_some() {
        notes.push('…');
    }
    notes.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn entry(tag: &str, prerelease: bool, name: &str) -> Value {
        json!({
            "tag_name": tag, "draft": false, "prerelease": prerelease,
            "html_url": "https://unrelated.invalid/",
            "body": "Changes\u{202e}\u{0000}",
            "assets": [{"name": name, "state": "uploaded", "size": 123, "browser_download_url": "https://unrelated.invalid/"}],
        })
    }

    fn official(tag: &str, prerelease: bool) -> Value {
        entry(
            tag,
            prerelease,
            &format!("StackRinse-{tag}-Windows-x64-Portable.zip"),
        )
    }

    fn compare(entries: &[Value], installed: &str, include: bool) -> Check {
        evaluate(
            &serde_json::to_vec(entries).unwrap(),
            installed,
            include,
            Target::WindowsX64,
        )
        .unwrap()
    }

    #[test]
    fn channels_and_precedence_never_offer_downgrades() {
        let mut draft = official("v9.0.0", false);
        draft["draft"] = json!(true);
        let entries = [
            official("v2.0.0-alpha.2", true),
            official("v1.5.2", false),
            official("v2.0.0-alpha.10", true),
            draft,
            official("v3.0.0-alpha.1", false),
            official("v3.0.0", true),
            official("v99.1.01", false),
        ];
        let stable = compare(&entries, "1.6.0", false);
        assert_eq!(stable.status, Status::InstalledAhead);
        assert_eq!(stable.latest.unwrap().version, "1.5.2");
        let preview = compare(&entries, "1.6.0", true);
        assert_eq!(preview.status, Status::Available);
        let latest = preview.latest.unwrap();
        assert_eq!(latest.version, "2.0.0-alpha.10");
        assert_eq!(latest.notes, "Changes");
        assert_eq!(
            compare(&entries, "2.0.0-alpha.10", true).status,
            Status::UpToDate
        );
    }

    #[test]
    fn requires_unambiguous_published_windows_package_evidence() {
        let mut duplicate = official("v3.0.0", false);
        let asset = duplicate["assets"][0].clone();
        duplicate["assets"].as_array_mut().unwrap().push(asset);
        let entries = [
            duplicate,
            entry(
                "v4.0.0",
                false,
                "StackRinse-v4.0.0-Windows-arm64-Portable.zip",
            ),
            entry("v5.0.0", false, "StackRinse-v5.0.0-macOS-arm64.dmg"),
        ];
        assert_eq!(compare(&entries, "1.0.0", false).status, Status::NoRelease);
        let result = evaluate(b"", "1.0.0", false, Target::Unsupported).unwrap();
        assert_eq!(result.status, Status::Unsupported);
        let serialized =
            serde_json::to_string(&compare(&[official("v6.0.0", false)], "1.0.0", false)).unwrap();
        assert!(!serialized.contains("unrelated.invalid"));
    }

    #[test]
    fn refuses_invalid_and_oversized_feeds_and_disables_redirects() {
        assert!(evaluate(b"{", "1.0.0", false, Target::WindowsX64).is_err());
        assert!(bounded(io::repeat(0).take(MAX_FEED + 1)).is_err());
        assert_eq!(
            bounded(io::repeat(0).take(MAX_FEED)).unwrap().len() as u64,
            MAX_FEED
        );
        assert_eq!(
            notes(&"a".repeat(MAX_NOTES + 20)).chars().count(),
            MAX_NOTES + 1
        );
        let agent = client();
        assert!(agent.config().https_only());
        assert!(agent.config().proxy().is_none());
        assert_eq!(agent.config().max_redirects(), 0);
        assert!(agent.config().max_response_header_size() <= 32 * 1024);
    }

    #[test]
    #[ignore = "explicit live HTTPS check against public GitHub metadata"]
    fn reads_the_real_public_release_without_credentials() {
        let result =
            evaluate(&fetch().unwrap(), "0.2.0-alpha.1", true, Target::WindowsX64).unwrap();
        assert!(result.latest.is_some());
    }
}
