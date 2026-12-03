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
pub(crate) type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    name: String,
    display_name: String,
    created_at: Option<String>,
    agent_namespaces: Vec<AgentNamespace>,
    #[serde(skip)]
    pub(crate) uid: Option<String>,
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
    creation_timestamp: Option<String>,
    uid: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spec {
    name: String,
    #[serde(default)]
    agent_namespaces: Vec<AgentNamespace>,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AgentNamespace {
    name: String,
}
#[derive(Debug, Serialize)]
pub struct Member {
    name: String,
    role: String,
    health: Health,
}
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Health {
    Healthy,
    Unhealthy,
    Unknown,
}
#[derive(Debug, Serialize)]
pub struct NamespaceDetails {
    name: String,
    agents: Option<Vec<Member>>,
    services: Option<Vec<Member>>,
}
pub enum NamespaceLookup {
    Found(NamespaceDetails),
    NotFound,
    OwnershipConflict,
}
impl From<KubeProject> for Project {
    fn from(p: KubeProject) -> Self {
        Self {
            name: p.metadata.name,
            display_name: p.spec.name,
            created_at: p.metadata.creation_timestamp,
            agent_namespaces: p.spec.agent_namespaces,
            uid: p.metadata.uid,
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
    async fn get(&self, name: &str) -> Result<Option<Project>, BoxError>;
    async fn namespace(&self, project: &str, name: &str) -> Result<NamespaceLookup, BoxError>;
}

pub struct KubernetesProjects;
impl KubernetesProjects {
    pub(crate) async fn client() -> Result<(reqwest::Client, String, String), BoxError> {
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
    async fn get(&self, name: &str) -> Result<Option<Project>, BoxError> {
        let (client, base, token) = Self::client().await?;
        get_project(&client, &base, &token, name).await
    }
    async fn namespace(&self, project: &str, name: &str) -> Result<NamespaceLookup, BoxError> {
        let (client, base, token) = Self::client().await?;
        get_namespace_details(&client, &base, &token, project, name).await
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
    projects.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(projects)
}

pub(crate) async fn get_project(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    name: &str,
) -> Result<Option<Project>, BoxError> {
    let response = client
        .get(format!(
            "{base}/apis/paleglyph.com/v1alpha1/projects/{name}"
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

// Translate infrastructure readiness into application health. A missing readiness
// condition is unknown, never implicitly healthy.
fn health(item: &serde_json::Value) -> Health {
    if !item["metadata"]["deletionTimestamp"].is_null() {
        return Health::Unhealthy;
    }
    match item
        .pointer("/status/conditions")
        .and_then(|v| v.as_array())
        .and_then(|conditions| conditions.iter().find(|c| c["type"] == "Ready"))
        .and_then(|condition| condition["status"].as_str())
    {
        Some("True") => Health::Healthy,
        Some("False") => Health::Unhealthy,
        _ => Health::Unknown,
    }
}
async fn members(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    ns: &str,
    uid: &str,
    default_role: &str,
) -> Result<Result<Option<Vec<Member>>, ()>, BoxError> {
    let response = client
        .get(format!("{base}/api/v1/namespaces/{ns}"))
        .bearer_auth(token)
        .send()
        .await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(Ok(None));
    }
    let resource: serde_json::Value = response.error_for_status()?.json().await?;
    if resource
        .pointer("/metadata/labels/paleglyph.com~1project-uid")
        .and_then(|v| v.as_str())
        != Some(uid)
    {
        return Ok(Err(()));
    }
    let mut result = Vec::new();
    let mut continuation = String::new();
    loop {
        let page: serde_json::Value = client
            .get(format!("{base}/api/v1/namespaces/{ns}/pods"))
            .bearer_auth(token)
            .query(&[("limit", "200"), ("continue", continuation.as_str())])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        for item in page["items"].as_array().ok_or("Missing list items")? {
            let name = item
                .pointer("/metadata/name")
                .and_then(|v| v.as_str())
                .ok_or("Missing name")?;
            result.push(Member {
                name: name.to_owned(),
                role: item
                    .pointer("/metadata/labels/paleglyph.com~1workload-role")
                    .and_then(|value| value.as_str())
                    .filter(|value| !value.is_empty())
                    .unwrap_or(default_role)
                    .to_owned(),
                health: health(item),
            });
        }
        continuation = page
            .pointer("/metadata/continue")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        if continuation.is_empty() {
            break;
        }
    }
    result.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Ok(Some(result)))
}
async fn get_namespace_details(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    project: &str,
    name: &str,
) -> Result<NamespaceLookup, BoxError> {
    let Some(project_data) = get_project(client, base, token, project).await? else {
        return Ok(NamespaceLookup::NotFound);
    };
    if !project_data
        .agent_namespaces
        .iter()
        .any(|entry| entry.name == name)
    {
        return Ok(NamespaceLookup::NotFound);
    }
    let uid = project_data
        .uid
        .filter(|uid| !uid.is_empty())
        .ok_or("Project UID missing")?;
    let agent_ns = format!("{project}--{name}");
    let service_ns = format!("{agent_ns}--services");
    if !dns_label(&agent_ns) || !dns_label(&service_ns) {
        return Err("Invalid generated namespace name".into());
    }
    let agents = match members(client, base, token, &agent_ns, &uid, "agent").await? {
        Ok(value) => value,
        Err(()) => return Ok(NamespaceLookup::OwnershipConflict),
    };
    let services = match members(client, base, token, &service_ns, &uid, "unknown").await? {
        Ok(value) => value,
        Err(()) => return Ok(NamespaceLookup::OwnershipConflict),
    };
    Ok(NamespaceLookup::Found(NamespaceDetails {
        name: name.to_owned(),
        agents,
        services,
    }))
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
pub(crate) fn dns_label(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 63
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}
pub(crate) fn dns_subdomain(value: &str) -> bool {
    value.len() <= 253 && value.split('.').all(dns_label)
}
async fn detail(State(state): State<ProjectsState>, Path(name): Path<String>) -> Response {
    if !dns_subdomain(&name) {
        return problem(StatusCode::BAD_REQUEST, "Invalid project identifier");
    }
    match state.source.get(&name).await {
        Ok(Some(project)) => Json(project).into_response(),
        Ok(None) => problem(StatusCode::NOT_FOUND, "Project not found"),
        Err(_) => problem(StatusCode::SERVICE_UNAVAILABLE, "Projects unavailable"),
    }
}
async fn namespace_detail(
    State(state): State<ProjectsState>,
    Path((project, name)): Path<(String, String)>,
) -> Response {
    if !dns_subdomain(&project) || !dns_label(&name) {
        return problem(StatusCode::BAD_REQUEST, "Invalid identifier");
    }
    match state.source.namespace(&project, &name).await {
        Ok(NamespaceLookup::Found(value)) => Json(value).into_response(),
        Ok(NamespaceLookup::NotFound) => {
            problem(StatusCode::NOT_FOUND, "Agent namespace not found")
        }
        Ok(NamespaceLookup::OwnershipConflict) | Err(_) => problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "Agent namespace unavailable",
        ),
    }
}
pub fn routes(state: ProjectsState) -> Router {
    Router::new()
        .route("/api/projects", get(list))
        .route("/api/projects/{name}", get(detail))
        .route(
            "/api/projects/{project}/agent-namespaces/{name}",
            get(namespace_detail),
        )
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
            display_name: "Project One".into(),
            created_at: None,
            agent_namespaces: vec![],
            uid: None,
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
        async fn get(&self, name: &str) -> Result<Option<Project>, BoxError> {
            if self.fail {
                Err("unavailable".into())
            } else {
                Ok((name == "one").then(sample))
            }
        }
        async fn namespace(&self, project: &str, name: &str) -> Result<NamespaceLookup, BoxError> {
            if self.fail {
                return Err("unavailable".into());
            }
            if project != "one" || name != "worker" {
                return Ok(NamespaceLookup::NotFound);
            }
            Ok(NamespaceLookup::Found(NamespaceDetails {
                name: name.into(),
                agents: Some(vec![]),
                services: None,
            }))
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
            body["items"][0],
            json!({"name":"one","displayName":"Project One","createdAt":null,"agentNamespaces":[]})
        );
        assert_eq!(
            request(router(false), "/api/projects/one").await.status(),
            StatusCode::OK
        );
        assert_eq!(
            request(router(false), "/api/projects/missing")
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(router(false), "/api/projects/INVALID")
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
    fn converts_kubernetes_resource_to_project() {
        let object: KubeProject = serde_json::from_value(json!({"metadata":{"name":"one","creationTimestamp":"2026-01-01T00:00:00Z"},"spec":{"name":"Project One"}})).unwrap();
        let project = Project::from(object);
        assert_eq!(project.created_at.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert_eq!(project.name, "one");
        let object: KubeProject = serde_json::from_value(json!({"metadata":{"name":"one","uid":"internal"},"spec":{"name":"Project One","agentNamespaces":[{"name":"worker","resourceLimits":{"cpu":"2","memory":"4Gi"}}]}})).unwrap();
        let response = serde_json::to_value(Project::from(object)).unwrap();
        assert_eq!(
            response,
            json!({"name":"one","displayName":"Project One","createdAt":null,"agentNamespaces":[{"name":"worker"}]})
        );
    }

    #[test]
    fn readiness_is_translated_without_assuming_health() {
        assert_eq!(
            health(&json!({"status":{"conditions":[{"type":"Ready","status":"True"}]}})),
            Health::Healthy
        );
        assert_eq!(
            health(&json!({"status":{"conditions":[{"type":"Ready","status":"False"}]}})),
            Health::Unhealthy
        );
        assert_eq!(
            health(&json!({"status":{"conditions":[{"type":"Ready","status":"Unknown"}]}})),
            Health::Unknown
        );
        assert_eq!(health(&json!({})), Health::Unknown);
        assert_eq!(
            health(
                &json!({"metadata":{"deletionTimestamp":"now"},"status":{"conditions":[{"type":"Ready","status":"True"}]}})
            ),
            Health::Unhealthy
        );
    }
    #[tokio::test]
    async fn agent_namespace_route_uses_domain_contract() {
        let response = request(router(false), "/api/projects/one/agent-namespaces/worker").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            json!({"name":"worker","agents":[],"services":null})
        );
        assert_eq!(
            request(router(false), "/api/projects/one/agent-namespaces/missing")
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    #[tokio::test]
    async fn reads_only_declared_owned_members() {
        use axum::extract::State;
        use std::sync::atomic::{AtomicBool, Ordering};
        let conflict = Arc::new(AtomicBool::new(false));
        async fn project() -> Json<serde_json::Value> {
            Json(
                json!({"metadata":{"name":"one","uid":"uid"},"spec":{"name":"One","agentNamespaces":[{"name":"worker"}]}}),
            )
        }
        async fn namespace(
            State(conflict): State<Arc<AtomicBool>>,
            Path(name): Path<String>,
        ) -> Json<serde_json::Value> {
            let owner = if name.ends_with("--services") && conflict.load(Ordering::SeqCst) {
                "other"
            } else {
                "uid"
            };
            Json(json!({"metadata":{"labels":{"paleglyph.com/project-uid":owner}}}))
        }
        async fn pods() -> Json<serde_json::Value> {
            Json(
                json!({"items":[{"metadata":{"name":"member","labels":{"paleglyph.com/workload-role":"llm-gateway"}},"status":{"conditions":[{"type":"Ready","status":"True"}]}},{"metadata":{"name":"unlabeled"}}],"metadata":{}}),
            )
        }
        let server = Router::new()
            .route("/apis/paleglyph.com/v1alpha1/projects/{name}", get(project))
            .route("/api/v1/namespaces/{name}", get(namespace))
            .route("/api/v1/namespaces/{name}/pods", get(pods))
            .with_state(conflict.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let client = reqwest::Client::new();
        let NamespaceLookup::Found(details) =
            get_namespace_details(&client, &base, "token", "one", "worker")
                .await
                .unwrap()
        else {
            panic!("expected details")
        };
        let agents = details.agents.unwrap();
        assert_eq!(agents[0].health, Health::Healthy);
        assert_eq!(agents[0].role, "llm-gateway");
        assert_eq!(agents[1].role, "agent");
        let services = details.services.unwrap();
        assert_eq!(services[0].name, "member");
        assert_eq!(services[0].role, "llm-gateway");
        assert_eq!(services[1].role, "unknown");
        conflict.store(true, Ordering::SeqCst);
        assert!(matches!(
            get_namespace_details(&client, &base, "token", "one", "worker")
                .await
                .unwrap(),
            NamespaceLookup::OwnershipConflict
        ));
        assert!(matches!(
            get_namespace_details(&client, &base, "token", "one", "other")
                .await
                .unwrap(),
            NamespaceLookup::NotFound
        ));
        task.abort();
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
                    json!({"items":[{"metadata":{"name":"z"},"spec":{"name":"Z"}}],"metadata":{"continue":"next page"}}),
                )
            } else {
                assert_eq!(query.get("continue").map(String::as_str), Some("next page"));
                Json(json!({"items":[{"metadata":{"name":"a"},"spec":{"name":"A"}}],"metadata":{}}))
            }
        }
        async fn get_one(headers: HeaderMap, Path(name): Path<String>) -> Response {
            assert_eq!(headers[header::AUTHORIZATION], "Bearer test-token");
            if name == "missing" {
                return StatusCode::NOT_FOUND.into_response();
            }
            Json(json!({"metadata":{"name":name},"spec":{"name":"Project"}})).into_response()
        }
        let server = Router::new()
            .route("/apis/paleglyph.com/v1alpha1/projects", get(list_page))
            .route("/apis/paleglyph.com/v1alpha1/projects/{name}", get(get_one));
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
            get_project(&client, &base, "test-token", "missing")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            get_project(&client, &base, "test-token", "one")
                .await
                .unwrap()
                .unwrap()
                .name,
            "one"
        );
        task.abort();
    }
}
