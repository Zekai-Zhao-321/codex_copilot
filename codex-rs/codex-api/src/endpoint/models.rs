use crate::auth::SharedAuthProvider;
use crate::endpoint::session::EndpointSession;
use crate::error::ApiError;
use crate::provider::Provider;
use codex_client::HttpTransport;
use codex_client::RequestTelemetry;
use codex_protocol::config_types::ReasoningSummary;
use codex_protocol::openai_models::ConfigShellToolType;
use codex_protocol::openai_models::InputModality;
use codex_protocol::openai_models::ModelInfo;
use codex_protocol::openai_models::ModelVisibility;
use codex_protocol::openai_models::ModelsResponse;
use codex_protocol::openai_models::ReasoningEffort;
use codex_protocol::openai_models::ReasoningEffortPreset;
use codex_protocol::openai_models::TruncationPolicyConfig;
use codex_protocol::openai_models::WebSearchToolType;
use http::HeaderMap;
use http::Method;
use http::header::ETAG;
use serde::Deserialize;
use std::sync::Arc;

pub struct ModelsClient<T: HttpTransport> {
    session: EndpointSession<T>,
}

impl<T: HttpTransport> ModelsClient<T> {
    pub fn new(transport: T, provider: Provider, auth: SharedAuthProvider) -> Self {
        Self {
            session: EndpointSession::new(transport, provider, auth),
        }
    }

    pub fn with_telemetry(self, request: Option<Arc<dyn RequestTelemetry>>) -> Self {
        Self {
            session: self.session.with_request_telemetry(request),
        }
    }

    fn path() -> &'static str {
        "models"
    }

    fn append_client_version_query(req: &mut codex_client::Request, client_version: &str) {
        let separator = if req.url.contains('?') { '&' } else { '?' };
        req.url = format!("{}{}client_version={client_version}", req.url, separator);
    }

    pub async fn list_models(
        &self,
        client_version: &str,
        extra_headers: HeaderMap,
    ) -> Result<(Vec<ModelInfo>, Option<String>), ApiError> {
        let resp = self
            .session
            .execute_with(
                Method::GET,
                Self::path(),
                extra_headers,
                /*body*/ None,
                |req| {
                    Self::append_client_version_query(req, client_version);
                },
            )
            .await?;

        let header_etag = resp
            .headers
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .map(ToString::to_string);

        let ModelsResponse { models } = decode_models_response(&resp.body)?;

        Ok((models, header_etag))
    }
}

fn decode_models_response(body: &[u8]) -> Result<ModelsResponse, ApiError> {
    match serde_json::from_slice::<ModelsResponse>(body) {
        Ok(response) => Ok(response),
        Err(codex_error) => serde_json::from_slice::<CopilotModelsResponse>(body)
            .map(ModelsResponse::from)
            .map_err(|copilot_error| {
                ApiError::Stream(format!(
                    "failed to decode models response: {codex_error}; failed to decode GitHub Copilot models response: {copilot_error}; body: {}",
                    String::from_utf8_lossy(body)
                ))
            }),
    }
}

#[derive(Debug, Deserialize)]
struct CopilotModelsResponse {
    data: Vec<CopilotModel>,
}

#[derive(Debug, Deserialize)]
struct CopilotModel {
    id: String,
    name: String,
    version: String,
    model_picker_enabled: bool,
    policy: Option<CopilotModelPolicy>,
    capabilities: CopilotModelCapabilities,
}

#[derive(Debug, Deserialize)]
struct CopilotModelPolicy {
    state: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CopilotModelCapabilities {
    limits: CopilotModelLimits,
    supports: CopilotModelSupports,
}

#[derive(Debug, Deserialize)]
struct CopilotModelLimits {
    max_context_window_tokens: i64,
    #[serde(rename = "max_output_tokens")]
    _max_output_tokens: i64,
    max_prompt_tokens: i64,
    vision: Option<CopilotVisionLimits>,
}

#[derive(Debug, Deserialize)]
struct CopilotVisionLimits {
    supported_media_types: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CopilotModelSupports {
    reasoning_effort: Option<Vec<String>>,
    tool_calls: bool,
    vision: Option<bool>,
}

impl From<CopilotModelsResponse> for ModelsResponse {
    fn from(response: CopilotModelsResponse) -> Self {
        let models = response
            .data
            .into_iter()
            .filter(|model| {
                model.model_picker_enabled
                    && model
                        .policy
                        .as_ref()
                        .and_then(|policy| policy.state.as_deref())
                        != Some("disabled")
            })
            .map(ModelInfo::from)
            .collect();
        Self { models }
    }
}

impl From<CopilotModel> for ModelInfo {
    fn from(model: CopilotModel) -> Self {
        let supports_vision = model.capabilities.supports.vision.unwrap_or(false)
            || model
                .capabilities
                .limits
                .vision
                .as_ref()
                .is_some_and(|vision| {
                    vision
                        .supported_media_types
                        .iter()
                        .any(|media_type| media_type.starts_with("image/"))
                });
        let supported_reasoning_levels = model
            .capabilities
            .supports
            .reasoning_effort
            .unwrap_or_default()
            .into_iter()
            .filter_map(|effort| {
                effort
                    .parse::<ReasoningEffort>()
                    .ok()
                    .map(|effort| ReasoningEffortPreset {
                        effort,
                        description: effort.to_string(),
                    })
            })
            .collect::<Vec<_>>();
        let default_reasoning_level = supported_reasoning_levels
            .iter()
            .find(|preset| preset.effort == ReasoningEffort::Medium)
            .or_else(|| supported_reasoning_levels.first())
            .map(|preset| preset.effort);
        let release_date = model
            .version
            .strip_prefix(&format!("{}-", model.id))
            .unwrap_or(&model.version);

        Self {
            slug: model.id,
            display_name: model.name.clone(),
            description: Some(format!("GitHub Copilot model ({release_date})")),
            default_reasoning_level,
            supported_reasoning_levels,
            shell_type: ConfigShellToolType::ShellCommand,
            visibility: ModelVisibility::List,
            supported_in_api: true,
            priority: 0,
            additional_speed_tiers: Vec::new(),
            service_tiers: Vec::new(),
            availability_nux: None,
            upgrade: None,
            base_instructions: String::new(),
            model_messages: None,
            supports_reasoning_summaries: false,
            default_reasoning_summary: ReasoningSummary::default(),
            support_verbosity: false,
            default_verbosity: None,
            apply_patch_tool_type: None,
            web_search_tool_type: WebSearchToolType::default(),
            truncation_policy: TruncationPolicyConfig::tokens(
                model.capabilities.limits.max_prompt_tokens,
            ),
            supports_parallel_tool_calls: model.capabilities.supports.tool_calls,
            supports_image_detail_original: supports_vision,
            context_window: Some(model.capabilities.limits.max_context_window_tokens),
            max_context_window: Some(model.capabilities.limits.max_context_window_tokens),
            auto_compact_token_limit: None,
            effective_context_window_percent: 95,
            experimental_supported_tools: Vec::new(),
            input_modalities: if supports_vision {
                vec![InputModality::Text, InputModality::Image]
            } else {
                vec![InputModality::Text]
            },
            used_fallback_model_metadata: false,
            supports_search_tool: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::AuthProvider;
    use crate::provider::RetryConfig;
    use async_trait::async_trait;
    use codex_client::Request;
    use codex_client::Response;
    use codex_client::StreamResponse;
    use codex_client::TransportError;
    use http::HeaderMap;
    use http::StatusCode;
    use pretty_assertions::assert_eq;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::time::Duration;

    #[derive(Clone)]
    struct CapturingTransport {
        last_request: Arc<Mutex<Option<Request>>>,
        body: Arc<ModelsResponse>,
        etag: Option<String>,
    }

    impl Default for CapturingTransport {
        fn default() -> Self {
            Self {
                last_request: Arc::new(Mutex::new(None)),
                body: Arc::new(ModelsResponse { models: Vec::new() }),
                etag: None,
            }
        }
    }

    #[async_trait]
    impl HttpTransport for CapturingTransport {
        async fn execute(&self, req: Request) -> Result<Response, TransportError> {
            *self.last_request.lock().unwrap() = Some(req);
            let body = serde_json::to_vec(&*self.body).unwrap();
            let mut headers = HeaderMap::new();
            if let Some(etag) = &self.etag {
                headers.insert(ETAG, etag.parse().unwrap());
            }
            Ok(Response {
                status: StatusCode::OK,
                headers,
                body: body.into(),
            })
        }

        async fn stream(&self, _req: Request) -> Result<StreamResponse, TransportError> {
            Err(TransportError::Build("stream should not run".to_string()))
        }
    }

    #[derive(Clone, Default)]
    struct DummyAuth;

    impl AuthProvider for DummyAuth {
        fn add_auth_headers(&self, _headers: &mut HeaderMap) {}
    }

    fn provider(base_url: &str) -> Provider {
        Provider {
            name: "test".to_string(),
            base_url: base_url.to_string(),
            query_params: None,
            headers: HeaderMap::new(),
            retry: RetryConfig {
                max_attempts: 1,
                base_delay: Duration::from_millis(1),
                retry_429: false,
                retry_5xx: true,
                retry_transport: true,
            },
            stream_idle_timeout: Duration::from_secs(1),
        }
    }

    #[tokio::test]
    async fn appends_client_version_query() {
        let response = ModelsResponse { models: Vec::new() };

        let transport = CapturingTransport {
            last_request: Arc::new(Mutex::new(None)),
            body: Arc::new(response),
            etag: None,
        };

        let client = ModelsClient::new(
            transport.clone(),
            provider("https://example.com/api/codex"),
            Arc::new(DummyAuth),
        );

        let (models, _) = client
            .list_models("0.99.0", HeaderMap::new())
            .await
            .expect("request should succeed");

        assert_eq!(models.len(), 0);

        let url = transport
            .last_request
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .url
            .clone();
        assert_eq!(
            url,
            "https://example.com/api/codex/models?client_version=0.99.0"
        );
    }

    #[tokio::test]
    async fn parses_models_response() {
        let response = ModelsResponse {
            models: vec![
                serde_json::from_value(json!({
                    "slug": "gpt-test",
                    "display_name": "gpt-test",
                    "description": "desc",
                    "default_reasoning_level": "medium",
                    "supported_reasoning_levels": [{"effort": "low", "description": "low"}, {"effort": "medium", "description": "medium"}, {"effort": "high", "description": "high"}],
                    "shell_type": "shell_command",
                    "visibility": "list",
                    "minimal_client_version": [0, 99, 0],
                    "supported_in_api": true,
                    "priority": 1,
                    "upgrade": null,
                    "base_instructions": "base instructions",
                    "supports_reasoning_summaries": false,
                    "support_verbosity": false,
                    "default_verbosity": null,
                    "apply_patch_tool_type": null,
                    "truncation_policy": {"mode": "bytes", "limit": 10_000},
                    "supports_parallel_tool_calls": false,
                    "supports_image_detail_original": false,
                    "context_window": 272_000,
                    "experimental_supported_tools": [],
                }))
                .unwrap(),
            ],
        };

        let transport = CapturingTransport {
            last_request: Arc::new(Mutex::new(None)),
            body: Arc::new(response),
            etag: None,
        };

        let client = ModelsClient::new(
            transport,
            provider("https://example.com/api/codex"),
            Arc::new(DummyAuth),
        );

        let (models, _) = client
            .list_models("0.99.0", HeaderMap::new())
            .await
            .expect("request should succeed");

        assert_eq!(models.len(), 1);
        assert_eq!(models[0].slug, "gpt-test");
        assert_eq!(models[0].supported_in_api, true);
        assert_eq!(models[0].priority, 1);
    }

    #[tokio::test]
    async fn list_models_includes_etag() {
        let response = ModelsResponse { models: Vec::new() };

        let transport = CapturingTransport {
            last_request: Arc::new(Mutex::new(None)),
            body: Arc::new(response),
            etag: Some("\"abc\"".to_string()),
        };

        let client = ModelsClient::new(
            transport,
            provider("https://example.com/api/codex"),
            Arc::new(DummyAuth),
        );

        let (models, etag) = client
            .list_models("0.1.0", HeaderMap::new())
            .await
            .expect("request should succeed");

        assert_eq!(models.len(), 0);
        assert_eq!(etag, Some("\"abc\"".to_string()));
    }

    #[test]
    fn parses_github_copilot_models_response() {
        let body = serde_json::to_vec(&json!({
            "data": [
                {
                    "id": "gpt-5.1-copilot",
                    "name": "GPT 5.1 Copilot",
                    "version": "gpt-5.1-copilot-2026-01-16",
                    "model_picker_enabled": true,
                    "policy": {"state": "enabled"},
                    "capabilities": {
                        "limits": {
                            "max_context_window_tokens": 200000,
                            "max_output_tokens": 16000,
                            "max_prompt_tokens": 180000,
                            "vision": {"supported_media_types": ["image/png"]}
                        },
                        "supports": {
                            "reasoning_effort": ["low", "medium", "high"],
                            "tool_calls": true,
                            "vision": true
                        }
                    }
                },
                {
                    "id": "hidden-model",
                    "name": "Hidden",
                    "version": "hidden-2026-01-16",
                    "model_picker_enabled": false,
                    "policy": {"state": "enabled"},
                    "capabilities": {
                        "limits": {
                            "max_context_window_tokens": 1000,
                            "max_output_tokens": 1000,
                            "max_prompt_tokens": 1000
                        },
                        "supports": {
                            "reasoning_effort": [],
                            "tool_calls": false,
                            "vision": false
                        }
                    }
                },
                {
                    "id": "disabled-model",
                    "name": "Disabled",
                    "version": "disabled-2026-01-16",
                    "model_picker_enabled": true,
                    "policy": {"state": "disabled"},
                    "capabilities": {
                        "limits": {
                            "max_context_window_tokens": 1000,
                            "max_output_tokens": 1000,
                            "max_prompt_tokens": 1000
                        },
                        "supports": {
                            "reasoning_effort": [],
                            "tool_calls": false,
                            "vision": false
                        }
                    }
                }
            ]
        }))
        .unwrap();

        let response = decode_models_response(&body).expect("copilot response should parse");

        assert_eq!(response.models.len(), 1);
        let model = &response.models[0];
        assert_eq!(model.slug, "gpt-5.1-copilot");
        assert_eq!(model.default_reasoning_level, Some(ReasoningEffort::Medium));
        assert_eq!(model.context_window, Some(200000));
        assert_eq!(model.truncation_policy.limit, 180000);
        assert_eq!(
            model.input_modalities,
            vec![InputModality::Text, InputModality::Image]
        );
        assert!(model.supports_parallel_tool_calls);
    }
}
