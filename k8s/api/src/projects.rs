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
    #[serde(skip)]
    uid: Option<String>,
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
    uid: Option<String>,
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
    async fn get(&self, namespace: &str, name: &str) -> Result<Option<Project>, BoxError>;
    async fn pods(&self, namespace: &str, name: &str, agent: &str) -> Result<PodLookup, BoxError>;
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PodStatus {
    name: String,
    phase: String,
    reason: Option<String>,
    ready_containers: usize,
    total_containers: usize,
    restarts: u64,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NamespacePods {
    namespace: String,
    exists: bool,
    pods: Vec<PodStatus>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPods {
    agent: NamespacePods,
    services: NamespacePods,
}
pub enum PodLookup {
    Found(AgentPods),
    NotFound,
    OwnershipConflict,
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
    async fn pods(&self, namespace: &str, name: &str, agent: &str) -> Result<PodLookup, BoxError> {
        let (client, base, token) = Self::client().await?;
        get_agent_pods(&client, &base, &token, namespace, name, agent).await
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

async fn namespace_pods(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    namespace: &str,
    project_uid: &str,
) -> Result<Option<NamespacePods>, BoxError> {
    let response = client
        .get(format!("{base}/api/v1/namespaces/{namespace}"))
        .bearer_auth(token)
        .send()
        .await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(Some(NamespacePods {
            namespace: namespace.into(),
            exists: false,
            pods: vec![],
        }));
    }
    let namespace_object: serde_json::Value = response.error_for_status()?.json().await?;
    if namespace_object
        .pointer("/metadata/labels/paleglyph.com~1project-uid")
        .and_then(|v| v.as_str())
        != Some(project_uid)
    {
        return Ok(None);
    }
    let mut continuation = String::new();
    let mut pods = Vec::new();
    loop {
        let response: serde_json::Value = client
            .get(format!("{base}/api/v1/namespaces/{namespace}/pods"))
            .bearer_auth(token)
            .query(&[("limit", "200"), ("continue", continuation.as_str())])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let items = response["items"]
            .as_array()
            .ok_or("Missing pod list items")?;
        for item in items {
            let name = item
                .pointer("/metadata/name")
                .and_then(|v| v.as_str())
                .ok_or("Missing pod name")?;
            let terminating = item
                .pointer("/metadata/deletionTimestamp")
                .is_some_and(|v| !v.is_null());
            let statuses = item
                .pointer("/status/containerStatuses")
                .and_then(|v| v.as_array());
            let ready = statuses.map_or(0, |s| {
                s.iter()
                    .filter(|v| v["ready"].as_bool() == Some(true))
                    .count()
            });
            let init_statuses = item
                .pointer("/status/initContainerStatuses")
                .and_then(|v| v.as_array());
            let all_statuses = || {
                init_statuses
                    .into_iter()
                    .flatten()
                    .chain(statuses.into_iter().flatten())
            };
            let restarts = all_statuses()
                .filter_map(|v| v["restartCount"].as_u64())
                .fold(0u64, u64::saturating_add);
            let reason = all_statuses()
                .find_map(|v| {
                    v.pointer("/state/waiting/reason")
                        .or_else(|| v.pointer("/state/terminated/reason"))
                        .and_then(|v| v.as_str())
                })
                .or_else(|| item.pointer("/status/reason").and_then(|v| v.as_str()))
                .map(str::to_owned);
            let total = item
                .pointer("/spec/containers")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len);
            let phase = if terminating {
                "Terminating"
            } else {
                item.pointer("/status/phase")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown")
            };
            pods.push(PodStatus {
                name: name.into(),
                phase: phase.into(),
                reason,
                ready_containers: ready,
                total_containers: total,
                restarts,
            });
        }
        continuation = response
            .pointer("/metadata/continue")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        if continuation.is_empty() {
            break;
        }
    }
    pods.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Some(NamespacePods {
        namespace: namespace.into(),
        exists: true,
        pods,
    }))
}

async fn get_agent_pods(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    namespace: &str,
    name: &str,
    agent: &str,
) -> Result<PodLookup, BoxError> {
    let Some(project) = get_project(client, base, token, namespace, name).await? else {
        return Ok(PodLookup::NotFound);
    };
    if !project
        .agent_namespaces
        .iter()
        .any(|entry| entry.name == agent)
    {
        return Ok(PodLookup::NotFound);
    }
    let uid = project
        .uid
        .filter(|uid| !uid.is_empty())
        .ok_or("Project UID missing")?;
    let agent_namespace = format!("{name}--{agent}");
    let services_namespace = format!("{agent_namespace}--services");
    if !dns_label(&agent_namespace) || !dns_label(&services_namespace) {
        return Err("Invalid generated namespace name".into());
    }
    let Some(agent) = namespace_pods(client, base, token, &agent_namespace, &uid).await? else {
        return Ok(PodLookup::OwnershipConflict);
    };
    let Some(services) = namespace_pods(client, base, token, &services_namespace, &uid).await?
    else {
        return Ok(PodLookup::OwnershipConflict);
    };
    Ok(PodLookup::Found(AgentPods { agent, services }))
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
async fn pods(
    State(state): State<ProjectsState>,
    Path((namespace, name, agent)): Path<(String, String, String)>,
) -> Response {
    if !dns_label(&namespace) || !dns_subdomain(&name) || !dns_label(&agent) {
        return problem(
            StatusCode::BAD_REQUEST,
            "Invalid project or agent namespace identifier",
        );
    }
    match state.source.pods(&namespace, &name, &agent).await {
        Ok(PodLookup::Found(pods)) => Json(pods).into_response(),
        Ok(PodLookup::NotFound) => problem(
            StatusCode::NOT_FOUND,
            "Project or agent namespace not found",
        ),
        Ok(PodLookup::OwnershipConflict) => {
            problem(StatusCode::CONFLICT, "Namespace ownership conflict")
        }
        Err(_) => problem(StatusCode::SERVICE_UNAVAILABLE, "Pod status unavailable"),
    }
}
pub fn routes(state: ProjectsState) -> Router {
    Router::new()
        .route("/api/projects", get(list))
        .route("/api/projects/{namespace}/{name}", get(detail))
        .route(
            "/api/projects/{namespace}/{name}/agent-namespaces/{agent}/pods",
            get(pods),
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
            namespace: "default".into(),
            display_name: "Project One".into(),
            created_at: None,
            uid: Some("project-uid".into()),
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
        async fn pods(
            &self,
            namespace: &str,
            name: &str,
            agent: &str,
        ) -> Result<PodLookup, BoxError> {
            if self.fail {
                return Err("unavailable".into());
            }
            if namespace != "default" || name != "one" || agent != "worker" {
                return Ok(PodLookup::NotFound);
            }
            let pod_namespace = |name: &str| NamespacePods {
                namespace: name.into(),
                exists: true,
                pods: vec![],
            };
            Ok(PodLookup::Found(AgentPods {
                agent: pod_namespace("one--worker"),
                services: pod_namespace("one--worker--services"),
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
        assert_eq!(
            request(
                router(false),
                "/api/projects/default/one/agent-namespaces/worker/pods"
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_eq!(
            request(
                router(false),
                "/api/projects/default/one/agent-namespaces/missing/pods"
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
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

    #[tokio::test]
    async fn reads_pods_only_from_namespaces_owned_by_the_project() {
        use axum::extract::State;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        #[derive(Clone, Default)]
        struct FakeCluster {
            conflict: Arc<AtomicBool>,
            service_lists: Arc<AtomicUsize>,
        }
        async fn project() -> Json<serde_json::Value> {
            Json(
                json!({"metadata":{"name":"one","namespace":"default","uid":"project-uid"},"spec":{"name":"One","agentNamespaces":[{"name":"worker","resourceLimits":{"cpu":"2","memory":"4Gi"}}]}}),
            )
        }
        async fn namespace(
            State(cluster): State<FakeCluster>,
            Path(name): Path<String>,
        ) -> Json<serde_json::Value> {
            let owner = if name.ends_with("--services") && cluster.conflict.load(Ordering::SeqCst) {
                "other"
            } else {
                "project-uid"
            };
            Json(json!({"metadata":{"labels":{"paleglyph.com/project-uid":owner}}}))
        }
        async fn pods(
            State(cluster): State<FakeCluster>,
            Path(name): Path<String>,
        ) -> Json<serde_json::Value> {
            if name.ends_with("--services") {
                cluster.service_lists.fetch_add(1, Ordering::SeqCst);
            }
            Json(
                json!({"metadata":{},"items":[{"metadata":{"name":"test-pod"},"spec":{"containers":[{},{}]},"status":{"phase":"Running","containerStatuses":[{"ready":true,"restartCount":2},{"ready":false,"restartCount":1,"state":{"waiting":{"reason":"CrashLoopBackOff"}}}]}}]}),
            )
        }
        let cluster = FakeCluster::default();
        let server = Router::new()
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{namespace}/projects/{name}",
                get(project),
            )
            .route("/api/v1/namespaces/{name}", get(namespace))
            .route("/api/v1/namespaces/{name}/pods", get(pods))
            .with_state(cluster.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let client = reqwest::Client::new();
        let result = get_agent_pods(&client, &base, "test", "default", "one", "worker")
            .await
            .unwrap();
        let PodLookup::Found(result) = result else {
            panic!("expected pods")
        };
        assert_eq!(result.agent.namespace, "one--worker");
        assert_eq!(result.services.namespace, "one--worker--services");
        assert_eq!(result.agent.pods[0].phase, "Running");
        assert_eq!(
            result.agent.pods[0].reason.as_deref(),
            Some("CrashLoopBackOff")
        );
        assert_eq!(result.agent.pods[0].ready_containers, 1);
        assert_eq!(result.agent.pods[0].total_containers, 2);
        assert_eq!(result.agent.pods[0].restarts, 3);
        assert_eq!(cluster.service_lists.load(Ordering::SeqCst), 1);
        cluster.conflict.store(true, Ordering::SeqCst);
        assert!(matches!(
            get_agent_pods(&client, &base, "test", "default", "one", "worker")
                .await
                .unwrap(),
            PodLookup::OwnershipConflict
        ));
        assert_eq!(cluster.service_lists.load(Ordering::SeqCst), 1);
        assert!(matches!(
            get_agent_pods(&client, &base, "test", "default", "one", "other")
                .await
                .unwrap(),
            PodLookup::NotFound
        ));
        task.abort();
    }
}
