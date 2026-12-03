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
pub struct LlmsState {
    #[cfg(test)]
    backend: Option<(reqwest::Client, String, String)>,
}
impl LlmsState {
    pub fn from_env() -> Self {
        Self {
            #[cfg(test)]
            backend: None,
        }
    }
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LlmSpec {
    display_name: String,
    url: String,
    models: Vec<String>,
    default_model: String,
    credential_secret_ref: SecretRef,
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
struct SecretRef {
    name: String,
    key: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateLlm {
    name: String,
    #[serde(flatten)]
    spec: LlmSpec,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateLlm {
    version: String,
    #[serde(flatten)]
    spec: LlmSpec,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteLlm {
    version: String,
}
fn valid(spec: &LlmSpec) -> bool {
    let valid_text = |s: &str, max| !s.trim().is_empty() && s.chars().count() <= max;
    let url = reqwest::Url::parse(&spec.url);
    let valid_url = url.as_ref().is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    }) && spec.url.len() <= 2048;
    let mut seen = std::collections::HashSet::new();
    valid_text(&spec.display_name, 200)
        && valid_url
        && !spec.models.is_empty()
        && spec.models.len() <= 100
        && spec
            .models
            .iter()
            .all(|m| valid_text(m, 200) && seen.insert(m))
        && spec.models.contains(&spec.default_model)
        && dns_subdomain(&spec.credential_secret_ref.name)
        && !spec.credential_secret_ref.key.is_empty()
        && spec.credential_secret_ref.key.len() <= 253
        && spec
            .credential_secret_ref
            .key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}
fn problem(status: StatusCode, title: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        Json(json!({"type":"about:blank","title":title,"status":status.as_u16()})),
    )
        .into_response()
}
fn llm(value: Value) -> Result<Value, BoxError> {
    let name = value
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .ok_or("Missing name")?;
    let version = value
        .pointer("/metadata/resourceVersion")
        .and_then(Value::as_str)
        .ok_or("Missing version")?;
    let spec: LlmSpec = serde_json::from_value(value["spec"].clone())?;
    Ok(
        json!({"name":name,"version":version,"displayName":spec.display_name,"url":spec.url,"models":spec.models,"defaultModel":spec.default_model,"credentialSecretRef":spec.credential_secret_ref}),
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
    state: &LlmsState,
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
            .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"))?,
    };
    let status = scope(&client, &base, &token, project)
        .await
        .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"))?;
    if status != StatusCode::OK {
        return Err(problem(
            status,
            if status == StatusCode::NOT_FOUND {
                "Project not found"
            } else {
                "LLMs unavailable"
            },
        ));
    }
    Ok((client, base, token))
}
fn collection(base: &str, project: &str) -> String {
    format!("{base}/apis/paleglyph.com/v1alpha1/namespaces/{project}/llms")
}
fn upstream(status: StatusCode) -> Response {
    match status {
        StatusCode::NOT_FOUND => problem(status, "LLM not found"),
        StatusCode::CONFLICT => problem(
            status,
            "LLM changed or already exists; refresh and try again",
        ),
        StatusCode::UNPROCESSABLE_ENTITY | StatusCode::BAD_REQUEST => {
            problem(StatusCode::BAD_REQUEST, "Invalid LLM")
        }
        _ => problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"),
    }
}
async fn list(State(state): State<LlmsState>, Path(project): Path<String>) -> Response {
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
            Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"),
        };
        if !res.status().is_success() {
            return upstream(res.status());
        }
        let data: Value = match res.json().await {
            Ok(v) => v,
            Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"),
        };
        let Some(rows) = data["items"].as_array() else {
            return problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable");
        };
        for row in rows {
            match llm(row.clone()) {
                Ok(r) => items.push(r),
                Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"),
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
    State(state): State<LlmsState>,
    Extension(_id): Extension<Identity>,
    Path(project): Path<String>,
    Json(input): Json<CreateLlm>,
) -> Response {
    if !dns_subdomain(&input.name) || !valid(&input.spec) {
        return problem(StatusCode::BAD_REQUEST, "Invalid LLM");
    }
    let (client, base, token) = match context(&state, &project).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let payload = json!({"apiVersion":"paleglyph.com/v1alpha1","kind":"Llm","metadata":{"name":input.name},"spec":input.spec});
    let response = match client
        .post(collection(&base, &project))
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"),
    };
    if !response.status().is_success() {
        return upstream(response.status());
    }
    match response
        .json::<Value>()
        .await
        .ok()
        .and_then(|v| llm(v).ok())
    {
        Some(v) => (StatusCode::CREATED, Json(v)).into_response(),
        None => problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"),
    }
}
async fn update(
    State(state): State<LlmsState>,
    Extension(_id): Extension<Identity>,
    Path((project, name)): Path<(String, String)>,
    Json(input): Json<UpdateLlm>,
) -> Response {
    if !dns_subdomain(&name) || input.version.is_empty() || !valid(&input.spec) {
        return problem(StatusCode::BAD_REQUEST, "Invalid LLM");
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
        Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"),
    };
    if !response.status().is_success() {
        return upstream(response.status());
    }
    match response
        .json::<Value>()
        .await
        .ok()
        .and_then(|v| llm(v).ok())
    {
        Some(v) => Json(v).into_response(),
        None => problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"),
    }
}
async fn remove(
    State(state): State<LlmsState>,
    Extension(_id): Extension<Identity>,
    Path((project, name)): Path<(String, String)>,
    Json(input): Json<DeleteLlm>,
) -> Response {
    if !dns_subdomain(&name) || input.version.is_empty() {
        return problem(StatusCode::BAD_REQUEST, "Invalid LLM");
    }
    let (client, base, token) = match context(&state, &project).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let url = format!("{}/{name}", collection(&base, &project));
    let response = match client.delete(url).bearer_auth(token).json(&json!({"apiVersion":"v1","kind":"DeleteOptions","preconditions":{"resourceVersion":input.version}})).send().await { Ok(r) => r, Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE,"LLMs unavailable") };
    if !response.status().is_success() {
        return upstream(response.status());
    }
    StatusCode::NO_CONTENT.into_response()
}
pub fn routes(state: LlmsState) -> Router {
    Router::new()
        .route("/api/projects/{project}/llms", get(list).post(create))
        .route(
            "/api/projects/{project}/llms/{name}",
            axum::routing::patch(update).delete(remove),
        )
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    fn sample() -> LlmSpec {
        LlmSpec {
            display_name: "Example".into(),
            url: "https://llm.example.com/v1".into(),
            models: vec!["model-a".into(), "model-b".into()],
            default_model: "model-a".into(),
            credential_secret_ref: SecretRef {
                name: "llm-credentials".into(),
                key: "api-key".into(),
            },
        }
    }
    #[test]
    fn validates_models_and_rejects_credentials_in_urls() {
        assert!(valid(&sample()));
        let mut item = sample();
        item.default_model = "missing".into();
        assert!(!valid(&item));
        let mut item = sample();
        item.models.push("model-a".into());
        assert!(!valid(&item));
        let mut item = sample();
        item.models = vec![];
        assert!(!valid(&item));
        for url in [
            "http://example.com",
            "https://user:password@example.com",
            "https://example.com/?key=value",
            "https://example.com/#key",
        ] {
            let mut item = sample();
            item.url = url.into();
            assert!(!valid(&item));
        }
        let mut item = sample();
        item.credential_secret_ref.name = "other/secret".into();
        assert!(!valid(&item));
        assert!(serde_json::from_value::<CreateLlm>(json!({"name":"demo","displayName":"Demo","url":"https://example.com","models":["m"],"defaultModel":"m","credentialSecretRef":{"name":"secret","key":"api-key"},"apiKey":"secret"})).is_err());
    }
    #[tokio::test]
    async fn crud_scopes_access_and_uses_versions_without_exposing_secrets() {
        use axum::{extract::State, routing::get};
        use http_body_util::BodyExt;
        use std::sync::{Arc, Mutex};
        type Calls = Arc<Mutex<Vec<Value>>>;
        async fn project() -> Json<Value> {
            Json(json!({"metadata":{"name":"one","uid":"uid"},"spec":{"name":"One"}}))
        }
        async fn namespace() -> Json<Value> {
            Json(json!({"metadata":{"labels":{"paleglyph.com/project-uid":"uid"}}}))
        }
        async fn list() -> Json<Value> {
            Json(
                json!({"items":[{"metadata":{"name":"demo","resourceVersion":"1"},"spec":{"displayName":"Demo","url":"https://example.com","models":["m"],"defaultModel":"m","credentialSecretRef":{"name":"secret","key":"api-key"}}}],"metadata":{}}),
            )
        }
        async fn create(
            State(calls): State<Calls>,
            Json(body): Json<Value>,
        ) -> (StatusCode, Json<Value>) {
            calls.lock().unwrap().push(body.clone());
            (
                StatusCode::CREATED,
                Json(json!({"metadata":{"name":"demo","resourceVersion":"1"},"spec":body["spec"]})),
            )
        }
        async fn patch(State(calls): State<Calls>, Json(body): Json<Value>) -> Response {
            calls.lock().unwrap().push(body.clone());
            if body["metadata"]["resourceVersion"] != "1" {
                return StatusCode::CONFLICT.into_response();
            }
            Json(json!({"metadata":{"name":"demo","resourceVersion":"2"},"spec":body["spec"]}))
                .into_response()
        }
        async fn delete(State(calls): State<Calls>, Json(body): Json<Value>) -> StatusCode {
            calls.lock().unwrap().push(body.clone());
            if body["preconditions"]["resourceVersion"] == "2" {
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
                "/apis/paleglyph.com/v1alpha1/namespaces/{project}/llms",
                get(list).post(create),
            )
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{project}/llms/{name}",
                axum::routing::patch(patch).delete(delete),
            )
            .with_state(calls.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let app = routes(LlmsState {
            backend: Some((reqwest::Client::new(), base, "token".into())),
        })
        .layer(Extension(Identity {
            user_id: "user".into(),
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
        let spec = json!({"name":"demo","displayName":"Demo","url":"https://example.com","models":["m"],"defaultModel":"m","credentialSecretRef":{"name":"secret","key":"api-key"}});
        assert_eq!(
            call(&app, "POST", "/api/projects/one/llms", spec)
                .await
                .status(),
            StatusCode::CREATED
        );
        let response = call(&app, "GET", "/api/projects/one/llms", json!({})).await;
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["items"][0]["defaultModel"], "m");
        assert!(body["items"][0].get("apiKey").is_none());
        let change = json!({"version":"1","displayName":"Demo","url":"https://example.com","models":["m"],"defaultModel":"m","credentialSecretRef":{"name":"secret","key":"api-key"}});
        assert_eq!(
            call(&app, "PATCH", "/api/projects/one/llms/demo", change)
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            call(
                &app,
                "DELETE",
                "/api/projects/one/llms/demo",
                json!({"version":"1"})
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            call(
                &app,
                "DELETE",
                "/api/projects/one/llms/demo",
                json!({"version":"2"})
            )
            .await
            .status(),
            StatusCode::NO_CONTENT
        );
        let calls = calls.lock().unwrap();
        assert_eq!(calls[1]["metadata"]["resourceVersion"], "1");
        assert_eq!(calls[3]["preconditions"]["resourceVersion"], "2");
        task.abort();
    }
}
