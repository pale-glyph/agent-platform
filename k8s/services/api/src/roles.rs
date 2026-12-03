use crate::{
    auth::Identity,
    projects::{BoxError, KubernetesProjects, dns_label, dns_subdomain, get_project},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct RolesState {
    #[cfg(test)]
    backend: Option<(reqwest::Client, String, String)>,
}
impl RolesState {
    pub fn from_env() -> Self {
        Self {
            #[cfg(test)]
            backend: None,
        }
    }
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RoleSpec {
    role: String,
    role_description: String,
    system_prompt: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateRole {
    name: String,
    #[serde(flatten)]
    spec: RoleSpec,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateRole {
    version: String,
    #[serde(flatten)]
    spec: RoleSpec,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteRole {
    version: String,
}
fn valid(spec: &RoleSpec) -> bool {
    [
        (&spec.role, 200),
        (&spec.role_description, 4096),
        (&spec.system_prompt, 65536),
    ]
    .iter()
    .all(|(v, max)| !v.trim().is_empty() && v.chars().count() <= *max)
}
fn problem(status: StatusCode, title: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        Json(json!({"type":"about:blank","title":title,"status":status.as_u16()})),
    )
        .into_response()
}
fn role(value: Value) -> Result<Value, BoxError> {
    let name = value
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .ok_or("Missing name")?;
    let version = value
        .pointer("/metadata/resourceVersion")
        .and_then(Value::as_str)
        .ok_or("Missing version")?;
    let spec: RoleSpec = serde_json::from_value(value["spec"].clone())?;
    Ok(
        json!({"name":name,"version":version,"role":spec.role,"roleDescription":spec.role_description,"systemPrompt":spec.system_prompt}),
    )
}
// Each operation verifies the project's UID on its managed namespace before access.
async fn scope(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    project: &str,
) -> Result<StatusCode, BoxError> {
    let Some(p) = get_project(client, base, token, project).await? else {
        return Ok(StatusCode::NOT_FOUND);
    };
    let uid = p
        .uid
        .filter(|s| !s.is_empty())
        .ok_or("Missing project UID")?;
    let response = client
        .get(format!("{base}/api/v1/namespaces/{project}"))
        .bearer_auth(token)
        .send()
        .await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(StatusCode::SERVICE_UNAVAILABLE);
    }
    let ns: Value = response.error_for_status()?.json().await?;
    if ns
        .pointer("/metadata/labels/paleglyph.com~1project-uid")
        .and_then(Value::as_str)
        != Some(&uid)
        || !ns["metadata"]["deletionTimestamp"].is_null()
    {
        return Ok(StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(StatusCode::OK)
}
async fn context(
    state: &RolesState,
    project: &str,
) -> Result<(reqwest::Client, String, String), Response> {
    if !dns_label(project) {
        return Err(problem(
            StatusCode::BAD_REQUEST,
            "Invalid project identifier",
        ));
    }
    #[cfg(test)]
    let configured = state.backend.clone();
    #[cfg(not(test))]
    let configured: Option<(reqwest::Client, String, String)> = {
        let _ = state;
        None
    };
    let (client, base, token) = match configured {
        Some(c) => c,
        None => KubernetesProjects::client()
            .await
            .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"))?,
    };
    let status = scope(&client, &base, &token, project)
        .await
        .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"))?;
    if status != StatusCode::OK {
        return Err(problem(
            status,
            if status == StatusCode::NOT_FOUND {
                "Project not found"
            } else {
                "Roles unavailable"
            },
        ));
    }
    Ok((client, base, token))
}
fn collection(base: &str, project: &str) -> String {
    format!("{base}/apis/paleglyph.com/v1alpha1/namespaces/{project}/agentroles")
}
fn upstream(status: StatusCode) -> Response {
    match status {
        StatusCode::NOT_FOUND => problem(status, "Role not found"),
        StatusCode::CONFLICT => problem(
            status,
            "Role changed or already exists; refresh and try again",
        ),
        StatusCode::UNPROCESSABLE_ENTITY | StatusCode::BAD_REQUEST => {
            problem(StatusCode::BAD_REQUEST, "Invalid role")
        }
        _ => problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"),
    }
}
async fn list(State(state): State<RolesState>, Path(project): Path<String>) -> Response {
    let (client, base, token) = match context(&state, &project).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let mut continuation = String::new();
    let mut items = Vec::new();
    loop {
        let res = match client
            .get(collection(&base, &project))
            .bearer_auth(&token)
            .query(&[("limit", "200"), ("continue", continuation.as_str())])
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"),
        };
        if !res.status().is_success() {
            return upstream(res.status());
        }
        let data: Value = match res.json().await {
            Ok(v) => v,
            Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"),
        };
        let Some(rows) = data["items"].as_array() else {
            return problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable");
        };
        for row in rows {
            match role(row.clone()) {
                Ok(r) => items.push(r),
                Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"),
            }
        }
        continuation = data
            .pointer("/metadata/continue")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if continuation.is_empty() {
            break;
        }
    }
    items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Json(json!({"items":items})).into_response()
}
async fn create(
    State(state): State<RolesState>,
    Extension(_id): Extension<Identity>,
    Path(project): Path<String>,
    Json(input): Json<CreateRole>,
) -> Response {
    if !dns_subdomain(&input.name) || !valid(&input.spec) {
        return problem(StatusCode::BAD_REQUEST, "Invalid role");
    }
    let (client, base, token) = match context(&state, &project).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let payload = json!({"apiVersion":"paleglyph.com/v1alpha1","kind":"AgentRole","metadata":{"name":input.name},"spec":input.spec});
    let response = match client
        .post(collection(&base, &project))
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"),
    };
    if !response.status().is_success() {
        return upstream(response.status());
    }
    match response
        .json::<Value>()
        .await
        .ok()
        .and_then(|v| role(v).ok())
    {
        Some(v) => (StatusCode::CREATED, Json(v)).into_response(),
        None => problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"),
    }
}
async fn update(
    State(state): State<RolesState>,
    Extension(_id): Extension<Identity>,
    Path((project, name)): Path<(String, String)>,
    Json(input): Json<UpdateRole>,
) -> Response {
    if !dns_subdomain(&name) || input.version.is_empty() || !valid(&input.spec) {
        return problem(StatusCode::BAD_REQUEST, "Invalid role");
    }
    let (client, base, token) = match context(&state, &project).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let response = match client
        .patch(format!("{}/{name}", collection(&base, &project)))
        .bearer_auth(token)
        .header(header::CONTENT_TYPE, "application/merge-patch+json")
        .json(&json!({"metadata":{"resourceVersion":input.version},"spec":input.spec}))
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"),
    };
    if !response.status().is_success() {
        return upstream(response.status());
    }
    match response
        .json::<Value>()
        .await
        .ok()
        .and_then(|v| role(v).ok())
    {
        Some(v) => Json(v).into_response(),
        None => problem(StatusCode::SERVICE_UNAVAILABLE, "Roles unavailable"),
    }
}
async fn remove(
    State(state): State<RolesState>,
    Extension(_id): Extension<Identity>,
    Path((project, name)): Path<(String, String)>,
    Json(input): Json<DeleteRole>,
) -> Response {
    if !dns_subdomain(&name) || input.version.is_empty() {
        return problem(StatusCode::BAD_REQUEST, "Invalid role");
    }
    let (client, base, token) = match context(&state, &project).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let url = format!("{}/{name}", collection(&base, &project));
    let response = match client.delete(url).bearer_auth(token).json(&json!({"apiVersion":"v1","kind":"DeleteOptions","preconditions":{"resourceVersion":input.version}})).send().await { Ok(r) => r, Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE,"Roles unavailable") };
    if !response.status().is_success() {
        return upstream(response.status());
    }
    StatusCode::NO_CONTENT.into_response()
}
pub fn routes(state: RolesState) -> Router {
    Router::new()
        .route("/api/projects/{project}/roles", get(list).post(create))
        .route(
            "/api/projects/{project}/roles/{name}",
            axum::routing::patch(update).delete(remove),
        )
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use std::sync::Arc;
    use tower::ServiceExt;

    #[test]
    fn parses_and_validates_requests() {
        let input: CreateRole = serde_json::from_value(json!({"name":"researcher","role":"Researcher","roleDescription":"Research","systemPrompt":"Help"})).unwrap();
        assert!(valid(&input.spec));
        assert!(!valid(&RoleSpec {
            role: " \n".into(),
            ..input.spec.clone()
        }));
        assert!(!valid(&RoleSpec {
            role: "x".repeat(201),
            ..input.spec
        }));
        let _: UpdateRole = serde_json::from_value(json!({"version":"1","role":"Researcher","roleDescription":"Research","systemPrompt":"Help"})).unwrap();
    }
    #[tokio::test]
    async fn scope_checks_project_ownership() {
        async fn project() -> Json<Value> {
            Json(json!({"metadata":{"name":"one","uid":"uid"},"spec":{"name":"One"}}))
        }
        async fn namespace() -> Json<Value> {
            Json(json!({"metadata":{"labels":{"paleglyph.com/project-uid":"other"}}}))
        }
        let server = Router::new()
            .route("/apis/paleglyph.com/v1alpha1/projects/{name}", get(project))
            .route("/api/v1/namespaces/{name}", get(namespace));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        assert_eq!(
            scope(&reqwest::Client::new(), &base, "token", "one")
                .await
                .unwrap(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        task.abort();
    }
    #[tokio::test]
    async fn roles_are_scoped_and_use_version_preconditions() {
        use axum::{
            extract::State,
            routing::{get, post},
        };
        use http_body_util::BodyExt;
        use std::sync::Mutex;
        type Calls = Arc<Mutex<Vec<(String, Value)>>>;
        async fn project() -> Json<Value> {
            Json(json!({"metadata":{"name":"one","uid":"uid"},"spec":{"name":"One"}}))
        }
        async fn namespace() -> Json<Value> {
            Json(json!({"metadata":{"labels":{"paleglyph.com/project-uid":"uid"}}}))
        }
        async fn list() -> Json<Value> {
            Json(
                json!({"items":[{"metadata":{"name":"r","resourceVersion":"5"},"spec":{"role":"R","roleDescription":"D","systemPrompt":"P"}}],"metadata":{}}),
            )
        }
        async fn create(
            State(calls): State<Calls>,
            Json(body): Json<Value>,
        ) -> (StatusCode, Json<Value>) {
            calls.lock().unwrap().push(("create".into(), body.clone()));
            (
                StatusCode::CREATED,
                Json(json!({"metadata":{"name":"r","resourceVersion":"5"},"spec":body["spec"]})),
            )
        }
        async fn patch(State(calls): State<Calls>, Json(body): Json<Value>) -> Response {
            calls.lock().unwrap().push(("patch".into(), body.clone()));
            if body["metadata"]["resourceVersion"] != "5" {
                return StatusCode::CONFLICT.into_response();
            }
            Json(json!({"metadata":{"name":"r","resourceVersion":"6"},"spec":body["spec"]}))
                .into_response()
        }
        async fn delete(State(calls): State<Calls>, Json(body): Json<Value>) -> StatusCode {
            calls.lock().unwrap().push(("delete".into(), body.clone()));
            if body["preconditions"]["resourceVersion"] == "6" {
                StatusCode::OK
            } else {
                StatusCode::CONFLICT
            }
        }
        let calls: Calls = Arc::new(Mutex::new(vec![]));
        let server = Router::new()
            .route("/apis/paleglyph.com/v1alpha1/projects/{name}", get(project))
            .route("/api/v1/namespaces/{name}", get(namespace))
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{project}/agentroles",
                get(list).post(create),
            )
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{project}/agentroles/{name}",
                post(create).patch(patch).delete(delete),
            )
            .with_state(calls.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let app = routes(RolesState {
            backend: Some((reqwest::Client::new(), base, "token".into())),
        })
        .layer(Extension(Identity {
            user_id: "user_a".into(),
        }));
        async fn call(app: &Router, method: &str, path: &str, body: Value) -> Response {
            app.clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(path)
                        .header("content-type", "application/json")
                        .body(Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap()
        }
        let path = "/api/projects/one/roles";
        let created = call(
            &app,
            "POST",
            path,
            json!({"name":"r","role":"R","roleDescription":"D","systemPrompt":"P"}),
        )
        .await;
        assert_eq!(created.status(), StatusCode::CREATED);
        let listed = call(&app, "GET", path, json!({})).await;
        let body: Value =
            serde_json::from_slice(&listed.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["items"][0]["version"], "5");
        let updated = call(
            &app,
            "PATCH",
            "/api/projects/one/roles/r",
            json!({"version":"5","role":"R2","roleDescription":"D","systemPrompt":"P"}),
        )
        .await;
        assert_eq!(updated.status(), StatusCode::OK);
        let stale = call(
            &app,
            "DELETE",
            "/api/projects/one/roles/r",
            json!({"version":"5"}),
        )
        .await;
        assert_eq!(stale.status(), StatusCode::CONFLICT);
        let deleted = call(
            &app,
            "DELETE",
            "/api/projects/one/roles/r",
            json!({"version":"6"}),
        )
        .await;
        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
        let calls = calls.lock().unwrap();
        assert_eq!(calls[1].1["metadata"]["resourceVersion"], "5");
        assert_eq!(calls[3].1["preconditions"]["resourceVersion"], "6");
        task.abort();
    }
}
