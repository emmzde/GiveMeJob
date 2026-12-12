//! Update check against the project's GitHub releases. The app never downloads
//! or installs anything on its own: it reports a newer version and links to the
//! release page, where the installer and its SHA-256 checksum are published.

use std::time::Duration;

use semver::Version;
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

/// Stable releases are canonical SemVer, optionally prefixed by one v.
/// Older releases also used a two-component tag (e.g. v1.1).
fn parse_version(tag: &str) -> Option<Version> {
    let value = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    if value.matches('.').count() == 1 && value.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        Version::parse(&format!("{value}.0")).ok()
    } else {
        Version::parse(value).ok()
    }
}

fn stable_version(tag: &str) -> Option<Version> {
    parse_version(tag).filter(|version| version.pre.is_empty())
}

/// The UI can open the release index or a single stable tag, never a supplied
/// asset, another repository, or a URL with unrelated query parameters.
pub(crate) fn is_project_url(url: &str) -> bool {
    url == RELEASES_PAGE
        || url
            .strip_prefix(RELEASES_PAGE)
            .and_then(|tail| tail.strip_prefix("/tag/"))
            .and_then(stable_version)
            .is_some()
}

fn evaluate(current: &str, release: GithubRelease) -> Result<UpdateInfo, String> {
    if release.draft || release.prerelease {
        return Err("not_stable".to_owned());
    }
    let latest = stable_version(&release.tag_name).ok_or("invalid_release_tag")?;
    let installed = parse_version(current).ok_or("invalid_current_version")?;
    let expected = format!("{RELEASES_PAGE}/tag/{}", release.tag_name);
    let release_url = if release.html_url == expected {
        expected
    } else {
        RELEASES_PAGE.to_owned()
    };
    Ok(UpdateInfo {
        current_version: current.to_owned(),
        latest_version: Some(latest.to_string()),
        available: latest.cmp_precedence(&installed).is_gt(),
        release_url,
        notes: release.body.map(|body| body.chars().take(4000).collect()),
        published_at: release.published_at,
    })
}

pub(crate) async fn check() -> Result<UpdateInfo, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("GiveMeJob/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(15))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "client".to_owned())?;
    let response = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| "network".to_owned())?;
    // A missing release, unavailable repository or invalid response is not
    // evidence that this version is up to date.
    if !response.status().is_success() {
        return Err(format!("http_{}", response.status().as_u16()));
    }
    let release = response
        .json::<GithubRelease>()
        .await
        .map_err(|_| "invalid_response".to_owned())?;
    evaluate(env!("CARGO_PKG_VERSION"), release)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{evaluate, is_project_url, GithubRelease, RELEASES_PAGE};

    fn release(tag: &str) -> GithubRelease {
        serde_json::from_value(json!({
            "tag_name": tag,
            "html_url": format!("{RELEASES_PAGE}/tag/{tag}"),
            "published_at": "2026-12-01T00:00:00Z",
        }))
        .unwrap()
    }

    #[test]
    fn uses_semver_precedence_including_legacy_tags_and_builds() {
        for (candidate, current, expected) in [
            ("v2.0.1", "2.0.0", true),
            ("v2.10", "2.9.9", true),
            ("2.0.0", "2.0.0-beta.2", true),
            ("v2.0.0+ci.41", "2.0.0+ci.1", false),
            ("2.0.0", "2.0.0", false),
            ("1.9.9", "2.0.0", false),
        ] {
            assert_eq!(
                evaluate(current, release(candidate)).unwrap().available,
                expected
            );
        }
    }

    #[test]
    fn ignores_unpublished_and_invalid_releases_instead_of_claiming_up_to_date() {
        for tag in [
            "v2.0.0-rc.1",
            "v3.0.0.0",
            "vv3.0.0",
            "03.0.0",
            "3.0.0-",
            "garbage",
        ] {
            assert!(evaluate("2.0.0", release(tag)).is_err(), "{tag}");
        }
        let mut item = release("v3.0.0");
        item.prerelease = true;
        assert!(evaluate("2.0.0", item).is_err());
        let mut draft = release("v3.0.0");
        draft.draft = true;
        assert!(evaluate("2.0.0", draft).is_err());
        assert!(evaluate("invalid", release("v3.0.0")).is_err());
    }

    #[test]
    fn permits_only_the_project_release_index_and_stable_tag_pages() {
        assert!(is_project_url(RELEASES_PAGE));
        let mut item = release("v2.1.0");
        item.body = Some("я".repeat(4100));
        let info = evaluate("2.0.0", item).unwrap();
        assert_eq!(info.notes.unwrap().chars().count(), 4000);
        assert_eq!(info.latest_version.as_deref(), Some("2.1.0"));
        assert_eq!(info.release_url, format!("{RELEASES_PAGE}/tag/v2.1.0"));
        assert!(is_project_url(&info.release_url));
        for suffix in [
            "/download/app.exe",
            "/tag/v3.0.0?x=y",
            "/tag/v3.0.0-beta",
            "/tag/../",
        ] {
            assert!(!is_project_url(&format!("{RELEASES_PAGE}{suffix}")));
        }
        let mut other = release("v2.1.0");
        other.html_url = "https://example.com/releases".to_owned();
        assert_eq!(evaluate("2.0.0", other).unwrap().release_url, RELEASES_PAGE);
        let mut mismatch = release("v2.1.0");
        mismatch.html_url = format!("{RELEASES_PAGE}/tag/v1.0.0");
        assert_eq!(
            evaluate("2.0.0", mismatch).unwrap().release_url,
            RELEASES_PAGE
        );
    }
}
