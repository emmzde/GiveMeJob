use std::{future::Future, pin::Pin, time::SystemTime};

use reqwest::{header::RETRY_AFTER, Client, Response, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};

use super::contracts::{EmmyProvider, LlmError};

const GROQ_ENDPOINT: &str = "https://api.groq.com/openai/v1/chat/completions";
const GEMINI_ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/models";
const OPENROUTER_ENDPOINT: &str = "https://openrouter.ai/api/v1/chat/completions";
const CEREBRAS_ENDPOINT: &str = "https://api.cerebras.ai/v1/chat/completions";
const ANTHROPIC_ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_VERSION: &str = "2026-10-21";
const MAX_PROVIDER_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_MODEL_LIST_BYTES: usize = 4 * 1024 * 1024;
const MAX_LISTED_MODELS: usize = 500;

#[cfg(test)]
#[path = "provider_loopback.rs"]
mod loopback;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelMessageRole {
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelMessage {
    pub(crate) role: ModelMessageRole,
    pub(crate) content: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ProviderRequest {
    pub(crate) provider: EmmyProvider,
    pub(crate) model: String,
    pub(crate) custom_base_url: Option<String>,
    pub(crate) system_prompt: String,
    pub(crate) messages: Vec<ModelMessage>,
    pub(crate) response_schema: Value,
    pub(crate) native_tools: bool,
    pub(crate) native_tool_required: bool,
    /// Output token ceiling for this request.
    pub(crate) max_tokens: u32,
    /// Ask providers that support it to enforce `response_schema` natively.
    pub(crate) enforce_schema: bool,
    /// Reasoning effort for providers that support it (Anthropic): "low" | "medium" | "high".
    pub(crate) effort: Option<&'static str>,
}

pub(crate) type ProviderFuture<'a> =
    Pin<Box<dyn Future<Output = Result<String, LlmError>> + Send + 'a>>;

pub(crate) trait ProviderTransport: Send + Sync {
    fn complete<'a>(&'a self, request: &'a ProviderRequest, api_key: &'a str)
        -> ProviderFuture<'a>;
}

#[derive(Clone)]
pub(crate) struct HttpProviderTransport {
    client: Client,
}

impl HttpProviderTransport {
    pub(crate) fn new() -> Result<Self, LlmError> {
        Self::build(Client::builder())
    }

    fn build(builder: reqwest::ClientBuilder) -> Result<Self, LlmError> {
        // Never replay a résumé, message or provider headers at a redirected URL.
        let client = builder
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("GiveMeJob!/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| LlmError::Unavailable)?;
        Ok(Self { client })
    }

    async fn openai_compatible(
        &self,
        request: &ProviderRequest,
        api_key: &str,
    ) -> Result<String, LlmError> {
        let endpoint = match request.custom_base_url.as_deref() {
            Some(base_url) => custom_chat_endpoint(base_url)?,
            None => reqwest::Url::parse(openai_endpoint(request.provider)?)
                .map_err(|_| LlmError::Unavailable)?,
        };
        let body = openai_body(request)?;

        let mut builder = self.client.post(endpoint).json(&body);
        if !api_key.is_empty() {
            builder = builder.bearer_auth(api_key);
        }
        if request.provider == EmmyProvider::Openrouter {
            builder = builder
                .header("HTTP-Referer", "https://github.com/emmzde/GiveMeJob")
                .header("X-Title", "GiveMeJob!");
        }
        let response = builder.send().await.map_err(map_reqwest_error)?;
        let response = checked_response(response).await?;
        parse_openai_response(&response)
    }

    async fn anthropic(
        &self,
        request: &ProviderRequest,
        api_key: &str,
    ) -> Result<String, LlmError> {
        let body = anthropic_body(request)?;
        let response = self
            .client
            .post(ANTHROPIC_ENDPOINT)
            .header("x-api-key", secret_header(api_key)?)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .json(&body)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let response = checked_response(response).await?;
        parse_anthropic_response(&response)
    }

    async fn gemini(&self, request: &ProviderRequest, api_key: &str) -> Result<String, LlmError> {
        let endpoint = format!("{GEMINI_ENDPOINT}/{}:generateContent", request.model);
        let body = gemini_body(request);
        let response = self
            .client
            .post(endpoint)
            .header("x-goog-api-key", secret_header(api_key)?)
            .json(&body)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let response = checked_response(response).await?;
        parse_gemini_response(&response)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenAiOutputMode {
    PromptSchema,
    JsonObject,
    StrictJsonSchema,
}

fn openai_output_mode(provider: EmmyProvider, model: &str) -> Result<OpenAiOutputMode, LlmError> {
    match provider {
        EmmyProvider::Groq if matches!(model, "openai/gpt-oss-20b" | "openai/gpt-oss-120b") => {
            Ok(OpenAiOutputMode::StrictJsonSchema)
        }
        EmmyProvider::Groq => Ok(OpenAiOutputMode::JsonObject),
        EmmyProvider::Openrouter => Ok(OpenAiOutputMode::PromptSchema),
        EmmyProvider::Cerebras => Ok(OpenAiOutputMode::StrictJsonSchema),
        EmmyProvider::Gemini | EmmyProvider::Anthropic => Err(LlmError::Unavailable),
        EmmyProvider::Custom => Ok(OpenAiOutputMode::PromptSchema),
    }
}

fn openai_body(request: &ProviderRequest) -> Result<Value, LlmError> {
    let output_mode = openai_output_mode(request.provider, &request.model)?;
    let system_prompt = if matches!(
        output_mode,
        OpenAiOutputMode::PromptSchema | OpenAiOutputMode::JsonObject
    ) {
        let schema =
            serde_json::to_string(&request.response_schema).map_err(|_| LlmError::Schema)?;
        format!(
            "{}\n\nReturn one JSON object matching this exact JSON Schema:\n{schema}",
            request.system_prompt
        )
    } else {
        request.system_prompt.clone()
    };
    let mut messages = vec![json!({
        "role": "system",
        "content": system_prompt,
    })];
    messages.extend(request.messages.iter().map(|message| {
        json!({
            "role": match message.role {
                ModelMessageRole::User => "user",
                ModelMessageRole::Assistant => "assistant",
                ModelMessageRole::Tool => "user",
            },
            "content": message.content,
        })
    }));
    let response_format = if request.native_tool_required {
        None
    } else {
        match output_mode {
            OpenAiOutputMode::PromptSchema => None,
            OpenAiOutputMode::JsonObject => Some(json!({ "type": "json_object" })),
            OpenAiOutputMode::StrictJsonSchema => Some(json!({
                "type": "json_schema",
                "json_schema": {
                    "name": "emmy_model_output",
                    "strict": true,
                    "schema": request.response_schema,
                }
            })),
        }
    };
    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "temperature": 0.2,
        "stream": false,
    });
    if matches!(
        request.provider,
        EmmyProvider::Openrouter | EmmyProvider::Custom
    ) {
        body["max_tokens"] = json!(request.max_tokens);
    } else {
        body["max_completion_tokens"] = json!(request.max_tokens);
    }
    if let Some(response_format) = response_format {
        body["response_format"] = response_format;
    }
    // Apply the same provider restriction to the explicit OpenRouter preset;
    // a custom proxy is a separate service and controls its own policies.
    let openrouter = request.provider == EmmyProvider::Openrouter
        || (request.provider == EmmyProvider::Custom
            && request
                .custom_base_url
                .as_deref()
                .and_then(|base| super::contracts::custom_endpoint(base).ok())
                .is_some_and(|url| url.host_str() == Some("openrouter.ai")));
    if openrouter {
        body["provider"] = json!({ "data_collection": "deny" });
    }
    if request.provider == EmmyProvider::Openrouter {
        body["reasoning"] = json!({ "enabled": false, "exclude": true });
        if request.native_tools {
            body["tools"] = native_openai_tools(&request.response_schema)?;
            body["tool_choice"] = json!(if request.native_tool_required {
                "required"
            } else {
                "auto"
            });
        }
        if output_mode != OpenAiOutputMode::PromptSchema || request.native_tools {
            body["provider"]["require_parameters"] = json!(true);
        }
    }
    Ok(body)
}

fn native_openai_tools(response_schema: &Value) -> Result<Value, LlmError> {
    let definitions = response_schema
        .get("$defs")
        .and_then(Value::as_object)
        .ok_or(LlmError::Schema)?;
    let parameters = |name: &str| {
        let mut schema = definitions.get(name).cloned().ok_or(LlmError::Schema)?;
        inline_local_references(&mut schema, definitions, 0)?;
        Ok::<Value, LlmError>(schema)
    };
    Ok(json!([
        {
            "type": "function",
            "function": {
                "name": "search_jobs",
                "description": "Search the local read-only vacancy catalog.",
                "parameters": parameters("SearchQuery")?
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_job",
                "description": "Load one local vacancy by its job ID.",
                "parameters": parameters("JobToolArgs")?
            }
        },
        {
            "type": "function",
            "function": {
                "name": "compare_jobs",
                "description": "Compare two to four local vacancies.",
                "parameters": parameters("CompareJobsArgs")?
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_match_breakdown",
                "description": "Load the deterministic local match breakdown for one vacancy.",
                "parameters": parameters("JobToolArgs")?
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_shortlist",
                "description": "Create a shortlist change preview that still requires UI confirmation.",
                "parameters": parameters("SetShortlistArgs")?
            }
        }
    ]))
}

fn inline_local_references(
    value: &mut Value,
    definitions: &serde_json::Map<String, Value>,
    depth: usize,
) -> Result<(), LlmError> {
    if depth > 32 {
        return Err(LlmError::Schema);
    }
    match value {
        Value::Array(items) => {
            for item in items {
                inline_local_references(item, definitions, depth + 1)?;
            }
        }
        Value::Object(object) => {
            if let Some(name) = object
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|reference| reference.strip_prefix("#/$defs/"))
            {
                *value = definitions.get(name).cloned().ok_or(LlmError::Schema)?;
                inline_local_references(value, definitions, depth + 1)?;
                return Ok(());
            }
            for child in object.values_mut() {
                inline_local_references(child, definitions, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_openai_response(response: &[u8]) -> Result<String, LlmError> {
    let choice = serde_json::from_slice::<OpenAiEnvelope>(response)
        .map_err(|_| LlmError::Schema)?
        .choices
        .into_iter()
        .next()
        .ok_or(LlmError::Schema)?;
    // A provider can return HTTP 200 with a partial message or a tool
    // invocation it explicitly did not finish. Never execute or show it.
    match choice.finish_reason.as_deref() {
        Some("length" | "max_tokens" | "error") => return Err(LlmError::Schema),
        Some("content_filter" | "safety") => return Err(LlmError::Unavailable),
        _ => {}
    }
    let message = choice.message;
    if message
        .refusal
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        return Err(LlmError::Unavailable);
    }
    match message.tool_calls.as_slice() {
        [] => message
            .content
            .filter(|content| !content.trim().is_empty())
            .ok_or(LlmError::Schema),
        [tool_call] => {
            let args = serde_json::from_str::<Value>(&tool_call.function.arguments)
                .map_err(|_| LlmError::Schema)?;
            serde_json::to_string(&json!({
                "type": "tool_call",
                "payload": {
                    "name": tool_call.function.name,
                    "args": args
                }
            }))
            .map_err(|_| LlmError::Schema)
        }
        _ => Err(LlmError::Schema),
    }
}

fn parse_gemini_response(response: &[u8]) -> Result<String, LlmError> {
    let candidate = serde_json::from_slice::<GeminiEnvelope>(response)
        .map_err(|_| LlmError::Schema)?
        .candidates
        .into_iter()
        .next()
        .ok_or(LlmError::Schema)?;
    match candidate.finish_reason.as_deref() {
        None | Some("STOP") => {}
        Some("MAX_TOKENS") => return Err(LlmError::Schema),
        Some(_) => return Err(LlmError::Unavailable),
    }
    let answer: String = candidate
        .content
        .ok_or(LlmError::Schema)?
        .parts
        .into_iter()
        .filter(|part| !part.thought)
        .filter_map(|part| part.text)
        .collect();
    if answer.trim().is_empty() {
        return Err(LlmError::Schema);
    }
    Ok(answer)
}

fn gemini_body(request: &ProviderRequest) -> Value {
    let contents = request
        .messages
        .iter()
        .map(|message| {
            json!({
                "role": if message.role == ModelMessageRole::Assistant { "model" } else { "user" },
                "parts": [{ "text": message.content }]
            })
        })
        .collect::<Vec<_>>();
    json!({
        "systemInstruction": {
            "parts": [{ "text": request.system_prompt }]
        },
        "contents": contents,
        "generationConfig": {
            "maxOutputTokens": request.max_tokens,
            "responseMimeType": "application/json",
            "responseJsonSchema": request.response_schema,
        }
    })
}

fn openai_endpoint(provider: EmmyProvider) -> Result<&'static str, LlmError> {
    match provider {
        EmmyProvider::Groq => Ok(GROQ_ENDPOINT),
        EmmyProvider::Openrouter => Ok(OPENROUTER_ENDPOINT),
        EmmyProvider::Cerebras => Ok(CEREBRAS_ENDPOINT),
        EmmyProvider::Gemini | EmmyProvider::Anthropic | EmmyProvider::Custom => {
            Err(LlmError::Unavailable)
        }
    }
}

/// Anthropic Messages API body. Thinking is left at the model default (adaptive on
/// current models); sampling parameters are not sent because API version
/// 2026-10-21 rejects them. JSON comes from `output_config.format` when the
/// caller asks for enforcement, otherwise from the schema in the system prompt.
fn anthropic_body(request: &ProviderRequest) -> Result<Value, LlmError> {
    let schema = serde_json::to_string(&request.response_schema).map_err(|_| LlmError::Schema)?;
    let system = if request.enforce_schema {
        request.system_prompt.clone()
    } else {
        format!(
            "{}\n\nReturn only one JSON object matching this exact JSON Schema, with no surrounding text:\n{schema}",
            request.system_prompt
        )
    };
    // The API expects alternating roles starting with the user; merge neighbours.
    let mut messages: Vec<Value> = Vec::new();
    for message in &request.messages {
        let role = if message.role == ModelMessageRole::Assistant {
            "assistant"
        } else {
            "user"
        };
        match messages.last_mut() {
            Some(last) if last["role"] == role => {
                let merged = format!(
                    "{}\n\n{}",
                    last["content"].as_str().unwrap_or_default(),
                    message.content
                );
                last["content"] = json!(merged);
            }
            _ => messages.push(json!({ "role": role, "content": message.content })),
        }
    }
    if messages
        .first()
        .is_some_and(|first| first["role"] != "user")
    {
        messages.insert(0, json!({ "role": "user", "content": "Continue." }));
    }
    let mut output_config = serde_json::Map::new();
    if let Some(effort) = request.effort {
        output_config.insert("effort".to_owned(), json!(effort));
    }
    if request.enforce_schema {
        output_config.insert(
            "format".to_owned(),
            json!({ "type": "json_schema", "schema": request.response_schema }),
        );
    }
    let mut body = json!({
        "model": request.model,
        "max_tokens": request.max_tokens,
        "system": system,
        "messages": messages,
    });
    if !output_config.is_empty() {
        body["output_config"] = Value::Object(output_config);
    }
    Ok(body)
}

#[derive(Deserialize)]
struct AnthropicEnvelope {
    #[serde(default)]
    content: Vec<AnthropicBlock>,
    #[serde(default)]
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicBlock {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

fn parse_anthropic_response(response: &[u8]) -> Result<String, LlmError> {
    let envelope =
        serde_json::from_slice::<AnthropicEnvelope>(response).map_err(|_| LlmError::Schema)?;
    match envelope.stop_reason.as_deref() {
        // A refusal or a truncated answer is never shown as a result.
        Some("refusal") => return Err(LlmError::Unavailable),
        Some("max_tokens") => return Err(LlmError::Schema),
        _ => {}
    }
    let text = envelope
        .content
        .into_iter()
        .filter(|block| block.kind == "text")
        .filter_map(|block| block.text)
        .collect::<Vec<_>>()
        .join("");
    if text.trim().is_empty() {
        Err(LlmError::Schema)
    } else {
        Ok(text)
    }
}

fn custom_chat_endpoint(base_url: &str) -> Result<reqwest::Url, LlmError> {
    let mut url = super::contracts::custom_endpoint(base_url)?;
    if !url
        .path()
        .trim_end_matches('/')
        .ends_with("/chat/completions")
    {
        let path = format!("{}/chat/completions", url.path().trim_end_matches('/'));
        url.set_path(&path);
    }
    Ok(url)
}

impl HttpProviderTransport {
    /// Lists model ids from `<base>/models` of an OpenAI-compatible endpoint.
    pub(crate) async fn custom_models(
        &self,
        base_url: &str,
        api_key: &str,
    ) -> Result<Vec<String>, LlmError> {
        let mut url = super::contracts::custom_endpoint(base_url)?;
        let base_path = url.path().trim_end_matches('/');
        let base_path = base_path
            .strip_suffix("/chat/completions")
            .unwrap_or(base_path)
            .to_owned();
        url.set_path(&format!("{base_path}/models"));
        let mut builder = self
            .client
            .get(url)
            .timeout(std::time::Duration::from_secs(15));
        if !api_key.is_empty() {
            builder = builder.bearer_auth(api_key);
        }
        let mut response = builder.send().await.map_err(map_reqwest_error)?;
        if let Some(error) = status_error(response.status(), None) {
            return Err(error);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(map_reqwest_error)? {
            if chunk.len() > MAX_MODEL_LIST_BYTES.saturating_sub(body.len()) {
                return Err(LlmError::Schema);
            }
            body.extend_from_slice(&chunk);
        }
        parse_model_list(&body)
    }
}

fn parse_model_list(body: &[u8]) -> Result<Vec<String>, LlmError> {
    #[derive(Deserialize)]
    struct Entry {
        id: String,
    }
    #[derive(Deserialize)]
    struct List {
        data: Vec<Entry>,
    }
    let list = serde_json::from_slice::<List>(body).map_err(|_| LlmError::Schema)?;
    let mut ids = list
        .data
        .into_iter()
        .map(|entry| entry.id.trim().to_owned())
        .filter(|id| (1..=200).contains(&id.chars().count()) && !id.chars().any(char::is_control))
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    ids.truncate(MAX_LISTED_MODELS);
    Ok(ids)
}

impl ProviderTransport for HttpProviderTransport {
    fn complete<'a>(
        &'a self,
        request: &'a ProviderRequest,
        api_key: &'a str,
    ) -> ProviderFuture<'a> {
        Box::pin(async move {
            match request.provider {
                EmmyProvider::Groq
                | EmmyProvider::Openrouter
                | EmmyProvider::Cerebras
                | EmmyProvider::Custom => self.openai_compatible(request, api_key).await,
                EmmyProvider::Gemini => self.gemini(request, api_key).await,
                EmmyProvider::Anthropic => self.anthropic(request, api_key).await,
            }
        })
    }
}

fn map_reqwest_error(error: reqwest::Error) -> LlmError {
    if error.is_timeout() {
        LlmError::Timeout
    } else {
        LlmError::Transport
    }
}

fn secret_header(key: &str) -> Result<reqwest::header::HeaderValue, LlmError> {
    let mut header =
        reqwest::header::HeaderValue::from_str(key).map_err(|_| LlmError::InvalidRequest)?;
    header.set_sensitive(true);
    Ok(header)
}

async fn checked_response(mut response: Response) -> Result<Vec<u8>, LlmError> {
    let status = response.status();
    if let Some(error) = status_error(status, retry_after_seconds(&response)) {
        return Err(error);
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_PROVIDER_RESPONSE_BYTES as u64)
    {
        return Err(LlmError::Schema);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(map_reqwest_error)? {
        if chunk.len() > MAX_PROVIDER_RESPONSE_BYTES.saturating_sub(bytes.len()) {
            return Err(LlmError::Schema);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn status_error(status: StatusCode, retry_after_seconds: Option<u64>) -> Option<LlmError> {
    if status.is_success() {
        return None;
    }
    Some(match status {
        StatusCode::TOO_MANY_REQUESTS => LlmError::RateLimit {
            retry_after_seconds,
        },
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => LlmError::Timeout,
        // 404 almost always means a wrong model id or base path, not a network
        // fault. Report it as a configuration problem instead of "transport".
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => {
            LlmError::Unavailable
        }
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => LlmError::Schema,
        _ => LlmError::Transport,
    })
}

fn retry_after_seconds(response: &Response) -> Option<u64> {
    let raw = response.headers().get(RETRY_AFTER)?.to_str().ok()?;
    parse_retry_after(raw, SystemTime::now())
}

fn parse_retry_after(raw: &str, now: SystemTime) -> Option<u64> {
    if let Ok(seconds) = raw.parse::<u64>() {
        return Some(seconds);
    }
    let date = httpdate::parse_http_date(raw).ok()?;
    date.duration_since(now)
        .ok()
        .map(|duration| duration.as_secs())
}

#[derive(Deserialize)]
struct OpenAiEnvelope {
    #[serde(default)]
    choices: Vec<OpenAiChoice>,
}

#[derive(Deserialize)]
struct OpenAiChoice {
    finish_reason: Option<String>,
    message: OpenAiResponseMessage,
}

#[derive(Deserialize)]
struct OpenAiResponseMessage {
    content: Option<String>,
    refusal: Option<String>,
    #[serde(default)]
    tool_calls: Vec<OpenAiToolCall>,
}

#[derive(Deserialize)]
struct OpenAiToolCall {
    function: OpenAiFunctionCall,
}

#[derive(Deserialize)]
struct OpenAiFunctionCall {
    name: String,
    arguments: String,
}

#[derive(Deserialize)]
struct GeminiEnvelope {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    #[serde(rename = "finishReason")]
    finish_reason: Option<String>,
    content: Option<GeminiContent>,
}

#[derive(Deserialize)]
struct GeminiContent {
    #[serde(default)]
    parts: Vec<GeminiPart>,
}

#[derive(Deserialize)]
struct GeminiPart {
    text: Option<String>,
    #[serde(default)]
    thought: bool,
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use serde_json::json;

    use super::{
        custom_chat_endpoint, gemini_body, openai_body, openai_endpoint, parse_openai_response,
        parse_retry_after, status_error, EmmyProvider, LlmError, ModelMessage, ModelMessageRole,
        ProviderRequest, StatusCode, CEREBRAS_ENDPOINT,
    };

    fn request(provider: EmmyProvider, model: &'static str) -> ProviderRequest {
        ProviderRequest {
            provider,
            model: model.to_owned(),
            custom_base_url: None,
            system_prompt: "system".to_owned(),
            messages: vec![ModelMessage {
                role: ModelMessageRole::User,
                content: "hello".to_owned(),
            }],
            response_schema: json!({
                "$defs": {
                    "SearchQuery": {
                        "type": "object",
                        "properties": {
                            "text": { "$ref": "#/$defs/SharedText" }
                        }
                    },
                    "JobToolArgs": { "type": "object" },
                    "CompareJobsArgs": { "type": "object" },
                    "SetShortlistArgs": { "type": "object" },
                    "SharedText": { "type": "string" }
                },
                "type": "object",
                "properties": { "answer": { "type": "string" } },
                "required": ["answer"],
                "additionalProperties": false
            }),
            native_tools: false,
            native_tool_required: false,
            max_tokens: 1200,
            enforce_schema: false,
            effort: None,
        }
    }

    #[test]
    fn cerebras_uses_its_openai_compatible_https_endpoint() {
        assert_eq!(
            openai_endpoint(EmmyProvider::Cerebras),
            Ok(CEREBRAS_ENDPOINT)
        );
        assert!(CEREBRAS_ENDPOINT.starts_with("https://api.cerebras.ai/"));
    }

    #[test]
    fn public_release_redacts_headers_and_refuses_redirects_and_unsafe_stored_urls() {
        let header = super::secret_header("synthetic-key").unwrap();
        assert!(header.is_sensitive());
        assert!(!format!("{header:?}").contains("synthetic-key"));
        assert!(super::secret_header("bad\nvalue").is_err());
        assert!(custom_chat_endpoint("http://public.example.test/v1").is_err());
        assert!(super::status_error(reqwest::StatusCode::TEMPORARY_REDIRECT, None).is_some());
    }

    #[test]
    fn custom_base_url_accepts_local_servers_and_appends_the_chat_path() {
        let endpoint = custom_chat_endpoint("http://127.0.0.1:1234/v1")
            .expect("local OpenAI-compatible endpoints should be accepted");
        assert_eq!(
            endpoint.as_str(),
            "http://127.0.0.1:1234/v1/chat/completions"
        );
        let complete = custom_chat_endpoint("https://example.com/v1/chat/completions")
            .expect("a complete endpoint should remain valid");
        assert_eq!(complete.as_str(), "https://example.com/v1/chat/completions");
    }

    #[test]
    fn provider_specific_structured_output_modes_match_supported_apis() {
        let groq = openai_body(&request(EmmyProvider::Groq, "openai/gpt-oss-20b"))
            .expect("Groq body should build");
        assert_eq!(groq["response_format"]["type"], "json_schema");
        assert_eq!(groq["response_format"]["json_schema"]["strict"], true);
        assert_eq!(groq["max_completion_tokens"], 1200);
        assert!(groq.get("max_tokens").is_none());
        let compatible = openai_body(&request(EmmyProvider::Groq, "legacy-compatible"))
            .expect("compatible model body");
        assert_eq!(compatible["response_format"]["type"], "json_object");

        for model in [
            "inclusionai/ling-3.0-flash:free",
            "google/gemma-4-26b-a4b-it:free",
            "google/gemma-4-31b-it:free",
            "openai/gpt-oss-20b:free",
        ] {
            let body = openai_body(&request(EmmyProvider::Openrouter, model))
                .expect("OpenRouter prompt-schema body should build");
            assert!(body.get("response_format").is_none());
            assert_eq!(body["provider"]["data_collection"], "deny");
            assert!(body["messages"][0]["content"]
                .as_str()
                .is_some_and(|prompt| prompt.contains("JSON Schema")));
        }

        let strict = openai_body(&request(EmmyProvider::Cerebras, "gpt-oss-120b"))
            .expect("strict body should build");
        assert_eq!(strict["response_format"]["type"], "json_schema");
        assert_eq!(strict["response_format"]["json_schema"]["strict"], true);
        assert_eq!(strict["max_completion_tokens"], 1200);

        let openrouter = openai_body(&request(
            EmmyProvider::Openrouter,
            "inclusionai/ling-3.0-flash:free",
        ))
        .expect("OpenRouter body should build");
        assert_eq!(openrouter["max_tokens"], 1200);
        assert!(openrouter.get("max_completion_tokens").is_none());

        let mut native_request =
            request(EmmyProvider::Openrouter, "inclusionai/ling-3.0-flash:free");
        native_request.native_tools = true;
        native_request.native_tool_required = true;
        let native = openai_body(&native_request).expect("native tools body should build");
        assert_eq!(native["reasoning"]["enabled"], false);
        assert_eq!(native["reasoning"]["exclude"], true);
        assert_eq!(native["tool_choice"], "required");
        assert!(native.get("response_format").is_none());
        assert_eq!(
            native["tools"]
                .as_array()
                .expect("native tools should be an array")
                .iter()
                .map(|tool| tool["function"]["name"].as_str().expect("tool name"))
                .collect::<Vec<_>>(),
            vec![
                "search_jobs",
                "get_job",
                "compare_jobs",
                "get_match_breakdown",
                "set_shortlist"
            ]
        );
        assert_eq!(native["provider"]["require_parameters"], true);
        assert_eq!(native["provider"]["data_collection"], "deny");
        let mut preset = request(EmmyProvider::Custom, "explicit-model");
        preset.custom_base_url = Some("https://openrouter.ai/api/v1".into());
        assert_eq!(
            openai_body(&preset).unwrap()["provider"]["data_collection"],
            "deny"
        );
        preset.custom_base_url = Some("http://localhost:11434/v1".into());
        assert!(openai_body(&preset).unwrap().get("provider").is_none());
        assert!(!serde_json::to_string(&native["tools"])
            .expect("tools should encode")
            .contains("\"$ref\""));
    }

    #[test]
    fn gemini_uses_structured_schema_without_deprecated_sampling_parameters() {
        let body = gemini_body(&request(EmmyProvider::Gemini, "gemini-3.5-flash-lite"));
        assert!(body["generationConfig"].get("responseJsonSchema").is_some());
        assert!(body["generationConfig"].get("temperature").is_none());
        assert!(body["generationConfig"].get("topP").is_none());
        assert!(body["generationConfig"].get("topK").is_none());
    }

    #[test]
    fn partial_or_filtered_answers_and_unfinished_actions_are_not_consumed() {
        for (reason, expected) in [
            ("length", LlmError::Schema),
            ("content_filter", LlmError::Unavailable),
            ("error", LlmError::Schema),
        ] {
            let raw = json!({"choices":[{"finish_reason": reason, "message":{"content":"partial answer"}}]});
            assert_eq!(
                parse_openai_response(raw.to_string().as_bytes()),
                Err(expected)
            );
        }
        let refused = br#"{"choices":[{"message":{"content":"partial","refusal":"declined"}}]}"#;
        assert_eq!(parse_openai_response(refused), Err(LlmError::Unavailable));
        let unfinished = json!({"choices":[{"finish_reason":"length", "message":{
            "tool_calls":[{"function":{"name":"get_job","arguments":"{}"}}]
        }}]});
        assert_eq!(
            parse_openai_response(unfinished.to_string().as_bytes()),
            Err(LlmError::Schema)
        );
        let parts = json!([
            {"thought":true,"text":"metadata only"},
            {"text":"visible "}, {"text":"answer"}
        ]);
        for (finish, expected) in [
            ("MAX_TOKENS", Err(LlmError::Schema)),
            ("SAFETY", Err(LlmError::Unavailable)),
            ("STOP", Ok("visible answer".to_owned())),
        ] {
            let raw = json!({"candidates":[{"finishReason":finish, "content":{"parts":parts}}]});
            assert_eq!(
                super::parse_gemini_response(raw.to_string().as_bytes()),
                expected
            );
        }
        assert_eq!(
            super::parse_anthropic_response(
                br#"{"stop_reason":"max_tokens","content":[{"type":"text","text":"partial"}]}"#
            ),
            Err(LlmError::Schema)
        );
    }

    #[test]
    fn retry_after_and_http_statuses_map_to_closed_errors() {
        assert_eq!(parse_retry_after("42", UNIX_EPOCH), Some(42));
        let date = httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_secs(120));
        assert_eq!(parse_retry_after(&date, UNIX_EPOCH), Some(120));
        assert_eq!(
            status_error(StatusCode::TOO_MANY_REQUESTS, Some(42)),
            Some(LlmError::RateLimit {
                retry_after_seconds: Some(42)
            })
        );
        assert_eq!(
            status_error(StatusCode::GATEWAY_TIMEOUT, None),
            Some(LlmError::Timeout)
        );
        assert_eq!(
            status_error(StatusCode::NOT_FOUND, None),
            Some(LlmError::Unavailable)
        );
        assert_eq!(
            status_error(StatusCode::INTERNAL_SERVER_ERROR, None),
            Some(LlmError::Transport)
        );
        assert_eq!(status_error(StatusCode::OK, None), None);
    }

    #[test]
    fn model_list_keeps_valid_unique_ids_only() {
        use super::parse_model_list;
        let body = br#"{"object":"list","data":[{"id":"qwen4-35b","pricing":{}},{"id":"deepseek-v4.1-flash-fast"},{"id":" "},{"id":"qwen4-35b"},{"id":"bad\nid"}]}"#;
        assert_eq!(
            parse_model_list(body).unwrap(),
            vec!["deepseek-v4.1-flash-fast", "qwen4-35b"]
        );
        assert_eq!(parse_model_list(b"[]"), Err(LlmError::Schema));
    }

    #[test]
    fn native_tool_call_is_converted_without_regex_or_raw_response_leakage() {
        let raw = json!({
            "choices": [{
                "message": {
                    "content": null,
                    "tool_calls": [{
                        "id": "call-1",
                        "type": "function",
                        "function": {
                            "name": "get_job",
                            "arguments": "{\"jobId\":\"42\"}"
                        }
                    }]
                }
            }]
        });
        let parsed = parse_openai_response(
            serde_json::to_vec(&raw)
                .expect("fixture should encode")
                .as_slice(),
        )
        .expect("native tool call should parse");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&parsed)
                .expect("synthetic output should remain JSON"),
            json!({
                "type": "tool_call",
                "payload": {
                    "name": "get_job",
                    "args": { "jobId": "42" }
                }
            })
        );
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    use std::{collections::VecDeque, sync::Mutex};

    use super::{LlmError, ProviderFuture, ProviderRequest, ProviderTransport};

    pub(crate) struct FakeProviderTransport {
        replies: Mutex<VecDeque<Result<String, LlmError>>>,
        requests: Mutex<Vec<ProviderRequest>>,
    }

    impl FakeProviderTransport {
        pub(crate) fn new(replies: Vec<Result<String, LlmError>>) -> Self {
            Self {
                replies: Mutex::new(replies.into()),
                requests: Mutex::new(Vec::new()),
            }
        }

        pub(crate) fn requests(&self) -> Vec<ProviderRequest> {
            self.requests
                .lock()
                .expect("fake request lock should remain available")
                .clone()
        }
    }

    impl ProviderTransport for FakeProviderTransport {
        fn complete<'a>(
            &'a self,
            request: &'a ProviderRequest,
            _api_key: &'a str,
        ) -> ProviderFuture<'a> {
            Box::pin(async move {
                self.requests
                    .lock()
                    .map_err(|_| LlmError::Local)?
                    .push(request.clone());
                self.replies
                    .lock()
                    .map_err(|_| LlmError::Local)?
                    .pop_front()
                    .unwrap_or(Err(LlmError::Unavailable))
            })
        }
    }
}
