//! Update check against the project's GitHub releases. The app never downloads
//! or installs anything on its own: it reports a newer version and links to the
//! release page, where the installer and its SHA-256 checksum are published.

use std::time::Duration;

use serde::{Deserialize, Serialize};

const LATEST_RELEASE_API: &str = "https://api.github.com/repos/emmzde/GiveMeJob/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/emmzde/GiveMeJob/releases";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateInfo {
    pub(crate) current_version: String,
    pub(crate) latest_version: Option<String>,
    pub(crate) available: bool,
    pub(crate) release_url: String,
    pub(crate) notes: Option<String>,
    pub(crate) published_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Parses "v2.1.0" / "2.1.0" / "2.1.0-beta.1" into comparable numbers. Pre-release
/// versions sort below the release.
pub(crate) fn parse_version(value: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = value.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match trimmed.split_once('-') {
        Some((core, pre)) => (core, !pre.is_empty()),
        None => (trimmed, false),
    };
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let major = parts.next()??;
    let minor = parts.next().unwrap_or(Some(0))?;
    let patch = parts.next().unwrap_or(Some(0))?;
    Some((major, minor, patch, !pre))
}

/// True for pages of this project's repository on GitHub.
pub(crate) fn is_project_url(url: &str) -> bool {
    url == RELEASES_PAGE
        || (url.starts_with("https://github.com/emmzde/GiveMeJob/") && !url.contains(".."))
}

pub(crate) fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

pub(crate) fn evaluate(current: &str, release_json: &serde_json::Value) -> UpdateInfo {
    let release = serde_json::from_value::<GithubRelease>(release_json.clone()).ok();
    match release.filter(|release| !release.draft && !release.prerelease) {
        Some(release) => {
            let latest = release.tag_name.trim_start_matches(['v', 'V']).to_owned();
            let release_url = if is_project_url(&release.html_url) {
                release.html_url
            } else {
                RELEASES_PAGE.to_owned()
            };
            UpdateInfo {
                current_version: current.to_owned(),
                available: is_newer(&latest, current),
                latest_version: Some(latest),
                release_url,
                notes: release.body.map(|body| body.chars().take(4000).collect()),
                published_at: release.published_at,
            }
        }
        None => UpdateInfo {
            current_version: current.to_owned(),
            latest_version: None,
            available: false,
            release_url: RELEASES_PAGE.to_owned(),
            notes: None,
            published_at: None,
        },
    }
}

pub(crate) async fn check() -> Result<UpdateInfo, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("GiveMeJob/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(15))
        .https_only(true)
        .build()
        .map_err(|_| "client".to_owned())?;
    let response = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| "network".to_owned())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(evaluate(
            env!("CARGO_PKG_VERSION"),
            &serde_json::Value::Null,
        ));
    }
    if !response.status().is_success() {
        return Err(format!("http_{}", response.status().as_u16()));
    }
    let json = response
        .json::<serde_json::Value>()
        .await
        .map_err(|_| "invalid_response".to_owned())?;
    Ok(evaluate(env!("CARGO_PKG_VERSION"), &json))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{evaluate, is_newer, parse_version};

    #[test]
    fn versions_compare_semantically() {
        assert!(is_newer("v2.0.1", "2.0.0"));
        assert!(is_newer("2.1.0", "2.0.9"));
        assert!(is_newer("2.0.0", "2.0.0-beta.2"));
        assert!(!is_newer("2.0.0-beta.3", "2.0.0"));
        assert!(!is_newer("1.9.9", "2.0.0"));
        assert!(!is_newer("garbage", "2.0.0"));
        assert_eq!(parse_version("v10.2"), Some((10, 2, 0, true)));
    }

    #[test]
    fn release_payloads_are_evaluated_safely() {
        let info = evaluate(
            "2.0.0",
            &json!({"tag_name": "v2.1.0", "html_url": "https://github.com/emmzde/GiveMeJob/releases/tag/v2.1.0", "body": "Notes", "published_at": "2027-01-01T00:00:00Z"}),
        );
        assert!(info.available);
        assert_eq!(info.latest_version.as_deref(), Some("2.1.0"));
        let spoofed = evaluate(
            "2.0.0",
            &json!({"tag_name": "v9.0.0", "html_url": "https://evil.example/download"}),
        );
        assert_eq!(
            spoofed.release_url,
            "https://github.com/emmzde/GiveMeJob/releases"
        );
        let prerelease = evaluate(
            "2.0.0",
            &json!({"tag_name": "v3.0.0-rc.1", "html_url": "https://github.com/emmzde/GiveMeJob/releases/tag/v3.0.0-rc.1", "prerelease": true}),
        );
        assert!(!prerelease.available);
        assert!(!evaluate("2.0.0", &serde_json::Value::Null).available);
    }
}
