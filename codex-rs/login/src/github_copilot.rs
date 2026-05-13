use std::path::Path;
use std::time::Duration;

use reqwest::StatusCode;
use serde::Deserialize;
use serde::Serialize;

use crate::auth::GitHubCopilotAuthRecord;
use crate::auth::save_auth;
use crate::default_client::build_reqwest_client;
use codex_config::types::AuthCredentialsStoreMode;

const GITHUB_COPILOT_CLIENT_ID: &str = "Ov23li8tweQw6odWQebz";
const GITHUB_COPILOT_SCOPE: &str = "read:user";
const OAUTH_POLLING_SAFETY_MARGIN: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubCopilotLoginOptions {
    pub enterprise_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    verification_uri: String,
    user_code: String,
    device_code: String,
    interval: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct AccessTokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    interval: Option<u64>,
}

#[derive(Debug, Serialize)]
struct DeviceCodeRequest<'a> {
    client_id: &'a str,
    scope: &'a str,
}

#[derive(Debug, Serialize)]
struct AccessTokenRequest<'a> {
    client_id: &'a str,
    device_code: &'a str,
    grant_type: &'a str,
}

pub fn normalize_enterprise_domain(value: &str) -> std::io::Result<String> {
    let trimmed = value.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "GitHub Enterprise URL or domain is required",
        ));
    }

    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let url = url::Url::parse(&with_scheme).map_err(|err| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("invalid GitHub Enterprise URL or domain: {err}"),
        )
    })?;
    let Some(host) = url.host_str() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "GitHub Enterprise URL must include a host",
        ));
    };
    Ok(host.to_string())
}

pub fn copilot_api_base_url(enterprise_url: Option<&str>) -> String {
    match enterprise_url {
        Some(domain) if !domain.trim().is_empty() => {
            format!(
                "https://copilot-api.{}",
                domain.trim().trim_end_matches('/')
            )
        }
        _ => "https://api.githubcopilot.com".to_string(),
    }
}

fn github_auth_domain(enterprise_url: Option<&str>) -> std::io::Result<String> {
    match enterprise_url {
        Some(value) => normalize_enterprise_domain(value),
        None => Ok("github.com".to_string()),
    }
}

async fn request_device_code(
    client: &reqwest::Client,
    domain: &str,
) -> std::io::Result<DeviceCodeResponse> {
    let url = format!("https://{domain}/login/device/code");
    let response = client
        .post(url)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .json(&DeviceCodeRequest {
            client_id: GITHUB_COPILOT_CLIENT_ID,
            scope: GITHUB_COPILOT_SCOPE,
        })
        .send()
        .await
        .map_err(std::io::Error::other)?;

    if !response.status().is_success() {
        return Err(std::io::Error::other(format!(
            "GitHub device authorization failed with status {}",
            response.status()
        )));
    }

    response.json().await.map_err(std::io::Error::other)
}

async fn poll_for_access_token(
    client: &reqwest::Client,
    domain: &str,
    device: &DeviceCodeResponse,
) -> std::io::Result<String> {
    let url = format!("https://{domain}/login/oauth/access_token");
    let mut interval = Duration::from_secs(device.interval.unwrap_or(5));
    loop {
        let response = client
            .post(&url)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .json(&AccessTokenRequest {
                client_id: GITHUB_COPILOT_CLIENT_ID,
                device_code: &device.device_code,
                grant_type: "urn:ietf:params:oauth:grant-type:device_code",
            })
            .send()
            .await
            .map_err(std::io::Error::other)?;

        if response.status() == StatusCode::OK {
            let data: AccessTokenResponse = response.json().await.map_err(std::io::Error::other)?;
            if let Some(token) = data.access_token {
                return Ok(token);
            }
            match data.error.as_deref() {
                Some("authorization_pending") => {}
                Some("slow_down") => {
                    interval = data
                        .interval
                        .map(Duration::from_secs)
                        .unwrap_or_else(|| interval + Duration::from_secs(5));
                }
                Some(error) => {
                    return Err(std::io::Error::other(format!(
                        "GitHub Copilot authorization failed: {error}"
                    )));
                }
                None => {}
            }
        } else {
            return Err(std::io::Error::other(format!(
                "GitHub Copilot token polling failed with status {}",
                response.status()
            )));
        }

        tokio::time::sleep(interval + OAUTH_POLLING_SAFETY_MARGIN).await;
    }
}

pub async fn login_with_github_copilot(
    codex_home: &Path,
    options: GitHubCopilotLoginOptions,
    auth_credentials_store_mode: AuthCredentialsStoreMode,
) -> std::io::Result<()> {
    let enterprise_domain = options
        .enterprise_url
        .as_deref()
        .map(normalize_enterprise_domain)
        .transpose()?;
    let domain = github_auth_domain(enterprise_domain.as_deref())?;
    let client = build_reqwest_client();
    let device = request_device_code(&client, &domain).await?;

    eprintln!(
        "\nSign in to GitHub Copilot:\n\n1. Open {}\n2. Enter code {}\n",
        device.verification_uri, device.user_code
    );

    let access_token = poll_for_access_token(&client, &domain, &device).await?;
    let auth_dot_json = crate::auth::AuthDotJson {
        auth_mode: None,
        openai_api_key: None,
        tokens: None,
        last_refresh: None,
        agent_identity: None,
        github_copilot: Some(GitHubCopilotAuthRecord {
            access_token,
            enterprise_url: enterprise_domain,
        }),
    };
    save_auth(codex_home, &auth_dot_json, auth_credentials_store_mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_enterprise_domains() {
        assert_eq!(
            normalize_enterprise_domain("https://ghe.example.com/").unwrap(),
            "ghe.example.com"
        );
        assert_eq!(
            normalize_enterprise_domain("ghe.example.com").unwrap(),
            "ghe.example.com"
        );
    }

    #[test]
    fn derives_copilot_api_base_url() {
        assert_eq!(copilot_api_base_url(None), "https://api.githubcopilot.com");
        assert_eq!(
            copilot_api_base_url(Some("ghe.example.com")),
            "https://copilot-api.ghe.example.com"
        );
    }
}
