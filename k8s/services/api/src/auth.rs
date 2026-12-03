use axum::{
    Json,
    extract::{Request, State},
    http::{Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashSet,
    env,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct ClerkAuth {
    issuer: String,
    parties: HashSet<String>,
    client: reqwest::Client,
    cache: Arc<Mutex<Option<CachedKeys>>>,
}
struct CachedKeys {
    keys: JwkSet,
    fetched: Instant,
}
#[derive(Debug, Deserialize)]
struct Claims {
    sub: String,
    sid: String,
    azp: Option<String>,
    sts: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Identity {
    pub user_id: String,
}

impl ClerkAuth {
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Self::new(
            env::var("CLERK_JWT_ISSUER")?,
            env::var("CLERK_AUTHORIZED_PARTIES")?,
        )
    }

    fn new(
        issuer: String,
        parties: String,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let issuer = issuer.trim().trim_end_matches('/').to_owned();
        let url = reqwest::Url::parse(&issuer)?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("CLERK_JWT_ISSUER must be an HTTPS origin".into());
        }
        let parties: HashSet<String> = parties
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if parties.is_empty() {
            return Err("CLERK_AUTHORIZED_PARTIES must list at least one allowed origin".into());
        }
        for party in &parties {
            let origin = reqwest::Url::parse(party)?;
            if !matches!(origin.scheme(), "http" | "https")
                || origin.host_str().is_none()
                || origin.path() != "/"
                || origin.query().is_some()
                || origin.fragment().is_some()
                || !origin.username().is_empty()
                || origin.password().is_some()
                || origin.origin().ascii_serialization() != *party
            {
                return Err(
                    "CLERK_AUTHORIZED_PARTIES entries must be exact HTTP(S) origins".into(),
                );
            }
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            issuer,
            parties,
            client,
            cache: Arc::new(Mutex::new(None)),
        })
    }

    async fn authenticate(&self, token: &str) -> Option<Identity> {
        let header = decode_header(token).ok()?;
        if header.alg != Algorithm::RS256 {
            return None;
        }
        let kid = header.kid?;
        if kid.len() > 256 {
            return None;
        }
        let mut cache = self.cache.lock().await;
        if cache
            .as_ref()
            .is_none_or(|entry| entry.fetched.elapsed() >= Duration::from_secs(300))
        {
            let url = format!("{}/.well-known/jwks.json", self.issuer);
            let response = self
                .client
                .get(url)
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?;
            let keys = response.json::<JwkSet>().await.ok()?;
            *cache = Some(CachedKeys {
                keys,
                fetched: Instant::now(),
            });
        }
        let jwk = cache.as_ref()?.keys.find(&kid)?;
        let key = DecodingKey::from_jwk(jwk).ok()?;
        drop(cache);
        self.verify(token, &key)
    }

    fn verify(&self, token: &str, key: &DecodingKey) -> Option<Identity> {
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&[&self.issuer]);
        validation.set_required_spec_claims(&["exp", "nbf", "iss", "sub"]);
        validation.validate_nbf = true;
        validation.validate_aud = false;
        validation.leeway = 0;
        let claims = decode::<Claims>(token, key, &validation).ok()?.claims;
        if claims.sub.is_empty()
            || claims.sid.is_empty()
            || claims.sts.as_deref() == Some("pending")
            || claims
                .azp
                .as_ref()
                .is_some_and(|party| !self.parties.contains(party))
        {
            return None;
        }
        Some(Identity {
            user_id: claims.sub,
        })
    }
}

pub async fn require_clerk(
    State(auth): State<ClerkAuth>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if request.method() == Method::GET && matches!(path, "/api/health/live" | "/api/health/ready") {
        return next.run(request).await;
    }
    let bearer = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "));
    if let Some(token) = bearer.filter(|token| !token.is_empty() && token.len() <= 16384)
        && let Some(identity) = auth.authenticate(token).await
    {
        request.extensions_mut().insert(identity);
        return next.run(request).await;
    }
    (
        StatusCode::UNAUTHORIZED,
        [
            (header::CONTENT_TYPE, "application/problem+json"),
            (header::WWW_AUTHENTICATE, "Bearer"),
        ],
        Json(json!({"type":"about:blank","title":"Unauthorized","status":401})),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use jsonwebtoken::{EncodingKey, Header, encode};
    use std::{
        fs,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };
    use tower::ServiceExt;

    // The key exists only in a temporary directory and is generated for this test run.
    fn keys() -> (EncodingKey, JwkSet) {
        let directory =
            std::env::temp_dir().join(format!("agent-platform-auth-test-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let private = directory.join("test-key.pem");
        let output = Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "RSA",
                "-pkeyopt",
                "rsa_keygen_bits:2048",
                "-out",
            ])
            .arg(&private)
            .output()
            .unwrap();
        assert!(output.status.success());
        let pem = fs::read(&private).unwrap();
        let modulus = Command::new("openssl")
            .args(["rsa", "-noout", "-modulus", "-in"])
            .arg(&private)
            .output()
            .unwrap();
        assert!(modulus.status.success());
        let hex = String::from_utf8(modulus.stdout).unwrap();
        let hex = hex.trim().strip_prefix("Modulus=").unwrap();
        let bytes: Vec<u8> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        let jwks = serde_json::from_value(json!({"keys":[{"kty":"RSA","kid":"test-key","use":"sig","alg":"RS256","n":URL_SAFE_NO_PAD.encode(bytes),"e":"AQAB"}]})).unwrap();
        fs::remove_dir_all(directory).unwrap();
        (EncodingKey::from_rsa_pem(&pem).unwrap(), jwks)
    }
    fn token(key: &EncodingKey, claims: serde_json::Value) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("test-key".into());
        encode(&header, &claims, key).unwrap()
    }
    #[tokio::test]
    async fn protected_routes_require_valid_clerk_session() {
        let (key, keys) = keys();
        let auth = ClerkAuth::new(
            "https://clerk.example.com".into(),
            "https://app.example.com".into(),
        )
        .unwrap();
        *auth.cache.lock().await = Some(CachedKeys {
            keys,
            fetched: Instant::now(),
        });
        let router = crate::app(auth);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let valid = json!({"iss":"https://clerk.example.com","sub":"user_123","sid":"sess_123","azp":"https://app.example.com","nbf":now-1,"exp":now+60});
        for path in ["/api/health/live", "/api/health/ready"] {
            assert_eq!(
                router
                    .clone()
                    .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                    .await
                    .unwrap()
                    .status(),
                StatusCode::OK
            );
        }
        for path in [
            "/api/me",
            "/api/unknown",
            "/api/agencies",
            "/api/agencies/default/one",
            "/api/agencies/one",
            "/api/agencies/one/roles",
            "/api/agencies/one/llms",
            "/api/agencies/one/mcp-servers",
        ] {
            assert_eq!(
                router
                    .clone()
                    .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                    .await
                    .unwrap()
                    .status(),
                StatusCode::UNAUTHORIZED
            );
        }
        for method in ["POST", "PATCH", "DELETE"] {
            let path = if method == "POST" {
                "/api/agencies/one/roles"
            } else {
                "/api/agencies/one/roles/role"
            };
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(path)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from("{}"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/me")
                    .header(
                        header::AUTHORIZATION,
                        format!("Bearer {}", token(&key, valid.clone())),
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            json!({"userId":"user_123"})
        );
        for (claim, value) in [
            ("iss", json!("https://wrong.example.com")),
            ("azp", json!("https://evil.example.com")),
            ("exp", json!(now - 1)),
            ("nbf", json!(now + 60)),
            ("sts", json!("pending")),
            ("sid", json!("")),
        ] {
            let mut invalid = valid.clone();
            invalid[claim] = value;
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/api/me")
                        .header(
                            header::AUTHORIZATION,
                            format!("Bearer {}", token(&key, invalid)),
                        )
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{claim}");
        }
        let mut tampered = token(&key, valid);
        let signature_start = tampered.rfind('.').unwrap() + 1;
        let replacement = if &tampered[signature_start..signature_start + 1] == "A" {
            "B"
        } else {
            "A"
        };
        tampered.replace_range(signature_start..signature_start + 1, replacement);
        assert_eq!(
            router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/api/me")
                        .header(header::AUTHORIZATION, format!("Bearer {tampered}"))
                        .body(Body::empty())
                        .unwrap()
                )
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/api/me")
                        .header(header::AUTHORIZATION, "Bearer invalid")
                        .body(Body::empty())
                        .unwrap()
                )
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            router
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/health/live")
                        .body(Body::empty())
                        .unwrap()
                )
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }
    #[test]
    fn configuration_rejects_missing_or_unsafe_values() {
        assert!(
            ClerkAuth::new(
                "http://clerk.example.com".into(),
                "https://app.example.com".into()
            )
            .is_err()
        );
        assert!(ClerkAuth::new("https://clerk.example.com".into(), "".into()).is_err());
        assert!(
            ClerkAuth::new(
                "https://clerk.example.com/path".into(),
                "https://app.example.com".into()
            )
            .is_err()
        );
        assert!(
            ClerkAuth::new(
                "https://clerk.example.com".into(),
                "https://app.example.com/path".into()
            )
            .is_err()
        );
    }
}
