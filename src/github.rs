//! Swarmio's GitHub repository metadata for the top-bar star link and the
//! contributor avatars in Settings.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Repository page opened by the star button.
pub const REPOSITORY_URL: &str = "https://github.com/Its-Satyajit/swarmio";
/// Public GitHub API endpoint for repository metadata.
pub const REPOSITORY_API_URL: &str = "https://api.github.com/repos/Its-Satyajit/swarmio";
/// Public GitHub API endpoint for repository contributors.
pub const CONTRIBUTORS_API_URL: &str =
    "https://api.github.com/repos/Its-Satyajit/swarmio/contributors?per_page=100";

/// GitHub metadata responses are reused for a day; a stale cache is also the
/// fallback when the API is offline or rate-limited.
const API_CACHE_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Avatar images change rarely, so keep successful downloads for a week.
const AVATAR_CACHE_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contributor {
    pub id: u64,
    pub login: String,
    pub avatar_url: String,
    pub profile_url: String,
    pub contributions: u64,
    pub avatar_path: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitHubMetadata {
    pub stars: Option<u64>,
    pub contributors: Vec<Contributor>,
}

fn user_agent() -> String {
    format!("swarmio/{}", env!("CARGO_PKG_VERSION"))
}

/// Parse `stargazers_count` from a GitHub repository API response.
pub fn parse_stargazers_count(body: &str) -> Result<u64, String> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| format!("invalid GitHub repository response: {e}"))?;
    value
        .get("stargazers_count")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "GitHub repository response has no stargazers_count".to_string())
}

/// Parse the contributors list, keeping GitHub's order.
pub fn parse_contributors(body: &str) -> Result<Vec<Contributor>, String> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| format!("invalid GitHub contributors response: {e}"))?;
    let entries = value
        .as_array()
        .ok_or_else(|| "GitHub contributors response is not a list".to_string())?;
    let mut contributors = Vec::new();
    for entry in entries {
        let Some(id) = entry.get("id").and_then(serde_json::Value::as_u64) else {
            continue;
        };
        let Some(login) = entry.get("login").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(avatar_url) = entry.get("avatar_url").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let profile_url = entry
            .get("html_url")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(REPOSITORY_URL)
            .to_string();
        let contributions = entry
            .get("contributions")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        contributors.push(Contributor {
            id,
            login: login.to_string(),
            avatar_url: avatar_url.to_string(),
            profile_url,
            contributions,
            avatar_path: None,
        });
    }
    Ok(contributors)
}

/// Format a star count with thousands separators for the top-bar pill.
pub fn format_star_count(count: u64) -> String {
    if count < 1_000 {
        return count.to_string();
    }
    let (value, suffix) = if count < 1_000_000 {
        (count as f64 / 1_000.0, "k")
    } else {
        (count as f64 / 1_000_000.0, "m")
    };
    let formatted = format!("{value:.1}");
    let formatted = formatted.strip_suffix(".0").unwrap_or(&formatted);
    format!("{formatted}{suffix}")
}

fn file_age(path: &Path) -> Option<Duration> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    SystemTime::now().duration_since(modified).ok()
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("GitHub request failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("GitHub request returned {}", response.status()));
    }
    response
        .text()
        .await
        .map_err(|e| format!("GitHub response failed: {e}"))
}

async fn cached_api_response(
    client: &reqwest::Client,
    cache_dir: &Path,
    key: &str,
    url: &str,
) -> Option<String> {
    let path = cache_dir.join(format!("{key}.json"));
    let cached = std::fs::read_to_string(&path).ok();
    if cached.is_some() && file_age(&path).is_some_and(|age| age < API_CACHE_MAX_AGE) {
        return cached;
    }
    match fetch_text(client, url).await {
        Ok(body) => {
            if std::fs::create_dir_all(cache_dir).is_ok() {
                let tmp = cache_dir.join(format!("{key}.json.tmp"));
                if std::fs::write(&tmp, &body).is_ok() {
                    let _ = std::fs::rename(&tmp, &path);
                }
            }
            Some(body)
        }
        Err(_) => cached,
    }
}

fn avatar_extension(content_type: Option<&str>) -> &'static str {
    match content_type
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        value if value.contains("image/png") => "png",
        value if value.contains("image/webp") => "webp",
        value if value.contains("image/gif") => "gif",
        _ => "jpg",
    }
}

fn existing_avatar(cache_dir: &Path, id: u64) -> Option<PathBuf> {
    let dir = cache_dir.join("avatars");
    ["jpg", "png", "webp", "gif"]
        .into_iter()
        .map(|ext| dir.join(format!("{id}.{ext}")))
        .find(|path| path.is_file())
}

async fn cached_avatar(
    client: &reqwest::Client,
    cache_dir: &Path,
    contributor: &Contributor,
) -> Option<PathBuf> {
    let existing = existing_avatar(cache_dir, contributor.id);
    if let Some(path) = &existing
        && file_age(path).is_some_and(|age| age < AVATAR_CACHE_MAX_AGE)
    {
        return Some(path.clone());
    }
    let downloaded = async {
        let response = client.get(&contributor.avatar_url).send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let bytes = response.bytes().await.ok()?;
        let dir = cache_dir.join("avatars");
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join(format!(
            "{}.{}",
            contributor.id,
            avatar_extension(content_type.as_deref())
        ));
        let tmp = dir.join(format!("{}.{}.tmp", contributor.id, std::process::id()));
        std::fs::write(&tmp, &bytes).ok()?;
        std::fs::rename(&tmp, &path).ok()?;
        Some(path)
    }
    .await;
    downloaded.or(existing)
}

/// Fetch stars and contributors, using the on-disk cache first and falling
/// back to stale cache entries when GitHub is unavailable.
pub fn fetch_metadata(cache_dir: &Path) -> GitHubMetadata {
    let Ok(client) = reqwest::Client::builder()
        .user_agent(user_agent())
        .timeout(Duration::from_secs(10))
        .build()
    else {
        return GitHubMetadata::default();
    };
    let Ok(runtime) = tokio::runtime::Runtime::new() else {
        return GitHubMetadata::default();
    };
    runtime.block_on(async move {
        let repo_body =
            cached_api_response(&client, cache_dir, "repository", REPOSITORY_API_URL).await;
        let stars = repo_body
            .as_deref()
            .and_then(|body| parse_stargazers_count(body).ok());
        let contributors_body =
            cached_api_response(&client, cache_dir, "contributors", CONTRIBUTORS_API_URL).await;
        let mut contributors = contributors_body
            .as_deref()
            .and_then(|body| parse_contributors(body).ok())
            .unwrap_or_default();
        for contributor in &mut contributors {
            contributor.avatar_path = cached_avatar(&client, cache_dir, contributor).await;
        }
        GitHubMetadata {
            stars,
            contributors,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_star_count_and_formats_separators() {
        assert_eq!(
            parse_stargazers_count(r#"{"stargazers_count":1234}"#).unwrap(),
            1234
        );
        assert_eq!(format_star_count(0), "0");
        assert_eq!(format_star_count(999), "999");
        assert_eq!(format_star_count(1000), "1k");
        assert_eq!(format_star_count(29_300), "29.3k");
        assert_eq!(format_star_count(1_234_567), "1.2m");
    }

    #[test]
    fn rejects_invalid_repository_payloads() {
        assert!(parse_stargazers_count("not json").is_err());
        assert!(parse_stargazers_count(r#"{"name":"swarmio"}"#).is_err());
        assert!(parse_stargazers_count(r#"{"stargazers_count":-1}"#).is_err());
    }

    #[test]
    fn parses_contributors_and_skips_incomplete_rows() {
        let rows = parse_contributors(
            r#"[
                {"id":1,"login":"alice","avatar_url":"https://example.test/a","html_url":"https://github.com/alice","contributions":12},
                {"login":"missing-id"},
                {"id":2,"login":"bob","avatar_url":"https://example.test/b","contributions":1}
            ]"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].login, "alice");
        assert_eq!(rows[0].contributions, 12);
        assert_eq!(rows[1].login, "bob");
        assert!(parse_contributors(r#"{"message":"rate limited"}"#).is_err());
    }
}
