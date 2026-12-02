mod reconciler;

use async_trait::async_trait;
use reconciler::{Api, Result, reconcile};
use reqwest::{Client, Method, StatusCode};
use serde_json::Value;
use std::{env, time::Duration};

const SERVICE_ACCOUNT: &str = "/var/run/secrets/kubernetes.io/serviceaccount";

struct KubernetesApi {
    client: Client,
    base: String,
}

impl KubernetesApi {
    async fn new() -> Result<Self> {
        let host = env::var("KUBERNETES_SERVICE_HOST")?;
        let port = env::var("KUBERNETES_SERVICE_PORT_HTTPS").unwrap_or_else(|_| "443".into());
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host
        };
        let ca = tokio::fs::read(format!("{SERVICE_ACCOUNT}/ca.crt")).await?;
        let client = Client::builder()
            .no_proxy()
            .tls_built_in_root_certs(false)
            .add_root_certificate(reqwest::Certificate::from_pem(&ca)?)
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            client,
            base: format!("https://{host}:{port}"),
        })
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        optional: bool,
    ) -> Result<Option<Value>> {
        // Projected service-account tokens rotate; read the token for every request.
        let token = tokio::fs::read_to_string(format!("{SERVICE_ACCOUNT}/token")).await?;
        let mut request = self
            .client
            .request(method.clone(), format!("{}{path}", self.base))
            .bearer_auth(token.trim());
        if let Some(body) = body {
            let content_type = if method == Method::PATCH {
                "application/merge-patch+json"
            } else {
                "application/json"
            };
            request = request
                .header(reqwest::header::CONTENT_TYPE, content_type)
                .body(serde_json::to_vec(&body)?);
        }
        let response = request.send().await?;
        if optional && response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = response.error_for_status()?;
        Ok(Some(response.json().await?))
    }
}

#[async_trait]
impl Api for KubernetesApi {
    async fn get(&self, path: &str, optional: bool) -> Result<Option<Value>> {
        self.send(Method::GET, path, None, optional).await
    }
    async fn post(&self, path: &str, body: Value) -> Result<()> {
        self.send(Method::POST, path, Some(body), false).await?;
        Ok(())
    }
    async fn patch(&self, path: &str, body: Value) -> Result<()> {
        self.send(Method::PATCH, path, Some(body), false).await?;
        Ok(())
    }
    async fn delete(&self, path: &str, body: Value) -> Result<()> {
        self.send(Method::DELETE, path, Some(body), true).await?;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let api = KubernetesApi::new().await?;
    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let shutdown = async {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler");
        tokio::select! { _ = shutdown => {}, _ = term.recv() => {} }
    };
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            _ = async {
                match api.get("/apis/paleglyph.com/v1alpha1/projects", false).await {
                    Ok(Some(list)) => {
                        if let Some(items) = list["items"].as_array() {
                            for project in items {
                                if let Err(error) = reconcile(&api, project).await { eprintln!("Project reconciliation failed: {error}"); }
                            }
                        } else { eprintln!("Project listing failed: missing items"); }
                    }
                    Ok(None) => eprintln!("Project listing failed: empty response"),
                    Err(error) => eprintln!("Project listing failed: {error}"),
                }
                tokio::time::sleep(Duration::from_secs(10)).await;
            } => {}
        }
    }
    Ok(())
}
