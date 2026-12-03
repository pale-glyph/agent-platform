use async_trait::async_trait;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{env, sync::Arc, time::Duration};

const ACCOUNT: &str = "/var/run/secrets/kubernetes.io/serviceaccount";
type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    cpu: String,
    memory: String,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AgentNamespace {
    name: String,
    resource_limits: Limits,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    name: String,
    namespace: String,
    display_name: String,
    created_at: Option<String>,
    agent_namespaces: Vec<AgentNamespace>,
}
#[derive(Deserialize)]
struct KubeProject {
    metadata: Metadata,
    spec: Spec,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    name: String,
    namespace: String,
    creation_timestamp: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spec {
    name: String,
    #[serde(default)]
    agent_namespaces: Vec<AgentNamespace>,
}
impl From<KubeProject> for Project {
    fn from(p: KubeProject) -> Self {
        Self {
            name: p.metadata.name,
            namespace: p.metadata.namespace,
            display_name: p.spec.name,
            created_at: p.metadata.creation_timestamp,
            agent_namespaces: p.spec.agent_namespaces,
        }
    }
}
#[derive(Deserialize)]
struct List {
    items: Vec<KubeProject>,
    metadata: ListMetadata,
}
#[derive(Deserialize)]
struct ListMetadata {
    #[serde(rename = "continue", default)]
    continuation: String,
}

#[async_trait]
pub trait ProjectSource: Send + Sync {
    async fn list(&self) -> Result<Vec<Project>, BoxError>;
    async fn get(&self, namespace: &str, name: &str) -> Result<Option<Project>, BoxError>;
}

pub struct KubernetesProjects;
impl KubernetesProjects {
    async fn client() -> Result<(reqwest::Client, String, String), BoxError> {
        let host = env::var("KUBERNETES_SERVICE_HOST")?;
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host
        };
        let port = env::var("KUBERNETES_SERVICE_PORT_HTTPS").unwrap_or_else(|_| "443".into());
        let ca = tokio::fs::read(format!("{ACCOUNT}/ca.crt")).await?;
        let token = tokio::fs::read_to_string(format!("{ACCOUNT}/token")).await?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .tls_built_in_root_certs(false)
            .add_root_certificate(reqwest::Certificate::from_pem(&ca)?)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok((
            client,
            format!("https://{host}:{port}"),
            token.trim().to_owned(),
        ))
    }
}
#[async_trait]
impl ProjectSource for KubernetesProjects {
    async fn list(&self) -> Result<Vec<Project>, BoxError> {
        let (client, base, token) = Self::client().await?;
        list_pages(&client, &base, &token).await
    }
    async fn get(&self, namespace: &str, name: &str) -> Result<Option<Project>, BoxError> {
        let (client, base, token) = Self::client().await?;
        get_project(&client, &base, &token, namespace, name).await
    }
}

async fn list_pages(
    client: &reqwest::Client,
    base: &str,
    token: &str,
) -> Result<Vec<Project>, BoxError> {
    let mut continuation = String::new();
    let mut projects = Vec::new();
    loop {
        let response = client
            .get(format!("{base}/apis/paleglyph.com/v1alpha1/projects"))
            .bearer_auth(token)
            .query(&[("limit", "200"), ("continue", continuation.as_str())])
            .send()
            .await?
            .error_for_status()?;
        let page: List = response.json().await?;
        projects.extend(page.items.into_iter().map(Project::from));
        if page.metadata.continuation.is_empty() {
            break;
        }
        continuation = page.metadata.continuation;
    }
    projects.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(projects)
}

async fn get_project(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    namespace: &str,
    name: &str,
) -> Result<Option<Project>, BoxError> {
    let response = client
        .get(format!(
            "{base}/apis/paleglyph.com/v1alpha1/namespaces/{namespace}/projects/{name}"
        ))
        .bearer_auth(token)
        .send()
        .await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(Some(
        response
            .error_for_status()?
            .json::<KubeProject>()
            .await?
            .into(),
    ))
}
#[derive(Clone)]
pub struct ProjectsState {
    source: Arc<dyn ProjectSource>,
}
impl ProjectsState {
    pub fn from_env() -> Self {
        Self {
            source: Arc::new(KubernetesProjects),
        }
    }
}
fn problem(status: StatusCode, title: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        Json(json!({"type":"about:blank","title":title,"status":status.as_u16()})),
    )
        .into_response()
}
async fn list(State(state): State<ProjectsState>) -> Response {
    match state.source.list().await {
        Ok(projects) => Json(json!({"items":projects})).into_response(),
        Err(_) => problem(StatusCode::SERVICE_UNAVAILABLE, "Projects unavailable"),
    }
}
fn dns_label(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 63
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}
fn dns_subdomain(value: &str) -> bool {
    value.len() <= 253 && value.split('.').all(dns_label)
}
async fn detail(
    State(state): State<ProjectsState>,
    Path((namespace, name)): Path<(String, String)>,
) -> Response {
    if !dns_label(&namespace) || !dns_subdomain(&name) {
        return problem(StatusCode::BAD_REQUEST, "Invalid project identifier");
    }
    match state.source.get(&namespace, &name).await {
        Ok(Some(project)) => Json(project).into_response(),
        Ok(None) => problem(StatusCode::NOT_FOUND, "Project not found"),
        Err(_) => problem(StatusCode::SERVICE_UNAVAILABLE, "Projects unavailable"),
    }
}
pub fn routes(state: ProjectsState) -> Router {
    Router::new()
        .route("/api/projects", get(list))
        .route("/api/projects/{namespace}/{name}", get(detail))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    struct Fake {
        fail: bool,
    }
    fn sample() -> Project {
        Project {
            name: "one".into(),
            namespace: "default".into(),
            display_name: "Project One".into(),
            created_at: None,
            agent_namespaces: vec![AgentNamespace {
                name: "worker".into(),
                resource_limits: Limits {
                    cpu: "2".into(),
                    memory: "4Gi".into(),
                },
            }],
        }
    }
    #[async_trait]
    impl ProjectSource for Fake {
        async fn list(&self) -> Result<Vec<Project>, BoxError> {
            if self.fail {
                Err("unavailable".into())
            } else {
                Ok(vec![sample()])
            }
        }
        async fn get(&self, namespace: &str, name: &str) -> Result<Option<Project>, BoxError> {
            if self.fail {
                Err("unavailable".into())
            } else {
                Ok((namespace == "default" && name == "one").then(sample))
            }
        }
    }
    fn router(fail: bool) -> Router {
        routes(ProjectsState {
            source: Arc::new(Fake { fail }),
        })
    }
    async fn request(router: Router, path: &str) -> Response {
        router
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }
    #[tokio::test]
    async fn lists_projects_and_returns_details_or_safe_errors() {
        let response = request(router(false), "/api/projects").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["items"][0]["displayName"], "Project One");
        assert_eq!(
            body["items"][0]["agentNamespaces"][0]["resourceLimits"]["memory"],
            "4Gi"
        );
        assert_eq!(
            request(router(false), "/api/projects/default/one")
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            request(router(false), "/api/projects/default/missing")
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(router(false), "/api/projects/default/INVALID")
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            request(router(true), "/api/projects").await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
    #[test]
    fn converts_kubernetes_resource_and_defaults_missing_namespaces() {
        let object: KubeProject = serde_json::from_value(json!({"metadata":{"name":"one","namespace":"default","creationTimestamp":"2026-01-01T00:00:00Z"},"spec":{"name":"Project One"}})).unwrap();
        let project = Project::from(object);
        assert_eq!(project.created_at.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert!(project.agent_namespaces.is_empty());
    }

    #[tokio::test]
    async fn kubernetes_client_reads_all_pages_and_handles_missing_projects() {
        use axum::{extract::Query, http::HeaderMap};
        use std::collections::HashMap;
        async fn list_page(
            headers: HeaderMap,
            Query(query): Query<HashMap<String, String>>,
        ) -> Json<serde_json::Value> {
            assert_eq!(headers[header::AUTHORIZATION], "Bearer test-token");
            assert_eq!(query.get("limit").map(String::as_str), Some("200"));
            if query.get("continue").is_none_or(String::is_empty) {
                Json(
                    json!({"items":[{"metadata":{"name":"z","namespace":"default"},"spec":{"name":"Z"}}],"metadata":{"continue":"next page"}}),
                )
            } else {
                assert_eq!(query.get("continue").map(String::as_str), Some("next page"));
                Json(
                    json!({"items":[{"metadata":{"name":"a","namespace":"default"},"spec":{"name":"A"}}],"metadata":{}}),
                )
            }
        }
        async fn get_one(
            headers: HeaderMap,
            Path((namespace, name)): Path<(String, String)>,
        ) -> Response {
            assert_eq!(headers[header::AUTHORIZATION], "Bearer test-token");
            if name == "missing" {
                return StatusCode::NOT_FOUND.into_response();
            }
            Json(json!({"metadata":{"name":name,"namespace":namespace},"spec":{"name":"Project"}}))
                .into_response()
        }
        let server = Router::new()
            .route("/apis/paleglyph.com/v1alpha1/projects", get(list_page))
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{namespace}/projects/{name}",
                get(get_one),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let client = reqwest::Client::new();
        let projects = list_pages(&client, &base, "test-token").await.unwrap();
        assert_eq!(
            projects.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["a", "z"]
        );
        assert!(
            get_project(&client, &base, "test-token", "default", "missing")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            get_project(&client, &base, "test-token", "default", "one")
                .await
                .unwrap()
                .unwrap()
                .namespace,
            "default"
        );
        task.abort();
    }
}
