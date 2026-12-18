use crate::config::ApiKind;
use crate::config::Manifest;
use serde_yaml::Value as YamlValue;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, PartialEq, Eq)]
pub struct ProbeResponse {
    pub status_code: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ProbeStreamResponse {
    pub status_code: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    InvalidUrl(String),
    InvalidHeader,
    UnsupportedScheme(String),
    Tls(String),
    Timeout,
    Connection(String),
    Protocol(String),
}

pub trait ProbeClient {
    fn get(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<ProbeResponse, ProbeError>;

    fn post_stream(
        &self,
        _url: &str,
        _headers: &[(&str, &str)],
        _body: &str,
        _completion_marker: &str,
        _timeout: Duration,
    ) -> Result<ProbeStreamResponse, ProbeError> {
        Err(ProbeError::Protocol(
            "streaming POST is not supported by this client".to_string(),
        ))
    }
}

#[derive(Clone, Default)]
pub struct TcpProbeClient {
    additional_root_certificates: Vec<Vec<u8>>,
}

impl TcpProbeClient {
    pub fn with_root_certificate(certificate_der: Vec<u8>) -> Self {
        Self {
            additional_root_certificates: vec![certificate_der],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeStatus {
    Accepted,
    BadKey,
    NoEndpoint,
    HttpError,
    Unreachable,
    Unsupported,
    InvalidEndpoint,
    MissingKey,
    StreamCut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointResult {
    pub provider_id: String,
    pub target: Option<String>,
    pub key_name: Option<String>,
    pub key_source: Option<&'static str>,
    pub status: ProbeStatus,
    pub reachable: Option<bool>,
    pub key_accepted: Option<bool>,
    pub http_status: Option<u16>,
    pub detail: String,
    pub stream_complete: Option<bool>,
}

const MAX_RESPONSE_BODY: usize = 1024 * 1024;

pub fn probe_manifest<C: ProbeClient>(
    manifest: &Manifest,
    target: Option<&str>,
    client: &C,
    timeout: Duration,
    sources: KeySources<'_>,
) -> Vec<EndpointResult> {
    let mut results = Vec::new();

    for (provider_id, provider) in &manifest.providers {
        let targets: Vec<Option<&str>> = match target {
            Some(selected) if provider.targets.iter().any(|item| item == selected) => {
                vec![Some(selected)]
            }
            Some(_) => Vec::new(),
            None => provider
                .targets
                .iter()
                .map(|item| Some(item.as_str()))
                .collect(),
        };

        for probe_target in targets {
            if provider.preset.is_some() {
                results.push(EndpointResult {
                    provider_id: provider_id.clone(),
                    target: probe_target.map(str::to_string),
                    key_name: key_reference(provider),
                    key_source: None,
                    status: ProbeStatus::Unsupported,
                    reachable: None,
                    key_accepted: None,
                    http_status: None,
                    detail: "preset provider has no endpoint for read-only probe".to_string(),
                    stream_complete: None,
                });
                continue;
            }
            let base_url = provider
                .base_url_by_target
                .get(probe_target.unwrap_or_default())
                .or(provider.base_url.as_ref())
                .expect("validated non-preset provider must have baseURL");
            let url = models_url_for(provider, base_url);
            let (key_name, key) = match key_reference(provider) {
                Some(name) => {
                    let resolved = resolve_key(&name, &sources);
                    (Some(name), resolved)
                }
                None => (None, None),
            };

            let Some(key) = key else {
                results.push(EndpointResult {
                    provider_id: provider_id.clone(),
                    target: probe_target.map(str::to_string),
                    key_name,
                    key_source: None,
                    status: ProbeStatus::MissingKey,
                    reachable: None,
                    key_accepted: None,
                    http_status: None,
                    detail: "key source is missing or empty".to_string(),
                    stream_complete: None,
                });
                continue;
            };

            let api = provider
                .api
                .expect("validated non-preset provider must have api");
            let headers = auth_headers(&api, &key.value);
            let header_refs = headers
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect::<Vec<_>>();
            let result = match client.get(&url, &header_refs, timeout) {
                Ok(response) => {
                    classify_response(provider_id, probe_target, key_name, key.source, response)
                }
                Err(error) => EndpointResult {
                    provider_id: provider_id.clone(),
                    target: probe_target.map(str::to_string),
                    key_name,
                    key_source: Some(key.source),
                    status: match error {
                        ProbeError::UnsupportedScheme(_) => ProbeStatus::Unsupported,
                        ProbeError::InvalidUrl(_) | ProbeError::InvalidHeader => {
                            ProbeStatus::InvalidEndpoint
                        }
                        _ => ProbeStatus::Unreachable,
                    },
                    reachable: match error {
                        ProbeError::UnsupportedScheme(_)
                        | ProbeError::InvalidUrl(_)
                        | ProbeError::InvalidHeader => None,
                        _ => Some(false),
                    },
                    key_accepted: None,
                    http_status: None,
                    detail: error.to_string(),
                    stream_complete: None,
                },
            };
            results.push(result);
        }
    }

    results
}

pub fn fetch_provider_models<C: ProbeClient>(
    provider: &crate::config::Provider,
    target: Option<&str>,
    client: &C,
    timeout: Duration,
    sources: KeySources<'_>,
) -> Result<Vec<crate::config::Model>, String> {
    let base_url = target
        .and_then(|target| provider.base_url_by_target.get(target))
        .or(provider.base_url.as_ref())
        .ok_or_else(|| "preset provider has no model endpoint".to_string())?;
    let api = provider
        .api
        .ok_or_else(|| "preset provider has no API kind".to_string())?;
    let name = key_reference(provider).ok_or_else(|| "invalid key reference".to_string())?;
    let key =
        resolve_key(&name, &sources).ok_or_else(|| "key source is missing or empty".to_string())?;
    let headers = auth_headers(&api, &key.value);
    let header_refs = headers
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect::<Vec<_>>();
    let response = client
        .get(&models_url_for(provider, base_url), &header_refs, timeout)
        .map_err(|error| error.to_string())?;
    if !(200..300).contains(&response.status_code) {
        return Err(format!(
            "model endpoint returned HTTP {}",
            response.status_code
        ));
    }
    let document: serde_json::Value = serde_json::from_slice(&response.body)
        .map_err(|_| "model endpoint returned invalid JSON".to_string())?;
    let entries = document
        .as_array()
        .or_else(|| document.get("data").and_then(serde_json::Value::as_array))
        .or_else(|| document.get("models").and_then(serde_json::Value::as_array))
        .ok_or_else(|| "model endpoint response has no model list".to_string())?;
    let mut seen_ids = std::collections::BTreeSet::new();
    let models = entries
        .iter()
        .filter_map(|entry| {
            let id = entry
                .as_str()
                .or_else(|| entry.get("id").and_then(serde_json::Value::as_str))?;
            let id = id.trim();
            if id.is_empty() {
                return None;
            }
            if !seen_ids.insert(id.to_string()) {
                return None;
            }
            let name = entry
                .get("name")
                .or_else(|| entry.get("display_name"))
                .and_then(serde_json::Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(id);
            Some(crate::config::Model {
                id: id.to_string(),
                name: name.to_string(),
            })
        })
        .collect::<Vec<_>>();
    if models.is_empty() {
        return Err("model endpoint returned an empty model list".to_string());
    }
    Ok(models)
}

#[derive(Clone, Copy)]
pub struct KeySources<'a> {
    pub keys_dir: Option<&'a Path>,
    pub dsh_root: Option<&'a Path>,
    pub environment: &'a BTreeMap<String, String>,
}

struct ResolvedKey {
    value: String,
    source: &'static str,
}

impl ProbeClient for TcpProbeClient {
    fn get(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<ProbeResponse, ProbeError> {
        let response = send_http_request(
            url,
            "GET",
            headers,
            None,
            timeout,
            &self.additional_root_certificates,
        )?;
        Ok(ProbeResponse {
            status_code: response.status_code,
            content_type: response.content_type,
            body: response.body,
        })
    }

    fn post_stream(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
        completion_marker: &str,
        timeout: Duration,
    ) -> Result<ProbeStreamResponse, ProbeError> {
        let mut stream = open_http_request(
            url,
            "POST",
            headers,
            Some(body),
            timeout,
            &self.additional_root_certificates,
        )?;
        read_http_stream_response(&mut stream, completion_marker)
    }
}

fn send_http_request(
    url: &str,
    method: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    timeout: Duration,
    additional_root_certificates: &[Vec<u8>],
) -> Result<ProbeResponse, ProbeError> {
    let mut stream = open_http_request(
        url,
        method,
        headers,
        body,
        timeout,
        additional_root_certificates,
    )?;
    read_http_response(&mut stream)
}

fn open_http_request(
    url: &str,
    method: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    timeout: Duration,
    additional_root_certificates: &[Vec<u8>],
) -> Result<HttpStream, ProbeError> {
    let parsed = ParsedUrl::parse(url)?;
    if parsed.scheme != "http" && parsed.scheme != "https" {
        return Err(ProbeError::UnsupportedScheme(parsed.scheme));
    }

    let mut request_headers = String::new();
    for (name, value) in headers {
        if !is_valid_header_name(name) || value.bytes().any(|byte| byte.is_ascii_control()) {
            return Err(ProbeError::InvalidHeader);
        }
        request_headers.push_str(name);
        request_headers.push_str(": ");
        request_headers.push_str(value);
        request_headers.push_str("\r\n");
    }
    let body = body.unwrap_or("");
    if body
        .bytes()
        .any(|byte| byte == 0 || byte == b'\r' || byte == b'\n')
    {
        return Err(ProbeError::InvalidHeader);
    }
    if !body.is_empty() {
        request_headers.push_str("Content-Type: application/json\r\n");
        request_headers.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }

    let address = format!("{}:{}", parsed.host, parsed.port);
    let socket = address
        .to_socket_addrs()
        .map_err(|error| ProbeError::Connection(error.to_string()))?
        .next()
        .ok_or_else(|| ProbeError::Connection("no address resolved".to_string()))?;
    let tcp_stream = TcpStream::connect_timeout(&socket, timeout).map_err(map_io_error)?;
    tcp_stream
        .set_read_timeout(Some(timeout))
        .map_err(map_io_error)?;
    tcp_stream
        .set_write_timeout(Some(timeout))
        .map_err(map_io_error)?;

    let mut stream = if parsed.scheme == "https" {
        let mut roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        for certificate in additional_root_certificates {
            roots
                .add(rustls::pki_types::CertificateDer::from(certificate.clone()))
                .map_err(|error| ProbeError::Tls(format!("invalid additional root: {error}")))?;
        }
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let config = rustls::ClientConfig::builder_with_provider(provider.into())
            .with_safe_default_protocol_versions()
            .map_err(|error| ProbeError::Tls(format!("failed to configure TLS: {error}")))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server_name = rustls::pki_types::ServerName::try_from(parsed.host.clone())
            .map_err(|error| ProbeError::Tls(format!("invalid TLS server name: {error}")))?;
        let connection = rustls::ClientConnection::new(Arc::new(config), server_name)
            .map_err(|error| ProbeError::Tls(format!("failed to start TLS: {error}")))?;
        HttpStream::Tls(rustls::StreamOwned::new(connection, tcp_stream))
    } else {
        HttpStream::Plain(tcp_stream)
    };

    let request = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json, text/event-stream\r\n{}Connection: close\r\n\r\n{body}",
        parsed.path, parsed.host_header, request_headers
    );
    stream.write_all(request.as_bytes()).map_err(map_io_error)?;
    Ok(stream)
}

enum HttpStream {
    Plain(TcpStream),
    Tls(rustls::StreamOwned<rustls::ClientConnection, TcpStream>),
}

impl Read for HttpStream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buffer),
            Self::Tls(stream) => stream.read(buffer),
        }
    }
}

impl Write for HttpStream {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buffer),
            Self::Tls(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

fn read_http_response<S: Read>(stream: &mut S) -> Result<ProbeResponse, ProbeError> {
    let mut head = read_http_response_head(stream)?;
    let mut buffer = [0_u8; 1024];
    if let Some(content_length) = head.content_length {
        if content_length > MAX_RESPONSE_BODY {
            return Err(ProbeError::Protocol(
                "response body is too large".to_string(),
            ));
        }
        read_body_length(stream, &mut head.body, content_length, &mut buffer)?;
        head.body.truncate(content_length);
    } else {
        read_body_to_end(stream, &mut head.body, &mut buffer)?;
        if head.chunked {
            head.body = decode_chunked_body(&head.body)?;
        }
    }

    Ok(ProbeResponse {
        status_code: head.status_code,
        content_type: head.content_type,
        body: head.body,
    })
}

fn read_http_stream_response<S: Read>(
    stream: &mut S,
    completion_marker: &str,
) -> Result<ProbeStreamResponse, ProbeError> {
    let mut head = read_http_response_head(stream)?;
    if head
        .content_length
        .is_some_and(|length| length > MAX_RESPONSE_BODY)
    {
        return Err(ProbeError::Protocol(
            "response body is too large".to_string(),
        ));
    }
    if head.body.len() > MAX_RESPONSE_BODY {
        return Err(ProbeError::Protocol(
            "response body is too large".to_string(),
        ));
    }

    let mut buffer = [0_u8; 1024];
    let complete = loop {
        if String::from_utf8_lossy(&head.body).contains(completion_marker) {
            break true;
        }
        if head
            .content_length
            .is_some_and(|length| head.body.len() >= length)
        {
            break false;
        }
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break false,
            Ok(count) => {
                if head.body.len() + count > MAX_RESPONSE_BODY {
                    return Err(ProbeError::Protocol(
                        "response body is too large".to_string(),
                    ));
                }
                head.body.extend_from_slice(&buffer[..count]);
            }
        }
    };

    if let Some(content_length) = head.content_length {
        head.body.truncate(content_length);
    } else if head.chunked && !complete {
        if let Ok(decoded) = decode_chunked_body(&head.body) {
            head.body = decoded;
        }
    }

    Ok(ProbeStreamResponse {
        status_code: head.status_code,
        content_type: head.content_type,
        body: head.body,
        complete,
    })
}

struct HttpResponseHead {
    status_code: u16,
    content_type: Option<String>,
    content_length: Option<usize>,
    chunked: bool,
    body: Vec<u8>,
}

fn read_http_response_head<S: Read>(stream: &mut S) -> Result<HttpResponseHead, ProbeError> {
    let mut response = Vec::new();
    let mut buffer = [0_u8; 1024];
    let header_end = loop {
        if let Some(position) = response.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
        let count = stream.read(&mut buffer).map_err(map_io_error)?;
        if count == 0 {
            return Err(ProbeError::Protocol(
                "response headers are incomplete".to_string(),
            ));
        }
        response.extend_from_slice(&buffer[..count]);
        if response.len() > 64 * 1024 {
            return Err(ProbeError::Protocol(
                "response headers are too large".to_string(),
            ));
        }
    };

    let (status_code, content_type, content_length, chunked) =
        parse_response_headers(&response[..header_end])?;
    Ok(HttpResponseHead {
        status_code,
        content_type,
        content_length,
        chunked,
        body: response[header_end..].to_vec(),
    })
}

pub fn probe_manifest_file<C: ProbeClient>(
    manifest_path: &Path,
    target: Option<&str>,
    client: &C,
    timeout: Duration,
    sources: KeySources<'_>,
) -> Result<Vec<EndpointResult>, String> {
    let manifest = Manifest::from_file(
        manifest_path
            .to_str()
            .ok_or_else(|| "manifest path is not valid UTF-8".to_string())?,
    )
    .map_err(|error| format!("failed to read manifest: {error}"))?;
    manifest.validate().map_err(|errors| errors.join("; "))?;
    Ok(probe_manifest(&manifest, target, client, timeout, sources))
}

pub fn probe_manifest_deep<C: ProbeClient>(
    manifest: &Manifest,
    target: Option<&str>,
    client: &C,
    timeout: Duration,
    sources: KeySources<'_>,
) -> Vec<EndpointResult> {
    let mut results = probe_manifest(manifest, target, client, timeout, sources);
    let mut result_index = 0;

    for provider in manifest.providers.values() {
        let targets: Vec<Option<&str>> = match target {
            Some(selected) if provider.targets.iter().any(|item| item == selected) => {
                vec![Some(selected)]
            }
            Some(_) => Vec::new(),
            None => provider
                .targets
                .iter()
                .map(|item| Some(item.as_str()))
                .collect(),
        };

        for probe_target in targets {
            let result = &mut results[result_index];
            result_index += 1;
            if provider.preset.is_some() {
                continue;
            }
            let Some(key_name) = key_reference(provider) else {
                continue;
            };
            let Some(key) = resolve_key(&key_name, &sources) else {
                continue;
            };
            let base_url = provider
                .base_url_by_target
                .get(probe_target.unwrap_or_default())
                .or(provider.base_url.as_ref())
                .expect("validated non-preset provider must have baseURL");
            let Some(request) = stream_request(provider, base_url) else {
                continue;
            };
            let api = provider
                .api
                .expect("validated non-preset provider must have api");
            let headers = auth_headers(&api, &key.value);
            let header_refs = headers
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect::<Vec<_>>();
            let stream_result = match client.post_stream(
                &request.url,
                &header_refs,
                &request.body,
                request.marker,
                timeout,
            ) {
                Ok(response) => classify_stream_response(response),
                Err(error) => StreamVerdict::Unreachable(error.to_string()),
            };
            merge_stream_result(result, stream_result);
        }
    }

    results
}

pub fn probe_manifest_file_deep<C: ProbeClient>(
    manifest_path: &Path,
    target: Option<&str>,
    client: &C,
    timeout: Duration,
    sources: KeySources<'_>,
) -> Result<Vec<EndpointResult>, String> {
    let manifest = Manifest::from_file(
        manifest_path
            .to_str()
            .ok_or_else(|| "manifest path is not valid UTF-8".to_string())?,
    )
    .map_err(|error| format!("failed to read manifest: {error}"))?;
    manifest.validate().map_err(|errors| errors.join("; "))?;
    Ok(probe_manifest_deep(
        &manifest, target, client, timeout, sources,
    ))
}

struct StreamRequest {
    url: String,
    body: String,
    marker: &'static str,
}

enum StreamVerdict {
    Accepted(String, Option<bool>, u16),
    BadKey(u16),
    HttpError(u16),
    StreamCut(String, u16),
    Unreachable(String),
}

fn stream_request(provider: &crate::config::Provider, base_url: &str) -> Option<StreamRequest> {
    let api = provider.api?;
    let (base_url, query) = base_url.split_once('?').unwrap_or((base_url, ""));
    let mut base = base_url.trim_end_matches('/').to_string();
    if matches!(api, ApiKind::AnthropicMessages)
        && !base.rsplit('/').next().is_some_and(|part| {
            part.strip_prefix('v').is_some_and(|version| {
                !version.is_empty() && version.chars().all(|character| character.is_ascii_digit())
            })
        })
    {
        base.push_str("/v1");
    }
    let model = provider.models.first()?.id.clone();
    let (path, marker, body) = match api {
        ApiKind::AnthropicMessages => (
            "/messages",
            "message_stop",
            serde_json::json!({
                "model": model,
                "max_tokens": 16,
                "stream": true,
                "messages": [{"role": "user", "content": "ping"}]
            }),
        ),
        ApiKind::OpenaiResponses => (
            "/responses",
            "response.completed",
            serde_json::json!({
                "model": model,
                "input": "ping",
                "max_output_tokens": 16,
                "stream": true
            }),
        ),
        ApiKind::OpenaiCompletions => (
            "/chat/completions",
            "[DONE]",
            serde_json::json!({
                "model": model,
                "max_tokens": 16,
                "stream": true,
                "messages": [{"role": "user", "content": "ping"}]
            }),
        ),
    };
    let mut url = format!("{base}{path}");
    if !query.is_empty() {
        url.push('?');
        url.push_str(query);
    }
    Some(StreamRequest {
        url,
        body: serde_json::to_string(&body).ok()?,
        marker,
    })
}

fn classify_stream_response(response: ProbeStreamResponse) -> StreamVerdict {
    if response.status_code == 401
        || response.status_code == 403
        || (response.status_code < 500 && body_looks_like_auth_error(&response.body))
    {
        return StreamVerdict::BadKey(response.status_code);
    }
    if !(200..300).contains(&response.status_code) {
        if response.status_code == 400 {
            return StreamVerdict::Accepted(
                "stream endpoint accepted authentication but rejected the probe request"
                    .to_string(),
                None,
                response.status_code,
            );
        }
        return StreamVerdict::HttpError(response.status_code);
    }

    let text = String::from_utf8_lossy(&response.body);
    let is_sse = response
        .content_type
        .as_deref()
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/event-stream"))
        || text
            .lines()
            .any(|line| line.starts_with("data:") || line.starts_with("event:"));
    if !is_sse {
        return if serde_json::from_slice::<serde_json::Value>(&response.body).is_ok() {
            StreamVerdict::Accepted(
                "non-stream JSON response".to_string(),
                None,
                response.status_code,
            )
        } else {
            StreamVerdict::StreamCut("non-JSON response".to_string(), response.status_code)
        };
    }
    if response.complete {
        StreamVerdict::Accepted(
            "stream completed".to_string(),
            Some(true),
            response.status_code,
        )
    } else {
        StreamVerdict::StreamCut(
            "stream ended without completion marker".to_string(),
            response.status_code,
        )
    }
}

fn merge_stream_result(result: &mut EndpointResult, verdict: StreamVerdict) {
    match verdict {
        StreamVerdict::Accepted(detail, complete, status) => {
            result.status = ProbeStatus::Accepted;
            result.reachable = Some(true);
            result.key_accepted = Some(true);
            result.stream_complete = complete;
            result.http_status = Some(status);
            result.detail = format!("end-to-end accepted; {detail}");
        }
        StreamVerdict::BadKey(status) => {
            result.status = ProbeStatus::BadKey;
            result.reachable = Some(true);
            result.key_accepted = Some(false);
            result.stream_complete = Some(false);
            result.http_status = Some(status);
            result.detail = "API key rejected by stream endpoint".to_string();
        }
        StreamVerdict::HttpError(status) => {
            result.status = ProbeStatus::HttpError;
            result.reachable = Some(true);
            result.stream_complete = Some(false);
            result.http_status = Some(status);
            result.detail = "stream endpoint returned an HTTP error".to_string();
        }
        StreamVerdict::StreamCut(detail, status) => {
            result.status = ProbeStatus::StreamCut;
            result.reachable = Some(true);
            result.key_accepted = Some(true);
            result.stream_complete = Some(false);
            result.http_status = Some(status);
            result.detail = detail;
        }
        StreamVerdict::Unreachable(detail) => {
            result.stream_complete = Some(false);
            if result.reachable == Some(true) {
                result.status = ProbeStatus::StreamCut;
                result.detail = "stream connection failed after endpoint was reachable".to_string();
            } else {
                result.status = ProbeStatus::Unreachable;
                result.reachable = Some(false);
                result.detail = detail;
            }
        }
    }
}

fn models_url(base_url: &str) -> String {
    let (path, query) = base_url.split_once('?').unwrap_or((base_url, ""));
    let path = path.trim_end_matches('/');
    if query.is_empty() {
        format!("{path}/models")
    } else {
        format!("{path}/models?{query}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedUrl {
    scheme: String,
    host: String,
    host_header: String,
    port: u16,
    path: String,
}

impl ParsedUrl {
    fn parse(url: &str) -> Result<Self, ProbeError> {
        let (scheme, authority_and_path) = url
            .split_once("://")
            .ok_or_else(|| ProbeError::InvalidUrl("URL must include a scheme".to_string()))?;
        if scheme.is_empty()
            || !scheme.chars().enumerate().all(|(index, character)| {
                character.is_ascii_alphabetic()
                    || (index > 0
                        && (character.is_ascii_digit() || matches!(character, '+' | '-' | '.')))
            })
        {
            return Err(ProbeError::InvalidUrl("URL scheme is empty".to_string()));
        }

        if authority_and_path.contains('#') {
            return Err(ProbeError::InvalidUrl(
                "URL fragments are not supported".to_string(),
            ));
        }
        let authority_end = authority_and_path
            .find(['/', '?'])
            .unwrap_or(authority_and_path.len());
        let authority = &authority_and_path[..authority_end];
        let suffix = &authority_and_path[authority_end..];
        let path = if suffix.starts_with('?') {
            format!("/{suffix}")
        } else if suffix.is_empty() {
            "/".to_string()
        } else {
            suffix.to_string()
        };
        if authority.is_empty() || authority.contains('@') {
            return Err(ProbeError::InvalidUrl(
                "URL must contain a host without user info".to_string(),
            ));
        }

        let (host, port) = if let Some((host, port)) = authority.rsplit_once(':') {
            if host.is_empty() {
                return Err(ProbeError::InvalidUrl("URL host is empty".to_string()));
            }
            let port = port
                .parse::<u16>()
                .map_err(|_| ProbeError::InvalidUrl("URL port is invalid".to_string()))?;
            if port == 0 {
                return Err(ProbeError::InvalidUrl("URL port is invalid".to_string()));
            }
            (host.to_string(), port)
        } else {
            (
                authority.to_string(),
                if scheme.eq_ignore_ascii_case("https") {
                    443
                } else {
                    80
                },
            )
        };

        if !host
            .bytes()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, b'.' | b'-'))
            || host.starts_with('.')
            || host.ends_with('.')
        {
            return Err(ProbeError::InvalidUrl(
                "URL host contains unsupported characters".to_string(),
            ));
        }
        if path.is_empty()
            || !path.starts_with('/')
            || path.bytes().any(|character| {
                character.is_ascii_control() || character == b' ' || character == b'\\'
            })
        {
            return Err(ProbeError::InvalidUrl("URL path is invalid".to_string()));
        }

        let scheme = scheme.to_ascii_lowercase();
        Ok(Self {
            scheme: scheme.clone(),
            host: host.clone(),
            host_header: if (scheme == "http" && port == 80) || (scheme == "https" && port == 443) {
                host
            } else {
                format!("{host}:{port}")
            },
            port,
            path,
        })
    }
}

fn parse_response_headers(
    headers: &[u8],
) -> Result<(u16, Option<String>, Option<usize>, bool), ProbeError> {
    let header_end = headers
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| ProbeError::Protocol("response headers are incomplete".to_string()))?;
    let text = std::str::from_utf8(&headers[..header_end])
        .map_err(|_| ProbeError::Protocol("response headers are not UTF-8".to_string()))?;
    let mut lines = text.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| ProbeError::Protocol("response status line is missing".to_string()))?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| ProbeError::Protocol("response status code is missing".to_string()))?
        .parse::<u16>()
        .map_err(|_| ProbeError::Protocol("response status code is invalid".to_string()))?;
    let mut content_type = None;
    let mut content_length = None;
    let mut chunked = false;
    for line in lines {
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| ProbeError::Protocol("response header is malformed".to_string()))?;
        if name.eq_ignore_ascii_case("content-type") {
            content_type = Some(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("content-length") {
            content_length = Some(value.trim().parse::<usize>().map_err(|_| {
                ProbeError::Protocol("response content-length is invalid".to_string())
            })?);
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("chunked"))
        {
            chunked = true;
        }
    }

    Ok((status_code, content_type, content_length, chunked))
}

fn read_body_length<S: Read>(
    stream: &mut S,
    body: &mut Vec<u8>,
    content_length: usize,
    buffer: &mut [u8],
) -> Result<(), ProbeError> {
    while body.len() < content_length {
        let count = stream.read(buffer).map_err(map_io_error)?;
        if count == 0 {
            return Err(ProbeError::Protocol(
                "response body is incomplete".to_string(),
            ));
        }
        if body.len() + count > MAX_RESPONSE_BODY {
            return Err(ProbeError::Protocol(
                "response body is too large".to_string(),
            ));
        }
        body.extend_from_slice(&buffer[..count]);
    }
    Ok(())
}

fn read_body_to_end<S: Read>(
    stream: &mut S,
    body: &mut Vec<u8>,
    buffer: &mut [u8],
) -> Result<(), ProbeError> {
    loop {
        let count = stream.read(buffer).map_err(map_io_error)?;
        if count == 0 {
            return Ok(());
        }
        if body.len() + count > MAX_RESPONSE_BODY {
            return Err(ProbeError::Protocol(
                "response body is too large".to_string(),
            ));
        }
        body.extend_from_slice(&buffer[..count]);
    }
}

fn decode_chunked_body(body: &[u8]) -> Result<Vec<u8>, ProbeError> {
    let mut decoded = Vec::new();
    let mut position = 0;
    loop {
        if position > body.len() {
            return Err(ProbeError::Protocol("chunk size is incomplete".to_string()));
        }
        let line_end = body[position..]
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| ProbeError::Protocol("chunk size is incomplete".to_string()))?
            + position;
        let size_text = std::str::from_utf8(&body[position..line_end])
            .map_err(|_| ProbeError::Protocol("chunk size is invalid".to_string()))?
            .split(';')
            .next()
            .unwrap_or_default()
            .trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| ProbeError::Protocol("chunk size is invalid".to_string()))?;
        position = line_end + 2;
        if size == 0 {
            return Ok(decoded);
        }
        if size > MAX_RESPONSE_BODY || decoded.len() + size > MAX_RESPONSE_BODY {
            return Err(ProbeError::Protocol(
                "response body is too large".to_string(),
            ));
        }
        let data_end = position
            .checked_add(size)
            .ok_or_else(|| ProbeError::Protocol("chunk body is too large".to_string()))?;
        let trailer_end = data_end
            .checked_add(2)
            .ok_or_else(|| ProbeError::Protocol("chunk body is too large".to_string()))?;
        if body.len() < trailer_end || &body[data_end..trailer_end] != b"\r\n" {
            return Err(ProbeError::Protocol("chunk body is incomplete".to_string()));
        }
        decoded.extend_from_slice(&body[position..data_end]);
        position = trailer_end;
    }
}

fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

fn key_reference(provider: &crate::config::Provider) -> Option<String> {
    provider
        .key
        .strip_prefix("env:")
        .or_else(|| provider.key.strip_prefix("file:"))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

fn resolve_key(name: &str, sources: &KeySources<'_>) -> Option<ResolvedKey> {
    if let Some(directory) = sources.keys_dir {
        let path = directory.join(name);
        if let Ok(value) = std::fs::read_to_string(path) {
            if !value.is_empty() {
                return Some(ResolvedKey {
                    value,
                    source: "key file",
                });
            }
        }
    }

    if let Some(root) = sources.dsh_root {
        if let Some(value) = read_dsh_credential(&root.join(".credentials.yaml"), name) {
            return Some(ResolvedKey {
                value,
                source: ".credentials.yaml",
            });
        }
        if let Some(value) = read_dotenv_value(&root.join(".env"), name) {
            return Some(ResolvedKey {
                value,
                source: "dsh .env",
            });
        }
    }

    sources
        .environment
        .get(name)
        .filter(|value| !value.is_empty())
        .map(|value| ResolvedKey {
            value: value.clone(),
            source: "process environment",
        })
}

fn read_dsh_credential(path: &Path, name: &str) -> Option<String> {
    let contents = std::fs::read_to_string(path).ok()?;
    let document: YamlValue = serde_yaml::from_str(&contents).ok()?;
    let refs = document
        .as_mapping()?
        .get(YamlValue::String("refs".to_string()))?
        .as_mapping()?;
    let value = refs.get(YamlValue::String(name.to_string()))?;
    value
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            value
                .as_mapping()?
                .get(YamlValue::String("value".to_string()))?
                .as_str()
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
}

fn read_dotenv_value(path: &Path, name: &str) -> Option<String> {
    let contents = std::fs::read_to_string(path).ok()?;
    contents.lines().rev().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        if key.trim() != name {
            return None;
        }
        let value = value.trim();
        let value = if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };
        (!value.is_empty()).then(|| value.to_string())
    })
}

fn auth_headers(api: &ApiKind, value: &str) -> Vec<(&'static str, String)> {
    match api {
        ApiKind::AnthropicMessages => vec![
            ("x-api-key", value.to_string()),
            ("anthropic-version", "2023-06-01".to_string()),
        ],
        ApiKind::OpenaiCompletions | ApiKind::OpenaiResponses => {
            vec![("Authorization", format!("Bearer {value}"))]
        }
    }
}

fn models_url_for(provider: &crate::config::Provider, base_url: &str) -> String {
    let (base_url, query) = base_url.split_once('?').unwrap_or((base_url, ""));
    let mut base = base_url.trim_end_matches('/').to_string();
    if matches!(provider.api, Some(ApiKind::AnthropicMessages))
        && !base.rsplit('/').next().is_some_and(|part| {
            part.strip_prefix('v').is_some_and(|version| {
                !version.is_empty() && version.chars().all(|c| c.is_ascii_digit())
            })
        })
    {
        base.push_str("/v1");
    }
    if !query.is_empty() {
        base.push('?');
        base.push_str(query);
    }
    models_url(&base)
}

fn classify_response(
    provider_id: &str,
    target: Option<&str>,
    key_name: Option<String>,
    key_source: &'static str,
    response: ProbeResponse,
) -> EndpointResult {
    let auth_error = response.status_code < 500 && body_looks_like_auth_error(&response.body);
    let (status, reachable, key_accepted, detail) = if response.status_code == 401
        || response.status_code == 403
        || (response.status_code != 404 && auth_error)
    {
        (
            ProbeStatus::BadKey,
            Some(true),
            Some(false),
            "API key rejected".to_string(),
        )
    } else if response.status_code == 404 {
        (
            ProbeStatus::NoEndpoint,
            Some(true),
            None,
            "endpoint is not implemented".to_string(),
        )
    } else if !(200..300).contains(&response.status_code) {
        (
            ProbeStatus::HttpError,
            Some(true),
            None,
            "HTTP endpoint returned an error".to_string(),
        )
    } else if response
        .content_type
        .as_deref()
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/html"))
    {
        (
            ProbeStatus::NoEndpoint,
            Some(true),
            None,
            "HTML response".to_string(),
        )
    } else {
        match model_count(&response.body) {
            Some(count) => (
                ProbeStatus::Accepted,
                Some(true),
                Some(true),
                format!("API key accepted; {count} models"),
            ),
            None => (
                ProbeStatus::NoEndpoint,
                Some(true),
                None,
                "JSON response has no model array".to_string(),
            ),
        }
    };

    EndpointResult {
        provider_id: provider_id.to_string(),
        target: target.map(str::to_string),
        key_name,
        key_source: Some(key_source),
        status,
        reachable,
        key_accepted,
        http_status: Some(response.status_code),
        detail,
        stream_complete: None,
    }
}

fn body_looks_like_auth_error(body: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&body[..body.len().min(1024)]).to_ascii_lowercase();
    [
        "api key",
        "apikey",
        "api_key",
        "api-key",
        "unauthorized",
        "invalid key",
        "invalid token",
        "invalid_token",
        "credential",
        "authentication",
        "forbidden",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

fn model_count(body: &[u8]) -> Option<usize> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let list = value
        .as_array()
        .or_else(|| value.get("data").and_then(serde_json::Value::as_array))
        .or_else(|| value.get("models").and_then(serde_json::Value::as_array))?;
    Some(
        list.iter()
            .filter(|item| {
                item.is_string() || item.get("id").and_then(serde_json::Value::as_str).is_some()
            })
            .count(),
    )
}

fn map_io_error(error: std::io::Error) -> ProbeError {
    if matches!(
        error.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        ProbeError::Timeout
    } else if error.kind() == std::io::ErrorKind::InvalidData {
        ProbeError::Tls(error.to_string())
    } else {
        ProbeError::Connection(error.to_string())
    }
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidUrl(detail) => write!(formatter, "invalid URL: {detail}"),
            Self::InvalidHeader => formatter.write_str("invalid HTTP header"),
            Self::UnsupportedScheme(scheme) => {
                write!(formatter, "unsupported URL scheme: {scheme}")
            }
            Self::Timeout => formatter.write_str("timeout"),
            Self::Connection(detail) => write!(formatter, "connection error: {detail}"),
            Self::Protocol(detail) => write!(formatter, "protocol error: {detail}"),
            Self::Tls(detail) => write!(formatter, "TLS error: {detail}"),
        }
    }
}

impl std::error::Error for ProbeError {}

#[cfg(test)]
mod tests {
    use super::{
        KeySources, ParsedUrl, ProbeClient, ProbeError, ProbeResponse, ProbeStatus,
        ProbeStreamResponse, TcpProbeClient, fetch_provider_models, models_url, probe_manifest,
        probe_manifest_deep, resolve_key,
    };
    use crate::config::{ApiKind, Manifest};
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[derive(Clone)]
    struct FakeClient {
        urls: Arc<Mutex<Vec<String>>>,
        headers: Arc<Mutex<Vec<Vec<(String, String)>>>>,
        result: Result<ProbeResponse, ProbeError>,
    }

    #[derive(Clone)]
    struct DeepFakeClient {
        stream_requests: Arc<Mutex<Vec<(String, String)>>>,
        stream_response: Result<ProbeStreamResponse, ProbeError>,
    }

    impl ProbeClient for DeepFakeClient {
        fn get(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
            _timeout: Duration,
        ) -> Result<ProbeResponse, ProbeError> {
            Ok(ProbeResponse {
                status_code: 200,
                content_type: Some("application/json".to_string()),
                body: br#"{"data":[{"id":"placeholder-model"}]}"#.to_vec(),
            })
        }

        fn post_stream(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
            body: &str,
            _completion_marker: &str,
            _timeout: Duration,
        ) -> Result<ProbeStreamResponse, ProbeError> {
            self.stream_requests
                .lock()
                .expect("stream request lock should not be poisoned")
                .push((url.to_string(), body.to_string()));
            self.stream_response.clone()
        }
    }

    impl ProbeClient for FakeClient {
        fn get(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            _timeout: Duration,
        ) -> Result<ProbeResponse, ProbeError> {
            self.urls
                .lock()
                .expect("URL list lock should not be poisoned")
                .push(url.to_string());
            self.headers
                .lock()
                .expect("header list lock should not be poisoned")
                .push(
                    headers
                        .iter()
                        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                        .collect(),
                );
            self.result.clone()
        }
    }

    fn sample_manifest() -> Manifest {
        Manifest::from_yaml(
            r#"
version: 1
providers:
  sample:
    key: env:PLACEHOLDER_API_KEY
    targets: [opencode, dsh]
    api: openai-completions
    baseURL: http://127.0.0.1:8080/v1
    baseURLByTarget:
      dsh: http://127.0.0.1:8081/custom/
    models:
      - id: placeholder-model
        name: Placeholder Model
"#,
        )
        .expect("manifest should parse")
    }

    #[test]
    fn constructs_models_url_without_losing_target_query() {
        assert_eq!(
            models_url("http://127.0.0.1:9000/v1/?version=1"),
            "http://127.0.0.1:9000/v1/models?version=1"
        );
        assert_eq!(
            models_url("http://127.0.0.1:9000/"),
            "http://127.0.0.1:9000/models"
        );
    }

    #[test]
    fn selects_target_specific_endpoint_and_only_reports_status() {
        let urls = Arc::new(Mutex::new(Vec::new()));
        let headers = Arc::new(Mutex::new(Vec::new()));
        let client = FakeClient {
            urls: Arc::clone(&urls),
            headers: Arc::clone(&headers),
            result: Ok(ProbeResponse {
                status_code: 401,
                content_type: Some("application/json".to_string()),
                body: br#"{"error":"invalid api key"}"#.to_vec(),
            }),
        };
        let environment = BTreeMap::from([(
            "PLACEHOLDER_API_KEY".to_string(),
            "PLACEHOLDER_SECRET_VALUE".to_string(),
        )]);

        let results = probe_manifest(
            &sample_manifest(),
            Some("dsh"),
            &client,
            Duration::from_secs(1),
            KeySources {
                keys_dir: None,
                dsh_root: None,
                environment: &environment,
            },
        );

        assert_eq!(
            *urls.lock().expect("URL list lock should not be poisoned"),
            vec!["http://127.0.0.1:8081/custom/models"]
        );
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].target.as_deref(), Some("dsh"));
        assert_eq!(results[0].status, ProbeStatus::BadKey);
        assert_eq!(results[0].http_status, Some(401));
        assert_eq!(results[0].key_accepted, Some(false));
        assert_eq!(
            headers
                .lock()
                .expect("header list lock should not be poisoned")[0],
            vec![(
                "Authorization".to_string(),
                "Bearer PLACEHOLDER_SECRET_VALUE".to_string()
            )]
        );
        assert!(!format!("{:?}", results).contains("PLACEHOLDER_SECRET_VALUE"));
    }

    #[test]
    fn returns_one_probe_result_for_each_target() {
        let urls = Arc::new(Mutex::new(Vec::new()));
        let headers = Arc::new(Mutex::new(Vec::new()));
        let client = FakeClient {
            urls: Arc::clone(&urls),
            headers,
            result: Ok(ProbeResponse {
                status_code: 200,
                content_type: None,
                body: br#"{"data":[{"id":"placeholder-model"}]}"#.to_vec(),
            }),
        };
        let environment = BTreeMap::from([(
            "PLACEHOLDER_API_KEY".to_string(),
            "PLACEHOLDER_SECRET_VALUE".to_string(),
        )]);

        let results = probe_manifest(
            &sample_manifest(),
            None,
            &client,
            Duration::from_secs(1),
            KeySources {
                keys_dir: None,
                dsh_root: None,
                environment: &environment,
            },
        );

        assert_eq!(results.len(), 2);
        assert_eq!(results[0].target.as_deref(), Some("opencode"));
        assert_eq!(results[1].target.as_deref(), Some("dsh"));
        assert!(
            results
                .iter()
                .all(|result| result.status == ProbeStatus::Accepted)
        );
        assert!(
            results
                .iter()
                .all(|result| result.key_accepted == Some(true))
        );
    }

    #[test]
    fn fetches_and_deduplicates_models_from_target_specific_endpoint() {
        let urls = Arc::new(Mutex::new(Vec::new()));
        let headers = Arc::new(Mutex::new(Vec::new()));
        let client = FakeClient {
            urls: Arc::clone(&urls),
            headers: Arc::clone(&headers),
            result: Ok(ProbeResponse {
                status_code: 200,
                content_type: Some("application/json".to_string()),
                body: br#"{"data":[{"id":"model-a","display_name":"Model A"},{"id":"model-a","name":"Duplicate"},{"id":"model-b"},"model-c",{}, {"id":""}]}"#.to_vec(),
            }),
        };
        let environment = BTreeMap::from([(
            "PLACEHOLDER_API_KEY".to_string(),
            "PLACEHOLDER_SECRET_VALUE".to_string(),
        )]);
        let manifest = sample_manifest();
        let provider = manifest
            .providers
            .get("sample")
            .expect("sample provider should exist");

        let models = fetch_provider_models(
            provider,
            Some("dsh"),
            &client,
            Duration::from_secs(1),
            KeySources {
                keys_dir: None,
                dsh_root: None,
                environment: &environment,
            },
        )
        .expect("fixture model response should parse");

        assert_eq!(models.len(), 3);
        assert_eq!(models[0].id, "model-a");
        assert_eq!(models[0].name, "Model A");
        assert_eq!(models[1].id, "model-b");
        assert_eq!(models[1].name, "model-b");
        assert_eq!(models[2].id, "model-c");
        assert_eq!(models[2].name, "model-c");
        assert_eq!(
            *urls.lock().expect("URL list lock should not be poisoned"),
            vec!["http://127.0.0.1:8081/custom/models"]
        );
        assert_eq!(
            headers
                .lock()
                .expect("header list lock should not be poisoned")[0],
            vec![(
                "Authorization".to_string(),
                "Bearer PLACEHOLDER_SECRET_VALUE".to_string()
            )]
        );
    }

    #[test]
    fn model_fetch_reports_http_and_invalid_response_errors_without_secret_values() {
        let environment = BTreeMap::from([(
            "PLACEHOLDER_API_KEY".to_string(),
            "PLACEHOLDER_SECRET_VALUE".to_string(),
        )]);
        let manifest = sample_manifest();
        let provider = manifest
            .providers
            .get("sample")
            .expect("sample provider should exist");

        for (status_code, body, expected_error) in [
            (401, br#"{"error":"unauthorized"}"#.as_slice(), "HTTP 401"),
            (200, b"not-json".as_slice(), "invalid JSON"),
            (200, br#"{"data":[]}"#.as_slice(), "empty model list"),
        ] {
            let client = FakeClient {
                urls: Arc::new(Mutex::new(Vec::new())),
                headers: Arc::new(Mutex::new(Vec::new())),
                result: Ok(ProbeResponse {
                    status_code,
                    content_type: Some("application/json".to_string()),
                    body: body.to_vec(),
                }),
            };
            let error = fetch_provider_models(
                provider,
                Some("opencode"),
                &client,
                Duration::from_secs(1),
                KeySources {
                    keys_dir: None,
                    dsh_root: None,
                    environment: &environment,
                },
            )
            .expect_err("invalid fixture response should be rejected");

            assert!(error.contains(expected_error), "unexpected error: {error}");
            assert!(!error.contains("PLACEHOLDER_SECRET_VALUE"));
        }
    }

    #[test]
    fn anthropic_probe_uses_its_auth_headers_and_versioned_models_endpoint() {
        let mut manifest = sample_manifest();
        manifest
            .providers
            .get_mut("sample")
            .expect("provider should exist")
            .api = Some(ApiKind::AnthropicMessages);
        let urls = Arc::new(Mutex::new(Vec::new()));
        let headers = Arc::new(Mutex::new(Vec::new()));
        let client = FakeClient {
            urls: Arc::clone(&urls),
            headers: Arc::clone(&headers),
            result: Ok(ProbeResponse {
                status_code: 200,
                content_type: Some("application/json".to_string()),
                body: br#"{"data":[{"id":"placeholder-model"}]}"#.to_vec(),
            }),
        };
        let environment = BTreeMap::from([(
            "PLACEHOLDER_API_KEY".to_string(),
            "PLACEHOLDER_SECRET_VALUE".to_string(),
        )]);

        let results = probe_manifest(
            &manifest,
            Some("dsh"),
            &client,
            Duration::from_secs(1),
            KeySources {
                keys_dir: None,
                dsh_root: None,
                environment: &environment,
            },
        );

        assert_eq!(
            urls.lock().expect("URL list lock should not be poisoned")[0],
            "http://127.0.0.1:8081/custom/v1/models"
        );
        assert_eq!(
            headers
                .lock()
                .expect("header list lock should not be poisoned")[0],
            vec![
                (
                    "x-api-key".to_string(),
                    "PLACEHOLDER_SECRET_VALUE".to_string()
                ),
                ("anthropic-version".to_string(), "2023-06-01".to_string())
            ]
        );
        assert_eq!(results[0].key_accepted, Some(true));
    }

    #[test]
    fn missing_key_skips_the_request_entirely() {
        let urls = Arc::new(Mutex::new(Vec::new()));
        let client = FakeClient {
            urls: Arc::clone(&urls),
            headers: Arc::new(Mutex::new(Vec::new())),
            result: Ok(ProbeResponse {
                status_code: 200,
                content_type: Some("application/json".to_string()),
                body: br#"{"data":[]}"#.to_vec(),
            }),
        };
        let environment = BTreeMap::new();

        let results = probe_manifest(
            &sample_manifest(),
            Some("opencode"),
            &client,
            Duration::from_secs(1),
            KeySources {
                keys_dir: None,
                dsh_root: None,
                environment: &environment,
            },
        );

        assert_eq!(results[0].status, ProbeStatus::MissingKey);
        assert_eq!(results[0].key_accepted, None);
        assert!(
            urls.lock()
                .expect("URL list lock should not be poisoned")
                .is_empty()
        );
    }

    #[test]
    fn deep_probe_accepts_complete_openai_stream() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let client = DeepFakeClient {
            stream_requests: Arc::clone(&requests),
            stream_response: Ok(ProbeStreamResponse {
                status_code: 200,
                content_type: Some("text/event-stream".to_string()),
                body: b"data: delta\n\ndata: [DONE]\n\n".to_vec(),
                complete: true,
            }),
        };
        let environment = BTreeMap::from([(
            "PLACEHOLDER_API_KEY".to_string(),
            "PLACEHOLDER_SECRET_VALUE".to_string(),
        )]);

        let results = probe_manifest_deep(
            &sample_manifest(),
            Some("opencode"),
            &client,
            Duration::from_secs(1),
            KeySources {
                keys_dir: None,
                dsh_root: None,
                environment: &environment,
            },
        );

        let requests = requests
            .lock()
            .expect("stream request lock should not be poisoned");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].0, "http://127.0.0.1:8080/v1/chat/completions");
        assert!(requests[0].1.contains("\"stream\":true"));
        assert_eq!(results[0].status, ProbeStatus::Accepted);
        assert_eq!(results[0].stream_complete, Some(true));
        assert_eq!(results[0].key_accepted, Some(true));
    }

    #[test]
    fn deep_probe_classifies_anthropic_cut_and_uses_messages_request() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let client = DeepFakeClient {
            stream_requests: Arc::clone(&requests),
            stream_response: Ok(ProbeStreamResponse {
                status_code: 200,
                content_type: Some("text/event-stream".to_string()),
                body: b"event: content_block_delta\ndata: {}\n".to_vec(),
                complete: false,
            }),
        };
        let mut manifest = sample_manifest();
        manifest
            .providers
            .get_mut("sample")
            .expect("provider should exist")
            .api = Some(ApiKind::AnthropicMessages);
        let environment = BTreeMap::from([(
            "PLACEHOLDER_API_KEY".to_string(),
            "PLACEHOLDER_SECRET_VALUE".to_string(),
        )]);

        let results = probe_manifest_deep(
            &manifest,
            Some("dsh"),
            &client,
            Duration::from_secs(1),
            KeySources {
                keys_dir: None,
                dsh_root: None,
                environment: &environment,
            },
        );

        let requests = requests
            .lock()
            .expect("stream request lock should not be poisoned");
        assert_eq!(requests[0].0, "http://127.0.0.1:8081/custom/v1/messages");
        assert!(requests[0].1.contains("\"max_tokens\":16"));
        assert_eq!(results[0].status, ProbeStatus::StreamCut);
        assert_eq!(results[0].stream_complete, Some(false));
        assert_eq!(results[0].key_accepted, Some(true));
    }

    #[test]
    fn deep_probe_builds_openai_responses_request() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let client = DeepFakeClient {
            stream_requests: Arc::clone(&requests),
            stream_response: Ok(ProbeStreamResponse {
                status_code: 400,
                content_type: Some("application/json".to_string()),
                body: br#"{"error":"invalid request"}"#.to_vec(),
                complete: false,
            }),
        };
        let mut manifest = sample_manifest();
        manifest
            .providers
            .get_mut("sample")
            .expect("provider should exist")
            .api = Some(ApiKind::OpenaiResponses);
        let environment = BTreeMap::from([(
            "PLACEHOLDER_API_KEY".to_string(),
            "PLACEHOLDER_SECRET_VALUE".to_string(),
        )]);

        let results = probe_manifest_deep(
            &manifest,
            Some("opencode"),
            &client,
            Duration::from_secs(1),
            KeySources {
                keys_dir: None,
                dsh_root: None,
                environment: &environment,
            },
        );

        let requests = requests
            .lock()
            .expect("stream request lock should not be poisoned");
        assert_eq!(requests[0].0, "http://127.0.0.1:8080/v1/responses");
        assert!(requests[0].1.contains("\"max_output_tokens\":16"));
        assert_eq!(results[0].status, ProbeStatus::Accepted);
        assert_eq!(results[0].key_accepted, Some(true));
    }

    #[test]
    fn tcp_stream_probe_returns_immediately_after_completion_marker() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("local listener should bind");
        let address = listener
            .local_addr()
            .expect("listener address should be available");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("stream client should connect");
            let request = read_request(&mut stream);
            assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"));
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 4096\r\n\r\ndata: [DONE]\n\n",
                )
                .expect("partial stream response should be written");
            let mut byte = [0_u8; 1];
            assert_eq!(
                stream
                    .read(&mut byte)
                    .expect("client close should be observed"),
                0,
                "client should stop reading once the completion marker arrives"
            );
        });

        let response = TcpProbeClient::default()
            .post_stream(
                &format!("http://{address}/v1/chat/completions"),
                &[],
                r#"{"model":"placeholder-model","stream":true}"#,
                "[DONE]",
                Duration::from_secs(2),
            )
            .expect("stream response should be classified");
        server.join().expect("local stream server should finish");

        assert_eq!(response.status_code, 200);
        assert!(response.complete);
        assert!(String::from_utf8_lossy(&response.body).contains("[DONE]"));
    }

    #[test]
    fn https_probe_uses_tls_and_accepts_an_injected_test_root() {
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
            .expect("test certificate should be generated");
        let certificate_der = certified.cert.der().to_vec();
        let private_key =
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der()));
        #[allow(deprecated)]
        let server_config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(certificate_der.clone())],
                private_key,
            )
            .expect("test server TLS config should be valid");
        let server_config = Arc::new(server_config);
        let listener = TcpListener::bind("localhost:0").expect("local TLS listener should bind");
        let address = listener
            .local_addr()
            .expect("listener address should be available");
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("TLS client should connect");
            let connection = rustls::ServerConnection::new(server_config)
                .expect("test server connection should be created");
            let mut stream = rustls::StreamOwned::new(connection, stream);
            let request = read_request(&mut stream);
            assert!(request.starts_with("GET /v1/models HTTP/1.1\r\n"));
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"data\":[]}",
                )
                .expect("TLS response should be written");
        });

        let response = TcpProbeClient::with_root_certificate(certificate_der).get(
            &format!("https://localhost:{}/v1/models", address.port()),
            &[],
            Duration::from_secs(2),
        );
        server.join().expect("TLS server should finish");
        let response = response.expect("trusted local HTTPS response should be parsed");
        assert_eq!(response.status_code, 200);
        assert_eq!(response.body, br#"{"data":[]}"#);
    }

    #[test]
    fn https_probe_rejects_an_untrusted_certificate() {
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
            .expect("test certificate should be generated");
        let certificate_der = certified.cert.der().to_vec();
        let private_key =
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der()));
        #[allow(deprecated)]
        let server_config = Arc::new(
            rustls::ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(vec![CertificateDer::from(certificate_der)], private_key)
                .expect("test server TLS config should be valid"),
        );
        let listener = TcpListener::bind("localhost:0").expect("local TLS listener should bind");
        let address = listener
            .local_addr()
            .expect("listener address should be available");
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("TLS client should connect");
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("test server read timeout should be configured");
            let connection = rustls::ServerConnection::new(server_config)
                .expect("test server connection should be created");
            let mut stream = rustls::StreamOwned::new(connection, stream);
            let mut request = [0_u8; 1];
            let _ = stream.read(&mut request);
        });

        let result = TcpProbeClient::default().get(
            &format!("https://localhost:{}/v1/models", address.port()),
            &[],
            Duration::from_secs(2),
        );
        server.join().expect("TLS server should finish");
        assert!(matches!(result, Err(ProbeError::Tls(_))));
    }

    #[test]
    fn key_resolution_obeys_local_source_precedence() {
        let root = std::env::temp_dir().join(format!(
            "llm-config-rs-probe-sources-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock should be after Unix epoch")
                .as_nanos()
        ));
        let keys_dir = root.join("keys");
        let dsh_root = root.join("dsh");
        std::fs::create_dir_all(&keys_dir).expect("keys directory should be created");
        std::fs::create_dir_all(&dsh_root).expect("dsh directory should be created");
        let key_file = keys_dir.join("TEST_KEY");
        let credentials = dsh_root.join(".credentials.yaml");
        let dotenv = dsh_root.join(".env");
        std::fs::write(&key_file, "PLACEHOLDER_KEY_FILE_VALUE")
            .expect("key file should be written");
        std::fs::write(
            &credentials,
            "refs:\n  TEST_KEY: PLACEHOLDER_CREDENTIAL_VALUE\n",
        )
        .expect("credentials file should be written");
        std::fs::write(&dotenv, "TEST_KEY=PLACEHOLDER_DOTENV_VALUE\n")
            .expect("dsh dotenv should be written");
        let environment =
            BTreeMap::from([("TEST_KEY".to_string(), "PLACEHOLDER_ENV_VALUE".to_string())]);
        let sources = KeySources {
            keys_dir: Some(&keys_dir),
            dsh_root: Some(&dsh_root),
            environment: &environment,
        };

        let key = resolve_key("TEST_KEY", &sources).expect("key file should be selected first");
        assert_eq!(key.source, "key file");
        assert_eq!(key.value, "PLACEHOLDER_KEY_FILE_VALUE");
        std::fs::remove_file(&key_file).expect("key file should be removed");
        let key = resolve_key("TEST_KEY", &sources).expect("credentials should be selected next");
        assert_eq!(key.source, ".credentials.yaml");
        std::fs::remove_file(&credentials).expect("credentials should be removed");
        let key = resolve_key("TEST_KEY", &sources).expect("dsh dotenv should be selected next");
        assert_eq!(key.source, "dsh .env");
        std::fs::remove_file(&dotenv).expect("dsh dotenv should be removed");
        let key =
            resolve_key("TEST_KEY", &sources).expect("process environment should be fallback");
        assert_eq!(key.source, "process environment");

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn parses_local_http_response_without_decoding_the_body() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("local listener should bind");
        let address = listener
            .local_addr()
            .expect("listener address should be available");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("client should connect");
            let request = read_request(&mut stream);
            assert!(request.starts_with("GET /v1/models HTTP/1.1\r\n"));
            assert!(!request.to_ascii_lowercase().contains("authorization:"));
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Type: text/html\r\nContent-Length: 1\r\n\r\n\xff",
                )
                .expect("response should be written");
        });

        let response = TcpProbeClient::default()
            .get(
                &format!("http://{address}/v1/models"),
                &[],
                Duration::from_secs(2),
            )
            .expect("local HTTP response should be parsed");
        server.join().expect("local server should finish");

        assert_eq!(response.status_code, 404);
        assert_eq!(response.content_type.as_deref(), Some("text/html"));
        assert_eq!(response.body, vec![0xff]);
    }

    #[test]
    fn rejects_request_injection_and_user_info_urls() {
        assert!(matches!(
            ParsedUrl::parse("http://127.0.0.1/v1\r\nX-Injected: yes"),
            Err(ProbeError::InvalidUrl(_))
        ));
        assert!(matches!(
            ParsedUrl::parse("http://user@127.0.0.1/v1"),
            Err(ProbeError::InvalidUrl(_))
        ));
    }

    fn read_request<S: Read>(stream: &mut S) -> String {
        let mut request = Vec::new();
        let mut buffer = [0_u8; 128];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let count = stream.read(&mut buffer).expect("request should be read");
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
        }
        String::from_utf8(request).expect("HTTP request should be UTF-8")
    }
}
