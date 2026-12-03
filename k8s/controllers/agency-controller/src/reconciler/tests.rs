use super::*;
use percent_encoding::percent_decode_str;
use std::sync::Mutex;

#[derive(Default)]
struct Fake {
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    objects: BTreeMap<String, Value>,
    patches: Vec<(String, Value)>,
    deletes: Vec<String>,
}
fn decode(path: &str) -> String {
    percent_decode_str(path).decode_utf8_lossy().into_owned()
}
#[async_trait]
impl Api for Fake {
    async fn get(&self, path: &str, optional: bool) -> Result<Option<Value>> {
        let path = decode(path);
        let state = self.state.lock().unwrap();
        if path.starts_with("/api/v1/namespaces?labelSelector=") {
            let uid = path.split('=').next_back().unwrap();
            let items: Vec<_> = state
                .objects
                .iter()
                .filter(|(p, v)| {
                    p.starts_with("/api/v1/namespaces/")
                        && p.matches('/').count() == 4
                        && owned(v, uid)
                })
                .map(|(_, v)| v.clone())
                .collect();
            return Ok(Some(json!({"items":items})));
        }
        match state.objects.get(&path) {
            Some(v) => Ok(Some(v.clone())),
            None if optional => Ok(None),
            None => Err(format!("missing {path}").into()),
        }
    }
    async fn post(&self, path: &str, mut body: Value) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let path = decode(path);
        let name = required(&body, "/metadata/name")?.to_owned();
        body["metadata"]["uid"] = format!("uid-{name}").into();
        body["metadata"]["resourceVersion"] = "1".into();
        state.objects.insert(format!("{path}/{name}"), body);
        Ok(())
    }
    async fn patch(&self, path: &str, body: Value) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let path = decode(path);
        if let Some(existing) = state.objects.get_mut(&path) {
            let uid = existing["metadata"]["uid"].clone();
            *existing = body.clone();
            existing["metadata"]["uid"] = uid;
        }
        state.patches.push((path, body));
        Ok(())
    }
    async fn delete(&self, path: &str, body: Value) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let path = decode(path);
        if let Some(existing) = state.objects.get(&path) {
            assert_eq!(body["preconditions"]["uid"], existing["metadata"]["uid"]);
            assert_eq!(
                body["preconditions"]["resourceVersion"],
                existing["metadata"]["resourceVersion"]
            );
        }
        state.objects.remove(&path);
        state.deletes.push(path);
        Ok(())
    }
}
fn agency() -> Value {
    json!({"metadata":{"name":"sample","uid":"agency-uid","resourceVersion":"1","finalizers":[FINALIZER]},"spec":{"agentNamespaces":[{"name":"worker","resourceLimits":{"cpu":"2","memory":"4Gi"}}]}})
}
#[tokio::test]
async fn finalizer_provision_repair_and_delete() {
    let api = Fake::default();
    let mut p = agency();
    p["metadata"]["finalizers"] = json!([]);
    reconcile(&api, &p).await.unwrap();
    {
        let s = api.state.lock().unwrap();
        assert!(s.objects.is_empty());
        assert_eq!(
            s.patches[0].0,
            "/apis/paleglyph.com/v1alpha1/agencies/sample"
        );
        assert_eq!(s.patches[0].1["metadata"]["finalizers"], json!([FINALIZER]));
    }
    p = agency();
    reconcile(&api, &p).await.unwrap();
    let patches_before = api.state.lock().unwrap().patches.len();
    reconcile(&api, &p).await.unwrap();
    assert_eq!(api.state.lock().unwrap().patches.len(), patches_before);
    let service = "/api/v1/namespaces/sample--worker--services/services/llm-gateway";
    let deployment = "/apis/apps/v1/namespaces/sample--worker--services/deployments/mcp-gateway";
    {
        let mut s = api.state.lock().unwrap();
        assert!(s.objects.contains_key("/api/v1/namespaces/sample"));
        assert_eq!(
            s.objects["/api/v1/namespaces/sample--worker/resourcequotas/agent-platform-limits"]["spec"]
                ["hard"]["limits.memory"],
            "4Gi"
        );
        assert!(s.objects.contains_key(service));
        s.objects.get_mut(deployment).unwrap()["spec"]["template"]["spec"]["containers"][0]["image"] =
            "modified".into();
    }
    reconcile(&api, &p).await.unwrap();
    {
        let s = api.state.lock().unwrap();
        assert_eq!(
            s.objects[deployment]["spec"]["template"]["spec"]["containers"][0]["image"],
            "hashicorp/http-echo:1.0.0"
        );
    }
    p["spec"]["agentNamespaces"] = json!([]);
    reconcile(&api, &p).await.unwrap();
    {
        let s = api.state.lock().unwrap();
        assert!(
            s.deletes
                .contains(&"/api/v1/namespaces/sample--worker".into())
        );
        assert!(
            s.deletes
                .contains(&"/api/v1/namespaces/sample--worker--services".into())
        );
    }
    p["metadata"]["deletionTimestamp"] = "2026-01-01T00:00:00Z".into();
    reconcile(&api, &p).await.unwrap();
    reconcile(&api, &p).await.unwrap();
    let s = api.state.lock().unwrap();
    assert_eq!(
        s.patches.last().unwrap().1["metadata"]["finalizers"],
        json!([])
    );
}
#[tokio::test]
async fn refuses_collisions_and_invalid_names_before_creating() {
    let api = Fake::default();
    let mut p = agency();
    p["spec"]["agentNamespaces"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"worker--services","resourceLimits":{"cpu":"2","memory":"4Gi"}}));
    assert!(reconcile(&api, &p).await.is_err());
    assert!(api.state.lock().unwrap().objects.is_empty());
    p = agency();
    p["spec"]["agentNamespaces"][0]["name"] = "a".repeat(55).into();
    assert!(reconcile(&api, &p).await.is_err());
    assert!(api.state.lock().unwrap().objects.is_empty());
    api.state.lock().unwrap().objects.insert(
        "/api/v1/namespaces/sample".into(),
        json!({"metadata":{"name":"sample","labels":{OWNER:"other"}}}),
    );
    assert!(reconcile(&api, &agency()).await.is_err());
}
#[tokio::test]
async fn does_not_adopt_or_delete_unowned_resources() {
    let api = Fake::default();
    let ns = "sample--worker--services";
    let old = format!("/api/v1/namespaces/{ns}/services/squid-reverse-proxy");
    api.state.lock().unwrap().objects.insert(
        old.clone(),
        json!({"metadata":{"uid":"old","resourceVersion":"1","labels":{OWNER:"other"}}}),
    );
    reconcile_services(&api, ns, "agency-uid").await.unwrap();
    assert!(api.state.lock().unwrap().objects.contains_key(&old));
    api.state.lock().unwrap().objects.get_mut(&old).unwrap()["metadata"]["labels"][OWNER] =
        "agency-uid".into();
    reconcile_services(&api, ns, "agency-uid").await.unwrap();
    assert!(!api.state.lock().unwrap().objects.contains_key(&old));
    let service = format!("/api/v1/namespaces/{ns}/services/llm-gateway");
    api.state.lock().unwrap().objects.get_mut(&service).unwrap()["metadata"]["labels"][OWNER] =
        "other".into();
    assert!(reconcile_services(&api, ns, "agency-uid").await.is_err());
}

#[tokio::test]
async fn deletion_cleans_owned_services_even_in_terminating_namespaces() {
    let api = Fake::default();
    let mut p = agency();
    reconcile(&api, &p).await.unwrap();
    let namespace = "/api/v1/namespaces/sample--worker--services";
    let deployment = "/apis/apps/v1/namespaces/sample--worker--services/deployments/mcp-gateway";
    let service = "/api/v1/namespaces/sample--worker--services/services/llm-gateway";
    let unowned = "/apis/apps/v1/namespaces/sample--worker--services/deployments/llm-gateway";
    {
        let mut state = api.state.lock().unwrap();
        state.objects.get_mut(namespace).unwrap()["metadata"]["deletionTimestamp"] =
            "2026-01-01T00:00:00Z".into();
        state.objects.get_mut(unowned).unwrap()["metadata"]["labels"][OWNER] =
            "another-agency".into();
    }
    p["metadata"]["deletionTimestamp"] = "2026-01-01T00:00:00Z".into();
    reconcile(&api, &p).await.unwrap();
    {
        let state = api.state.lock().unwrap();
        assert!(state.deletes.contains(&deployment.into()));
        assert!(state.deletes.contains(&service.into()));
        assert!(state.objects.contains_key(unowned));
        assert!(!state.deletes.contains(&namespace.into()));
        assert!(
            state.patches.is_empty(),
            "finalizer must remain while the namespace exists"
        );
    }
    // Repeated reconciliation is safe and keeps waiting for Kubernetes finalization.
    reconcile(&api, &p).await.unwrap();
    assert!(api.state.lock().unwrap().patches.is_empty());
}

#[tokio::test]
async fn service_role_labels_are_added_without_changing_selectors() {
    let api = Fake::default();
    let ns = "sample--worker--services";
    reconcile_services(&api, ns, "agency-uid").await.unwrap();
    for (name, expected) in [
        ("llm-gateway", "llm-gateway"),
        ("mcp-gateway", "mcp-gateway"),
        ("squid-proxy", "proxy"),
    ] {
        let path = format!("/apis/apps/v1/namespaces/{ns}/deployments/{name}");
        let mut state = api.state.lock().unwrap();
        let deployment = state.objects.get_mut(&path).unwrap();
        assert_eq!(
            deployment["spec"]["template"]["metadata"]["labels"][POD_ROLE],
            expected
        );
        assert!(deployment["spec"]["selector"]["matchLabels"][POD_ROLE].is_null());
        deployment["spec"]["template"]["metadata"]["labels"]
            .as_object_mut()
            .unwrap()
            .remove(POD_ROLE);
    }
    reconcile_services(&api, ns, "agency-uid").await.unwrap();
    let state = api.state.lock().unwrap();
    for (name, expected) in [
        ("llm-gateway", "llm-gateway"),
        ("mcp-gateway", "mcp-gateway"),
        ("squid-proxy", "proxy"),
    ] {
        let path = format!("/apis/apps/v1/namespaces/{ns}/deployments/{name}");
        let patch = state.patches.iter().find(|(p, _)| p == &path).unwrap();
        assert_eq!(
            patch.1["spec"]["template"]["metadata"]["labels"][POD_ROLE],
            expected
        );
        assert!(patch.1["spec"]["selector"]["matchLabels"][POD_ROLE].is_null());
    }
}

#[tokio::test]
async fn legacy_project_namespace_is_not_adopted() {
    let api = Fake::default();
    api.state.lock().unwrap().objects.insert(
        "/api/v1/namespaces/sample".into(),
        json!({"metadata":{"name":"sample","labels":{"paleglyph.com/project-uid":"legacy-project-uid"}}}),
    );
    assert!(reconcile(&api, &agency()).await.is_err());
    let state = api.state.lock().unwrap();
    assert!(state.deletes.is_empty());
    assert_eq!(
        state.objects["/api/v1/namespaces/sample"]["metadata"]["labels"]["paleglyph.com/project-uid"],
        "legacy-project-uid"
    );
}
