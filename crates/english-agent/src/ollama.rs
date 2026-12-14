use crate::config::LlmConfig;
use domain::{BoxFuture, ChatMessage, LlmError, LlmProvider};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

pub struct OllamaClient {
    base_url: String,
    model: String,
    temperature: f32,
    think: bool,
    num_ctx: u32,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct ChatResponse {
    message: Option<ResponseMessage>,
}

#[derive(Deserialize)]
struct ResponseMessage {
    content: String,
}

#[derive(Deserialize)]
struct VersionResponse {
    version: String,
}

#[derive(Deserialize)]
struct TagsResponse {
    models: Vec<ModelInfo>,
}

#[derive(Deserialize)]
struct ModelInfo {
    name: String,
}

fn map_err(e: reqwest::Error) -> LlmError {
    if e.is_timeout() {
        LlmError::Timeout
    } else if e.is_connect() {
        LlmError::Unreachable(e.to_string())
    } else if e.is_decode() {
        LlmError::BadResponse(e.to_string())
    } else {
        LlmError::Http(e.to_string())
    }
}

impl OllamaClient {
    pub fn new(cfg: &LlmConfig) -> Result<Self, LlmError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(cfg.request_timeout_seconds))
            .build()
            .map_err(|e| LlmError::Http(e.to_string()))?;
        Ok(Self {
            base_url: cfg.base_url.trim_end_matches('/').to_string(),
            model: cfg.model.clone(),
            temperature: cfg.temperature,
            think: cfg.think,
            num_ctx: cfg.num_ctx,
            http,
        })
    }

    async fn get<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T, LlmError> {
        let resp = self
            .http
            .get(format!("{}{path}", self.base_url))
            .send()
            .await
            .map_err(map_err)?;
        let resp = resp.error_for_status().map_err(map_err)?;
        resp.json().await.map_err(map_err)
    }

    /// Health check: returns the server version.
    pub async fn version(&self) -> Result<String, LlmError> {
        Ok(self.get::<VersionResponse>("/api/version").await?.version)
    }

    pub async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(self
            .get::<TagsResponse>("/api/tags")
            .await?
            .models
            .into_iter()
            .map(|m| m.name)
            .collect())
    }

    async fn chat_impl(
        &self,
        messages: &[ChatMessage],
        schema: Option<&str>,
    ) -> Result<String, LlmError> {
        if self.model.is_empty() {
            return Err(LlmError::ModelNotConfigured);
        }
        let mut body = json!({
            "model": self.model,
            "stream": false,
            "think": self.think,
            "options": { "temperature": self.temperature, "num_ctx": self.num_ctx },
            "messages": messages.iter()
                .map(|m| json!({ "role": m.role.as_str(), "content": m.content }))
                .collect::<Vec<_>>(),
        });
        if let Some(schema) = schema {
            let schema: serde_json::Value = serde_json::from_str(schema)
                .map_err(|e| LlmError::BadResponse(format!("invalid response schema: {e}")))?;
            body["format"] = schema;
        }
        let resp = self
            .http
            .post(format!("{}/api/chat", self.base_url))
            .json(&body)
            .send()
            .await
            .map_err(map_err)?;
        let status = resp.status();
        if !status.is_success() {
            let detail = resp.text().await.unwrap_or_default();
            return Err(LlmError::Http(format!("{status}: {}", detail.trim())));
        }
        let parsed: ChatResponse = resp.json().await.map_err(map_err)?;
        parsed
            .message
            .map(|m| m.content)
            .ok_or_else(|| LlmError::BadResponse("missing `message` field".into()))
    }
}

impl LlmProvider for OllamaClient {
    fn chat<'a>(&'a self, messages: &'a [ChatMessage]) -> BoxFuture<'a, Result<String, LlmError>> {
        Box::pin(self.chat_impl(messages, None))
    }

    fn chat_json<'a>(
        &'a self,
        messages: &'a [ChatMessage],
        schema: &'a str,
    ) -> BoxFuture<'a, Result<String, LlmError>> {
        Box::pin(self.chat_impl(messages, Some(schema)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::Role;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// One-shot HTTP server: answers the first request and returns the raw request text.
    async fn serve_once(status: &str, body: &str) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = sock.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(idx) = text.find("\r\n\r\n") {
                    let len = text[..idx]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if buf.len() >= idx + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            sock.write_all(response.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });
        (url, handle)
    }

    fn client(url: &str, model: &str) -> OllamaClient {
        OllamaClient::new(&LlmConfig {
            base_url: url.into(),
            model: model.into(),
            ..LlmConfig::default()
        })
        .unwrap()
    }

    #[tokio::test]
    async fn chat_sends_model_messages_and_returns_content() {
        let (url, req) = serve_once(
            "200 OK",
            r#"{"message":{"role":"assistant","content":"Hello!"}}"#,
        )
        .await;
        let msgs = [
            ChatMessage::new(Role::System, "be nice"),
            ChatMessage::new(Role::User, "hi"),
        ];
        let reply = client(&url, "m1").chat(&msgs).await.unwrap();
        assert_eq!(reply, "Hello!");
        let raw = req.await.unwrap();
        assert!(raw.starts_with("POST /api/chat"));
        assert!(raw.contains(r#""model":"m1""#));
        assert!(raw.contains(r#""stream":false"#));
        assert!(raw.contains(r#""think":false"#));
        assert!(raw.contains(r#""num_ctx":8192"#));
        assert!(raw.contains(r#""role":"system""#) && raw.contains(r#""content":"hi""#));
    }

    #[tokio::test]
    async fn chat_json_sends_schema_as_format() {
        let (url, req) = serve_once(
            "200 OK",
            r#"{"message":{"role":"assistant","content":"{}"}}"#,
        )
        .await;
        let out = client(&url, "m1")
            .chat_json(
                &[ChatMessage::new(Role::User, "hi")],
                r#"{"type":"object"}"#,
            )
            .await
            .unwrap();
        assert_eq!(out, "{}");
        assert!(req.await.unwrap().contains(r#""format":{"type":"object"}"#));
        let err = client("http://127.0.0.1:1", "m1")
            .chat_json(&[], "not json")
            .await
            .unwrap_err();
        assert!(matches!(err, LlmError::BadResponse(_)));
    }

    #[tokio::test]
    async fn chat_without_model_fails_before_any_request() {
        let err = client("http://127.0.0.1:1", "")
            .chat(&[])
            .await
            .unwrap_err();
        assert_eq!(err, LlmError::ModelNotConfigured);
    }

    #[tokio::test]
    async fn chat_maps_server_errors_and_bad_bodies() {
        let (url, _) = serve_once("404 Not Found", r#"{"error":"model not found"}"#).await;
        match client(&url, "m1").chat(&[]).await.unwrap_err() {
            LlmError::Http(e) => assert!(e.contains("404") && e.contains("model not found")),
            other => panic!("unexpected {other:?}"),
        }
        let (url, _) = serve_once("200 OK", r#"{"nope":1}"#).await;
        assert!(matches!(
            client(&url, "m1").chat(&[]).await.unwrap_err(),
            LlmError::BadResponse(_)
        ));
    }

    #[tokio::test]
    async fn unreachable_server_is_reported() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        drop(l);
        assert!(matches!(
            client(&url, "m1").version().await.unwrap_err(),
            LlmError::Unreachable(_)
        ));
    }

    #[tokio::test]
    async fn health_and_model_listing() {
        let (url, _) = serve_once("200 OK", r#"{"version":"0.1.2"}"#).await;
        assert_eq!(client(&url, "").version().await.unwrap(), "0.1.2");
        let (url, _) = serve_once("200 OK", r#"{"models":[{"name":"a:1"},{"name":"b:2"}]}"#).await;
        assert_eq!(
            client(&url, "").list_models().await.unwrap(),
            vec!["a:1", "b:2"]
        );
    }
}
