use async_trait::async_trait;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const FINALIZER: &str = "paleglyph.com/project-namespaces";
const OWNER: &str = "paleglyph.com/project-uid";
const POD_ROLE: &str = "paleglyph.com/workload-role";
const QUOTA: &str = "agent-platform-limits";
const SQUID_CONFIG: &str = "http_port 3128\nhttp_access deny all\nvisible_hostname squid\n";

#[async_trait]
pub trait Api: Send + Sync {
    async fn get(&self, path: &str, optional: bool) -> Result<Option<Value>>;
    async fn post(&self, path: &str, body: Value) -> Result<()>;
    async fn patch(&self, path: &str, body: Value) -> Result<()>;
    async fn delete(&self, path: &str, body: Value) -> Result<()>;
}
fn enc(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}
fn required<'a>(value: &'a Value, path: &str) -> Result<&'a str> {
    value
        .pointer(path)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Missing string {path}").into())
}
fn metadata(name: &str, uid: &str) -> Value {
    json!({"name":name,"labels":{OWNER:uid}})
}
fn delete_options(value: &Value) -> Result<Value> {
    Ok(
        json!({"apiVersion":"v1","kind":"DeleteOptions","preconditions":{"uid":required(value,"/metadata/uid")?,"resourceVersion":required(value,"/metadata/resourceVersion")?}}),
    )
}
fn owned(value: &Value, uid: &str) -> bool {
    value["metadata"]["labels"][OWNER].as_str() == Some(uid)
}
async fn get_required(api: &impl Api, path: &str) -> Result<Value> {
    api.get(path, false)
        .await?
        .ok_or_else(|| format!("Missing response for {path}").into())
}
async fn finalizers(api: &impl Api, path: &str, project: &Value, list: &[String]) -> Result<()> {
    api.patch(path, json!({"metadata":{"resourceVersion":required(project,"/metadata/resourceVersion")?,"finalizers":list}})).await
}
async fn delete_namespace(api: &impl Api, ns: &Value, uid: &str) -> Result<()> {
    let name = required(ns, "/metadata/name")?;
    // Continue cleanup even when Kubernetes has already marked the namespace terminating.
    // Only delete the controller's known resources when their ownership label matches.
    for resource in [
        "squid-proxy",
        "mcp-gateway",
        "llm-gateway",
        "squid-reverse-proxy",
    ] {
        delete_legacy(
            api,
            &format!(
                "/apis/apps/v1/namespaces/{}/deployments/{resource}",
                enc(name)
            ),
            uid,
        )
        .await?;
        delete_legacy(
            api,
            &format!("/api/v1/namespaces/{}/services/{resource}", enc(name)),
            uid,
        )
        .await?;
    }
    if !ns["metadata"]["deletionTimestamp"].is_null() {
        return Ok(());
    }
    api.delete(
        &format!("/api/v1/namespaces/{}", enc(name)),
        delete_options(ns)?,
    )
    .await
}
fn valid_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0].is_ascii_lowercase_or_digit()
        && b[b.len() - 1].is_ascii_lowercase_or_digit()
        && b.iter()
            .all(|c| c.is_ascii_lowercase_or_digit() || *c == b'-')
}
trait LowercaseOrDigit {
    fn is_ascii_lowercase_or_digit(&self) -> bool;
}
impl LowercaseOrDigit for u8 {
    fn is_ascii_lowercase_or_digit(&self) -> bool {
        self.is_ascii_lowercase() || self.is_ascii_digit()
    }
}

pub async fn reconcile(api: &impl Api, project: &Value) -> Result<()> {
    let name = required(project, "/metadata/name")?;
    let uid = required(project, "/metadata/uid")?;
    let path = format!("/apis/paleglyph.com/v1alpha1/projects/{}", enc(name));
    let mut finals: Vec<String> = project["metadata"]["finalizers"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let deleting = !project["metadata"]["deletionTimestamp"].is_null();
    if deleting && !finals.iter().any(|f| f == FINALIZER) {
        return Ok(());
    }
    if !deleting && !finals.iter().any(|f| f == FINALIZER) {
        finals.push(FINALIZER.into());
        return finalizers(api, &path, project, &finals).await;
    }
    let list = get_required(
        api,
        &format!(
            "/api/v1/namespaces?labelSelector={}",
            enc(&format!("{OWNER}={uid}"))
        ),
    )
    .await?;
    let existing = list["items"].as_array().ok_or("Missing namespace items")?;
    if deleting {
        for ns in existing {
            delete_namespace(api, ns, uid).await?;
        }
        if existing.is_empty() {
            finals.retain(|f| f != FINALIZER);
            finalizers(api, &path, project, &finals).await?;
        }
        return Ok(());
    }
    let mut desired = BTreeMap::new();
    desired.insert(name.to_owned(), None);
    let mut services = HashSet::new();
    if let Some(agents) = project["spec"]["agentNamespaces"].as_array() {
        for agent in agents {
            let agent_name = required(agent, "/name")?;
            let ns = format!("{name}--{agent_name}");
            let svc = format!("{ns}--services");
            if desired.contains_key(&ns) || desired.contains_key(&svc) || ns == svc {
                return Err("Duplicate namespace name".into());
            }
            let limits = agent
                .get("resourceLimits")
                .filter(|v| !v.is_null())
                .ok_or("Missing resourceLimits")?
                .clone();
            // Validate limits before creating any resources.
            required(&limits, "/cpu")?;
            required(&limits, "/memory")?;
            desired.insert(ns, Some(limits));
            desired.insert(svc.clone(), None);
            services.insert(svc);
        }
    }
    for ns in desired.keys() {
        if !valid_name(ns) {
            return Err(format!(
                "Generated namespace name '{ns}' must be a DNS label of at most 63 characters"
            )
            .into());
        }
    }
    for (ns, limits) in &desired {
        let path = format!("/api/v1/namespaces/{}", enc(ns));
        match api.get(&path, true).await? {
            None => {
                api.post(
                    "/api/v1/namespaces",
                    json!({"apiVersion":"v1","kind":"Namespace","metadata":metadata(ns,uid)}),
                )
                .await?
            }
            Some(current) if !owned(&current, uid) => {
                return Err(format!("Namespace '{ns}' is not owned by project UID {uid}").into());
            }
            Some(current) if !current["metadata"]["deletionTimestamp"].is_null() => {
                return Err(format!("Namespace '{ns}' is terminating").into());
            }
            _ => {}
        }
        if let Some(limits) = limits {
            quota(api, ns, uid, limits).await?;
        }
        if services.contains(ns) {
            reconcile_services(api, ns, uid).await?;
        }
    }
    for ns in existing {
        if !desired.contains_key(required(ns, "/metadata/name")?) {
            delete_namespace(api, ns, uid).await?;
        }
    }
    Ok(())
}

async fn quota(api: &impl Api, ns: &str, uid: &str, limits: &Value) -> Result<()> {
    let collection = format!("/api/v1/namespaces/{}/resourcequotas", enc(ns));
    let path = format!("{collection}/{QUOTA}");
    let current = api.get(&path, true).await?;
    if current.as_ref().is_some_and(|v| !owned(v, uid)) {
        return Err(format!("ResourceQuota in '{ns}' is not owned by this Project").into());
    }
    let hard =
        json!({"limits.cpu":required(limits,"/cpu")?,"limits.memory":required(limits,"/memory")?});
    match current {
        None => api.post(&collection, json!({"apiVersion":"v1","kind":"ResourceQuota","metadata":metadata(QUOTA,uid),"spec":{"hard":hard}})).await?,
        Some(current) if current["spec"]["hard"]["limits.cpu"] != hard["limits.cpu"] || current["spec"]["hard"]["limits.memory"] != hard["limits.memory"] => api.patch(&path, json!({"metadata":{"resourceVersion":required(&current,"/metadata/resourceVersion")?},"spec":{"hard":hard}})).await?,
        _ => {}
    }
    Ok(())
}

fn contains_desired(actual: &Value, desired: &Value) -> bool {
    match desired {
        Value::Object(map) => actual.as_object().is_some_and(|actual| {
            map.iter()
                .all(|(key, value)| actual.get(key).is_some_and(|v| contains_desired(v, value)))
        }),
        Value::Array(array) => actual.as_array().is_some_and(|a| {
            a.len() == array.len() && a.iter().zip(array).all(|(a, b)| contains_desired(a, b))
        }),
        _ => actual == desired,
    }
}
async fn ensure(api: &impl Api, collection: &str, uid: &str, mut desired: Value) -> Result<()> {
    let name = required(&desired, "/metadata/name")?.to_owned();
    let path = format!("{collection}/{}", enc(&name));
    match api.get(&path, true).await? {
        None => api.post(collection, desired).await?,
        Some(current) => {
            if !owned(&current, uid) {
                return Err(format!(
                    "{} '{name}' is not owned by project UID {uid}",
                    desired["kind"]
                )
                .into());
            }
            if !contains_desired(&current, &desired) {
                desired["metadata"]["resourceVersion"] =
                    required(&current, "/metadata/resourceVersion")?.into();
                api.patch(&path, desired).await?;
            }
        }
    }
    Ok(())
}
async fn delete_legacy(api: &impl Api, path: &str, uid: &str) -> Result<()> {
    if let Some(current) = api.get(path, true).await?
        && owned(&current, uid)
    {
        api.delete(path, delete_options(&current)?).await?;
    }
    Ok(())
}
pub async fn reconcile_services(api: &impl Api, ns: &str, uid: &str) -> Result<()> {
    let core = format!("/api/v1/namespaces/{}", enc(ns));
    let apps = format!("/apis/apps/v1/namespaces/{}", enc(ns));
    ensure(api, &format!("{core}/configmaps"), uid, json!({"apiVersion":"v1","kind":"ConfigMap","metadata":metadata("squid-config",uid),"data":{"squid.conf":SQUID_CONFIG}})).await?;
    for (name, image, port, role) in [
        ("squid-proxy", "ubuntu/squid:6.6-24.04_beta", 3128, "proxy"),
        (
            "mcp-gateway",
            "hashicorp/http-echo:1.0.0",
            5678,
            "mcp-gateway",
        ),
        (
            "llm-gateway",
            "hashicorp/http-echo:1.0.0",
            5678,
            "llm-gateway",
        ),
    ] {
        let labels = json!({"app.kubernetes.io/name":name,OWNER:uid});
        let mut pod_labels = labels.clone();
        pod_labels[POD_ROLE] = role.into();
        let mut container =
            json!({"name":name,"image":image,"ports":[{"containerPort":port,"protocol":"TCP"}]});
        let mut pod = json!({"automountServiceAccountToken":false});
        let mut annotations = json!({});
        if name == "squid-proxy" {
            container["volumeMounts"] = json!([{"name":"squid-config","mountPath":"/etc/squid/squid.conf","subPath":"squid.conf","readOnly":true}]);
            pod["volumes"] = json!([{"name":"squid-config","configMap":{"name":"squid-config"}}]);
            annotations["paleglyph.com/squid-config-hash"] =
                format!("{:x}", Sha256::digest(SQUID_CONFIG.as_bytes())).into();
        } else {
            container["args"] = json!([format!("-text=hello from {name}")]);
        }
        pod["containers"] = json!([container]);
        let deployment = json!({"apiVersion":"apps/v1","kind":"Deployment","metadata":metadata(name,uid),"spec":{"replicas":1,"selector":{"matchLabels":labels},"template":{"metadata":{"labels":pod_labels,"annotations":annotations},"spec":pod}}});
        let service = json!({"apiVersion":"v1","kind":"Service","metadata":metadata(name,uid),"spec":{"type":"ClusterIP","selector":labels,"ports":[{"name":"http","port":port,"targetPort":port,"protocol":"TCP"}]}});
        ensure(api, &format!("{apps}/deployments"), uid, deployment).await?;
        ensure(api, &format!("{core}/services"), uid, service).await?;
    }
    delete_legacy(api, &format!("{core}/services/squid-reverse-proxy"), uid).await?;
    delete_legacy(api, &format!("{apps}/deployments/squid-reverse-proxy"), uid).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
