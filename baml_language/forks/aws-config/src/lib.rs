// Docs reference AWS env-var and JSON field names (AWS_REGION, AccessKeyId,
// credential_process, etc.) that read fine without backticks.
#![allow(clippy::doc_markdown)]

//! A slim AWS credential and region resolver.
//!
//! Replaces `aws-config` for BAML's use case. All IO (environment variables,
//! file reads, HTTP, and subprocess execution for `credential_process`) is
//! routed through the [`CredentialIo`] trait so the host can sandbox it.
//!
//! [`resolve_credentials`] walks the standard AWS provider chain in order:
//! environment → shared profile (static creds / `credential_process` / SSO) →
//! ECS container endpoint → EC2 IMDS. [`resolve_region`] checks `AWS_REGION`,
//! then `AWS_DEFAULT_REGION`, then the active profile's `region` key.

use std::collections::HashMap;

use async_trait::async_trait;
pub use aws_sigv4::Credentials;

mod ini;
mod profile;
mod providers;

pub use ini::IniFile;

// ---------------------------------------------------------------------------
// IO abstraction
// ---------------------------------------------------------------------------

/// Result of an HTTP request made during credential resolution.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// Output of a subprocess run for `credential_process`.
#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub status: i32,
    pub stdout: String,
}

/// Errors surfaced by the resolver.
#[derive(Debug, Clone)]
pub enum ConfigError {
    /// No provider in the chain produced credentials.
    NoCredentials(String),
    /// An IO operation failed.
    Io(String),
    /// A credential payload could not be parsed.
    Parse(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::NoCredentials(m) => write!(f, "no AWS credentials found: {m}"),
            ConfigError::Io(m) => write!(f, "AWS config IO error: {m}"),
            ConfigError::Parse(m) => write!(f, "AWS credential parse error: {m}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Async IO operations the resolver needs. Implemented by the host (e.g. by
/// delegating to a sandboxed runtime). Method semantics mirror the AWS SDK's
/// default environment/filesystem/HTTP behavior.
#[async_trait]
pub trait CredentialIo: Send + Sync {
    /// Read an environment variable. Returns `None` if unset.
    async fn env(&self, key: &str) -> Option<String>;

    /// Read a file to a string. Returns `None` if it cannot be read.
    async fn read_file(&self, path: &str) -> Option<String>;

    /// Perform an HTTP request. `headers` are extra request headers.
    async fn http(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<HttpResponse, ConfigError>;

    /// Run a subprocess for `credential_process`. The default returns an error,
    /// disabling `credential_process` support unless the host overrides it.
    async fn run_command(&self, _command: &str) -> Result<CommandOutput, ConfigError> {
        Err(ConfigError::Io(
            "credential_process is not supported by this runtime".into(),
        ))
    }
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

/// Resolve the AWS region: `AWS_REGION`, then `AWS_DEFAULT_REGION`, then the
/// active profile's `region` key. `profile_override` corresponds to the
/// client's explicit `profile` option (else `AWS_PROFILE`, else `default`).
pub async fn resolve_region(
    io: &dyn CredentialIo,
    profile_override: Option<&str>,
) -> Option<String> {
    if let Some(r) = io.env("AWS_REGION").await.filter(|s| !s.is_empty()) {
        return Some(r);
    }
    if let Some(r) = io
        .env("AWS_DEFAULT_REGION")
        .await
        .filter(|s| !s.is_empty())
    {
        return Some(r);
    }

    let profiles = profile::load_profiles(io).await;
    let name = profile::active_profile_name(io, profile_override).await;
    profiles
        .get(&name)
        .and_then(|p| p.get("region"))
        .filter(|s| !s.is_empty())
        .cloned()
}

/// Resolve AWS credentials by walking the default provider chain.
pub async fn resolve_credentials(
    io: &dyn CredentialIo,
    profile_override: Option<&str>,
) -> Result<Credentials, ConfigError> {
    let mut tried: Vec<String> = Vec::new();

    // 1. Environment variables.
    if let Some(creds) = providers::from_env(io).await {
        return Ok(creds);
    }
    tried.push("environment".into());

    // 2. Shared profile: static creds, then credential_process, then SSO.
    match providers::from_profile(io, profile_override).await {
        Ok(Some(creds)) => return Ok(creds),
        Ok(None) => {}
        Err(e) => return Err(e),
    }
    tried.push("profile".into());

    // 3. ECS / container endpoint.
    match providers::from_container(io).await {
        Ok(Some(creds)) => return Ok(creds),
        Ok(None) => {}
        Err(e) => return Err(e),
    }
    tried.push("container".into());

    // 4. EC2 instance metadata (IMDS).
    match providers::from_imds(io).await {
        Ok(Some(creds)) => return Ok(creds),
        Ok(None) => {}
        Err(e) => return Err(e),
    }
    tried.push("imds".into());

    Err(ConfigError::NoCredentials(format!(
        "tried: {}",
        tried.join(", ")
    )))
}

/// Parse a JSON credential payload shared by the container, IMDS, and
/// `credential_process` providers. Accepts both the PascalCase spelling
/// (`AccessKeyId`, `Token`) and the camelCase spelling (`accessKeyId`,
/// `sessionToken`), matching the AWS SDK's case-insensitive handling.
pub(crate) fn credentials_from_json(body: &str) -> Result<Credentials, ConfigError> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| ConfigError::Parse(format!("invalid credential JSON: {e}")))?;
    credentials_from_value(&value)
}

/// Like [`credentials_from_json`] but from an already-parsed object (used for
/// the nested `roleCredentials` object in SSO responses).
pub(crate) fn credentials_from_value(value: &serde_json::Value) -> Result<Credentials, ConfigError> {
    let pick = |keys: &[&str]| -> Option<String> {
        keys.iter()
            .find_map(|k| value.get(*k).and_then(|v| v.as_str()))
            .map(ToString::to_string)
    };

    let access_key_id = pick(&["AccessKeyId", "accessKeyId"])
        .ok_or_else(|| ConfigError::Parse("missing AccessKeyId".into()))?;
    let secret_access_key = pick(&["SecretAccessKey", "secretAccessKey"])
        .ok_or_else(|| ConfigError::Parse("missing SecretAccessKey".into()))?;
    let token = pick(&["Token", "SessionToken", "sessionToken"]);

    Ok(Credentials::new(access_key_id, secret_access_key, token))
}

// Shared profile-map type used across modules.
pub(crate) type Profiles = HashMap<String, HashMap<String, String>>;
