use crate::{
    agencies::{BoxError, KubernetesAgencies, dns_label, dns_subdomain, get_agency},
    auth::Identity,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential_secret_ref: Option<SecretRef>,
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
    #[serde(default)]
    api_key: Option<String>,
    #[serde(flatten)]
    spec: LlmSpec,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateLlm {
    version: String,
    #[serde(default)]
    api_key: Option<String>,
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
        && spec.credential_secret_ref.as_ref().is_none_or(|reference| {
            dns_subdomain(&reference.name)
                && !reference.key.is_empty()
                && reference.key.len() <= 253
                && reference
                    .key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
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
        json!({"name":name,"version":version,"displayName":spec.display_name,"url":spec.url,"models":spec.models,"defaultModel":spec.default_model,"credentialsConfigured":spec.credential_secret_ref.is_some()}),
    )
}
// Each operation verifies the agency's UID on its managed namespace before access.
async fn scope(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    agency: &str,
) -> Result<StatusCode, BoxError> {
    let Some(p) = get_agency(client, base, token, agency).await? else {
        return Ok(StatusCode::NOT_FOUND);
    };
    let uid = p
        .uid
        .filter(|s| !s.is_empty())
        .ok_or("Missing agency UID")?;
    let response = client
        .get(format!("{base}/api/v1/namespaces/{agency}"))
        .bearer_auth(token)
        .send()
        .await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(StatusCode::SERVICE_UNAVAILABLE);
    }
    let ns: Value = response.error_for_status()?.json().await?;
    if ns
        .pointer("/metadata/labels/paleglyph.com~1agency-uid")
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
    agency: &str,
) -> Result<(reqwest::Client, String, String), Response> {
    if !dns_label(agency) {
        return Err(problem(
            StatusCode::BAD_REQUEST,
            "Invalid agency identifier",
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
        None => KubernetesAgencies::client()
            .await
            .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"))?,
    };
    let status = scope(&client, &base, &token, agency)
        .await
        .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE, "LLMs unavailable"))?;
    if status != StatusCode::OK {
        return Err(problem(
            status,
            if status == StatusCode::NOT_FOUND {
                "Agency not found"
            } else {
                "LLMs unavailable"
            },
        ));
    }
    Ok((client, base, token))
}
fn collection(base: &str, agency: &str) -> String {
    format!("{base}/apis/paleglyph.com/v1alpha1/namespaces/{agency}/llms")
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
async fn list(State(state): State<LlmsState>, Path(agency): Path<String>) -> Response {
    let (client, base, token) = match context(&state, &agency).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let mut continuation = String::new();
    let mut items = Vec::new();
    loop {
        let res = match client
            .get(collection(&base, &agency))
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
// Every rotation creates a new immutable Secret. Linking happens only after the
// Secret exists, so a failed or concurrent update cannot overwrite a live key.
async fn store_api_key(
    client: &reqwest::Client,
    base: &str,
    token: &str,
    agency: &str,
    name: &str,
    api_key: &str,
) -> Result<SecretRef, Response> {
    let component = name[..name.len().min(48)].replace('.', "-");
    let prefix = format!("llm-{}-", component.trim_end_matches('-'));
    let payload = json!({"apiVersion":"v1","kind":"Secret","metadata":{"generateName":prefix,"labels":{"paleglyph.com/managed-llm-credential":"true"},"annotations":{"paleglyph.com/llm-name":name}},"type":"Opaque","immutable":true,"stringData":{"api-key":api_key}});
    let response = client
        .post(format!("{base}/api/v1/namespaces/{agency}/secrets"))
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
        .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE, "Credentials unavailable"))?;
    if !response.status().is_success() {
        return Err(problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "Credentials unavailable",
        ));
    }
    let secret: Value = response
        .json()
        .await
        .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE, "Credentials unavailable"))?;
    let generated = secret
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .filter(|s| dns_subdomain(s))
        .ok_or_else(|| problem(StatusCode::SERVICE_UNAVAILABLE, "Credentials unavailable"))?;
    Ok(SecretRef {
        name: generated.to_owned(),
        key: "api-key".into(),
    })
}
fn valid_api_key(key: &str) -> bool {
    !key.trim().is_empty() && key.len() <= 16384
}
async fn create(
    State(state): State<LlmsState>,
    Extension(_id): Extension<Identity>,
    Path(agency): Path<String>,
    Json(mut input): Json<CreateLlm>,
) -> Response {
    if !dns_subdomain(&input.name)
        || (input.api_key.is_none() && input.spec.credential_secret_ref.is_none())
        || (input.api_key.is_some() && input.spec.credential_secret_ref.is_some())
        || input
            .api_key
            .as_deref()
            .is_some_and(|key| !valid_api_key(key))
        || !valid(&input.spec)
    {
        return problem(StatusCode::BAD_REQUEST, "Invalid LLM");
    }
    let (client, base, token) = match context(&state, &agency).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    if let Some(key) = input.api_key.as_deref() {
        match store_api_key(&client, &base, &token, &agency, &input.name, key).await {
            Ok(reference) => input.spec.credential_secret_ref = Some(reference),
            Err(response) => return response,
        }
    }
    let payload = json!({"apiVersion":"paleglyph.com/v1alpha1","kind":"Llm","metadata":{"name":input.name},"spec":input.spec});
    let response = match client
        .post(collection(&base, &agency))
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
    Path((agency, name)): Path<(String, String)>,
    Json(mut input): Json<UpdateLlm>,
) -> Response {
    if !dns_subdomain(&name)
        || input.version.is_empty()
        || !valid(&input.spec)
        || (input.api_key.is_some() && input.spec.credential_secret_ref.is_some())
        || input
            .api_key
            .as_deref()
            .is_some_and(|key| !valid_api_key(key))
    {
        return problem(StatusCode::BAD_REQUEST, "Invalid LLM");
    }
    let (client, base, token) = match context(&state, &agency).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    if let Some(key) = input.api_key.as_deref() {
        match store_api_key(&client, &base, &token, &agency, &name, key).await {
            Ok(reference) => input.spec.credential_secret_ref = Some(reference),
            Err(response) => return response,
        }
    }
    let response = match client
        .patch(format!("{}/{name}", collection(&base, &agency)))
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
    Path((agency, name)): Path<(String, String)>,
    Json(input): Json<DeleteLlm>,
) -> Response {
    if !dns_subdomain(&name) || input.version.is_empty() {
        return problem(StatusCode::BAD_REQUEST, "Invalid LLM");
    }
    let (client, base, token) = match context(&state, &agency).await {
        Ok(c) => c,
        Err(e) => return e,
    };
    let url = format!("{}/{name}", collection(&base, &agency));
    let response = match client.delete(url).bearer_auth(token).json(&json!({"apiVersion":"v1","kind":"DeleteOptions","preconditions":{"resourceVersion":input.version}})).send().await { Ok(r) => r, Err(_) => return problem(StatusCode::SERVICE_UNAVAILABLE,"LLMs unavailable") };
    if !response.status().is_success() {
        return upstream(response.status());
    }
    StatusCode::NO_CONTENT.into_response()
}
pub fn routes(state: LlmsState) -> Router {
    Router::new()
        .route("/api/agencies/{agency}/llms", get(list).post(create))
        .route(
            "/api/agencies/{agency}/llms/{name}",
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
            credential_secret_ref: Some(SecretRef {
                name: "llm-credentials".into(),
                key: "api-key".into(),
            }),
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
        item.credential_secret_ref.as_mut().unwrap().name = "other/secret".into();
        assert!(!valid(&item));
        assert!(!valid_api_key("   "));
        assert!(!valid_api_key(&"x".repeat(16385)));
        assert!(valid_api_key("a-test-key"));
        let mut replacement = sample();
        replacement.credential_secret_ref = Some(SecretRef {
            name: "replacement".into(),
            key: "token".into(),
        });
        assert!(valid(&replacement));
        assert_eq!(
            serde_json::to_value(replacement).unwrap()["credentialSecretRef"]["name"],
            "replacement"
        );
        let mut omitted = sample();
        omitted.credential_secret_ref = None;
        assert!(valid(&omitted));
        assert!(
            serde_json::to_value(omitted)
                .unwrap()
                .get("credentialSecretRef")
                .is_none()
        );
    }
    #[tokio::test]
    async fn crud_scopes_access_and_uses_versions_without_exposing_secrets() {
        use axum::{extract::State, routing::get};
        use http_body_util::BodyExt;
        use std::sync::{Arc, Mutex};
        type Calls = Arc<Mutex<Vec<Value>>>;
        async fn agency() -> Json<Value> {
            Json(json!({"metadata":{"name":"one","uid":"uid"},"spec":{"name":"One"}}))
        }
        async fn namespace() -> Json<Value> {
            Json(json!({"metadata":{"labels":{"paleglyph.com/agency-uid":"uid"}}}))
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
            let mut spec = body["spec"].clone();
            if spec.get("credentialSecretRef").is_none() {
                spec["credentialSecretRef"] = json!({"name":"secret","key":"api-key"});
            }
            Json(json!({"metadata":{"name":"demo","resourceVersion":"2"},"spec":spec}))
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
            .route("/apis/paleglyph.com/v1alpha1/agencies/{name}", get(agency))
            .route("/api/v1/namespaces/{name}", get(namespace))
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{agency}/llms",
                get(list).post(create),
            )
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{agency}/llms/{name}",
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
        let created = call(&app, "POST", "/api/agencies/one/llms", spec).await;
        assert_eq!(created.status(), StatusCode::CREATED);
        let created_body: Value =
            serde_json::from_slice(&created.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(created_body.get("credentialSecretRef").is_none());
        assert_eq!(created_body["credentialsConfigured"], true);
        let response = call(&app, "GET", "/api/agencies/one/llms", json!({})).await;
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["items"][0]["defaultModel"], "m");
        assert!(body["items"][0].get("apiKey").is_none());
        assert!(body["items"][0].get("credentialSecretRef").is_none());
        assert_eq!(body["items"][0]["credentialsConfigured"], true);
        let change = json!({"version":"1","displayName":"Demo","url":"https://example.com","models":["m"],"defaultModel":"m"});
        let updated = call(&app, "PATCH", "/api/agencies/one/llms/demo", change).await;
        assert_eq!(updated.status(), StatusCode::OK);
        let updated_body: Value =
            serde_json::from_slice(&updated.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(updated_body.get("credentialSecretRef").is_none());
        assert_eq!(updated_body["credentialsConfigured"], true);
        assert_eq!(
            call(
                &app,
                "DELETE",
                "/api/agencies/one/llms/demo",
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
                "/api/agencies/one/llms/demo",
                json!({"version":"2"})
            )
            .await
            .status(),
            StatusCode::NO_CONTENT
        );
        let calls = calls.lock().unwrap();
        assert_eq!(calls[1]["metadata"]["resourceVersion"], "1");
        assert!(calls[1]["spec"].get("credentialSecretRef").is_none());
        assert_eq!(calls[3]["preconditions"]["resourceVersion"], "2");
        task.abort();
    }
    #[tokio::test]
    async fn api_key_is_write_only_and_rotation_does_not_overwrite_existing_secret() {
        use axum::{
            extract::State,
            routing::{get, post},
        };
        use http_body_util::BodyExt;
        use std::sync::{Arc, Mutex};
        #[derive(Clone, Default)]
        struct Cluster {
            secrets: Arc<Mutex<Vec<Value>>>,
            writes: Arc<Mutex<Vec<Value>>>,
        }
        async fn agency() -> Json<Value> {
            Json(json!({"metadata":{"name":"one","uid":"uid"},"spec":{"name":"One"}}))
        }
        async fn namespace() -> Json<Value> {
            Json(json!({"metadata":{"labels":{"paleglyph.com/agency-uid":"uid"}}}))
        }
        async fn secret(State(cluster): State<Cluster>, Json(body): Json<Value>) -> Json<Value> {
            let mut secrets = cluster.secrets.lock().unwrap();
            assert_eq!(body["immutable"], true);
            assert_eq!(body["metadata"]["generateName"], "llm-demo-");
            secrets.push(body);
            Json(json!({"metadata":{"name":format!("llm-demo-{}", secrets.len())}}))
        }
        async fn create(
            State(cluster): State<Cluster>,
            Json(body): Json<Value>,
        ) -> (StatusCode, Json<Value>) {
            cluster.writes.lock().unwrap().push(body.clone());
            (
                StatusCode::CREATED,
                Json(json!({"metadata":{"name":"demo","resourceVersion":"1"},"spec":body["spec"]})),
            )
        }
        async fn patch(State(cluster): State<Cluster>, Json(body): Json<Value>) -> Response {
            cluster.writes.lock().unwrap().push(body.clone());
            if body["metadata"]["resourceVersion"] != "1" {
                return StatusCode::CONFLICT.into_response();
            }
            Json(json!({"metadata":{"name":"demo","resourceVersion":"2"},"spec":body["spec"]}))
                .into_response()
        }
        let cluster = Cluster::default();
        let server = Router::new()
            .route("/apis/paleglyph.com/v1alpha1/agencies/{name}", get(agency))
            .route("/api/v1/namespaces/{name}", get(namespace))
            .route("/api/v1/namespaces/{agency}/secrets", post(secret))
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{agency}/llms",
                post(create),
            )
            .route(
                "/apis/paleglyph.com/v1alpha1/namespaces/{agency}/llms/{name}",
                axum::routing::patch(patch),
            )
            .with_state(cluster.clone());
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
        let spec = json!({"name":"demo","displayName":"Demo","url":"https://example.com","models":["m"],"defaultModel":"m","apiKey":"first-test-key"});
        let response = call(&app, "POST", "/api/agencies/one/llms", spec).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["credentialsConfigured"], true);
        assert!(!body.to_string().contains("first-test-key"));
        assert!(body.get("credentialSecretRef").is_none());
        let rotation = json!({"version":"1","displayName":"Demo","url":"https://example.com","models":["m"],"defaultModel":"m","apiKey":"second-test-key"});
        let response = call(&app, "PATCH", "/api/agencies/one/llms/demo", rotation).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(!body.to_string().contains("second-test-key"));
        assert!(body.get("credentialSecretRef").is_none());
        let secrets = cluster.secrets.lock().unwrap();
        assert_eq!(secrets.len(), 2);
        assert_eq!(secrets[0]["stringData"]["api-key"], "first-test-key");
        assert_eq!(secrets[1]["stringData"]["api-key"], "second-test-key");
        let writes = cluster.writes.lock().unwrap();
        assert_eq!(
            writes[0]["spec"]["credentialSecretRef"]["name"],
            "llm-demo-1"
        );
        assert_eq!(
            writes[1]["spec"]["credentialSecretRef"]["name"],
            "llm-demo-2"
        );
        assert!(writes.iter().all(|v| !v.to_string().contains("test-key")));
        task.abort();
    }
}
