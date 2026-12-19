//! Authentication for targets, the judge and shadow candidates.
//!
//! auth: type none | bearer | header | gcp_access_token | gcp_id_token
//!
//! GCP tokens come from the metadata server (GCE, GKE, Cloud Run, Cloud Build), a service-account
//! key named by GOOGLE_APPLICATION_CREDENTIALS, or the gcloud CLI on a laptop. Tokens are cached,
//! refreshed 5 minutes before expiry, and refreshed at once when the endpoint answers 401.

use crate::error::{Error, Result};
use crate::py;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const CLOUD_PLATFORM: &str = "https://www.googleapis.com/auth/cloud-platform";
const REFRESH_MARGIN_S: f64 = 300.0;
const METADATA: &str = "http://metadata.google.internal/computeMetadata/v1";

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

enum Kind {
    None,
    Static(String, String),
    Access {
        scopes: Vec<String>,
        impersonate: Option<String>,
    },
    Id {
        audience: String,
        impersonate: Option<String>,
    },
}

pub struct Auth {
    kind: Kind,
    cache: Mutex<(Option<String>, f64)>,
}

impl Default for Auth {
    fn default() -> Self {
        Auth::none()
    }
}

impl Auth {
    pub fn none() -> Auth {
        Auth {
            kind: Kind::None,
            cache: Mutex::new((None, 0.0)),
        }
    }

    fn with(kind: Kind) -> Auth {
        Auth {
            kind,
            cache: Mutex::new((None, 0.0)),
        }
    }

    /// The headers to add to a request (fetching or refreshing a token when needed).
    pub fn headers(&self) -> Result<Vec<(String, String)>> {
        match &self.kind {
            Kind::None => Ok(vec![]),
            Kind::Static(h, v) => Ok(vec![(h.clone(), v.clone())]),
            _ => {
                let mut c = self.cache.lock().unwrap_or_else(|p| p.into_inner());
                if c.0.is_none() || now() > c.1 - REFRESH_MARGIN_S {
                    let (tok, exp) = self.fetch()?;
                    *c = (Some(tok), exp);
                }
                Ok(vec![(
                    "Authorization".into(),
                    format!("Bearer {}", c.0.clone().unwrap_or_default()),
                )])
            }
        }
    }

    pub fn invalidate(&self) {
        let mut c = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        c.0 = None;
    }

    fn fetch(&self) -> Result<(String, f64)> {
        match &self.kind {
            Kind::Access {
                scopes,
                impersonate,
            } => access_token(scopes, impersonate.as_deref()),
            Kind::Id {
                audience,
                impersonate,
            } => id_token(audience, impersonate.as_deref()),
            _ => Ok((String::new(), now() + 3000.0)),
        }
    }
}

fn gcloud(args: &[String]) -> Result<String> {
    let out = std::process::Command::new("gcloud")
        .args(args)
        .output()
        .map_err(|_| {
            Error::Auth(
                "neither google-auth (pip install 'aiqa[gcp]') nor gcloud is available".into(),
            )
        })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(Error::Auth(format!(
            "gcloud {} failed: {}",
            args.iter().take(3).cloned().collect::<Vec<_>>().join(" "),
            py::head(py::strip(&err), 300)
        )));
    }
    Ok(py::strip(&String::from_utf8_lossy(&out.stdout)).to_string())
}

fn metadata(path: &str) -> Option<String> {
    let host = std::env::var("GCE_METADATA_HOST")
        .map(|h| format!("http://{h}/computeMetadata/v1"))
        .unwrap_or(METADATA.into());
    let url = format!("{host}/{path}");
    let resp = crate::http::builder(&url)
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .get(&url)
        .set("Metadata-Flavor", "Google")
        .call()
        .ok()?;
    resp.into_string().ok()
}

fn on_gcp() -> bool {
    std::env::var("GCE_METADATA_HOST").is_ok() || metadata("project/project-id").is_some()
}

/// A service-account key file named by GOOGLE_APPLICATION_CREDENTIALS, if there is one.
fn service_account_key() -> Option<Value> {
    let p = std::env::var("GOOGLE_APPLICATION_CREDENTIALS").ok()?;
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    (v.get("type").and_then(Value::as_str) == Some("service_account")).then_some(v)
}

fn sa_jwt(key: &Value, claims: Value) -> Result<String> {
    let pem = key
        .get("private_key")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let enc = jsonwebtoken::EncodingKey::from_rsa_pem(pem.as_bytes())
        .map_err(|e| Error::Auth(e.to_string()))?;
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
    header.kid = key
        .get("private_key_id")
        .and_then(Value::as_str)
        .map(String::from);
    jsonwebtoken::encode(&header, &claims, &enc).map_err(|e| Error::Auth(e.to_string()))
}

fn sa_exchange(key: &Value, extra: Value) -> Result<Value> {
    let iat = now() as i64;
    let mut claims = json!({"iss": key["client_email"], "aud": "https://oauth2.googleapis.com/token", "iat": iat, "exp": iat + 3600});
    if let (Some(c), Some(e)) = (claims.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            c.insert(k.clone(), v.clone());
        }
    }
    let jwt = sa_jwt(key, claims)?;
    let token_url = "https://oauth2.googleapis.com/token";
    let resp = crate::http::builder(token_url)
        .build()
        .post(token_url)
        .send_form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", &jwt),
        ])
        .map_err(|e| Error::Auth(e.to_string()))?;
    resp.into_json::<Value>()
        .map_err(|e| Error::Auth(e.to_string()))
}

/// The token of the credentials the process runs as (no impersonation).
fn source_access_token(scopes: &[String]) -> Result<(String, f64)> {
    if let Some(key) = service_account_key() {
        let v = sa_exchange(&key, json!({"scope": scopes.join(" ")}))?;
        let tok = v
            .get("access_token")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let exp = now()
            + v.get("expires_in")
                .and_then(Value::as_f64)
                .unwrap_or(3000.0);
        return Ok((tok, exp));
    }
    if on_gcp() {
        let body = metadata(&format!(
            "instance/service-accounts/default/token?scopes={}",
            scopes.join(",")
        ))
        .ok_or_else(|| Error::Auth("metadata server did not return a token".into()))?;
        let v: Value = serde_json::from_str(&body).map_err(|e| Error::Auth(e.to_string()))?;
        let tok = v
            .get("access_token")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let exp = now()
            + v.get("expires_in")
                .and_then(Value::as_f64)
                .unwrap_or(3000.0);
        return Ok((tok, exp));
    }
    Err(Error::Auth(NO_ADC.into()))
}

/// `google.auth.exceptions.DefaultCredentialsError` from `google.auth.default()`.
const NO_ADC: &str = "Your default credentials were not found. To set up Application Default Credentials, see \
https://cloud.google.com/docs/authentication/external/set-up-adc for more information.";
/// The same error from `id_token.fetch_id_token()`.
const NO_ID_CREDS: &str = "Neither metadata server or valid service account credentials are found.";

fn iam(sa: &str, method: &str, body: Value, source: &str) -> Result<Value> {
    let url = format!(
        "https://iamcredentials.googleapis.com/v1/projects/-/serviceAccounts/{sa}:{method}"
    );
    let resp = crate::http::builder(&url)
        .build()
        .post(&url)
        .set("Authorization", &format!("Bearer {source}"))
        .send_json(body)
        .map_err(|e| Error::Auth(e.to_string()))?;
    resp.into_json::<Value>()
        .map_err(|e| Error::Auth(e.to_string()))
}

fn access_token(scopes: &[String], impersonate: Option<&str>) -> Result<(String, f64)> {
    // The `aiqa[gcp]` install (google-auth present, as in the Docker image): no gcloud fallback.
    let direct = || -> Result<(String, f64)> {
        match impersonate {
            None => source_access_token(scopes),
            Some(sa) => {
                let src = source_access_token(scopes)?;
                let v = iam(
                    sa,
                    "generateAccessToken",
                    json!({"scope": scopes, "lifetime": "3600s"}),
                    &src.0,
                )?;
                Ok((
                    v.get("accessToken")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    now() + 3000.0,
                ))
            }
        }
    };
    direct().map_err(|e| Error::Auth(format!("could not get a GCP access token: {e}")))
}

fn id_token(audience: &str, impersonate: Option<&str>) -> Result<(String, f64)> {
    let direct = || -> Result<(String, f64)> {
        match impersonate {
            Some(sa) => {
                let src = source_access_token(&[CLOUD_PLATFORM.to_string()])?;
                let v = iam(
                    sa,
                    "generateIdToken",
                    json!({"audience": audience, "includeEmail": true}),
                    &src.0,
                )?;
                Ok((
                    v.get("token")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    now() + 3000.0,
                ))
            }
            None => {
                if let Some(key) = service_account_key() {
                    let v = sa_exchange(&key, json!({"target_audience": audience}))?;
                    return Ok((
                        v.get("id_token")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        now() + 3000.0,
                    ));
                }
                if on_gcp() {
                    let tok = metadata(&format!(
                        "instance/service-accounts/default/identity?audience={audience}&format=full"
                    ))
                    .ok_or_else(|| {
                        Error::Auth("metadata server did not return an identity token".into())
                    })?;
                    return Ok((tok, now() + 3000.0));
                }
                Err(Error::Auth(NO_ID_CREDS.into()))
            }
        }
    };
    match direct() {
        Ok(t) => Ok(t),
        // user credentials on a laptop can't mint ID tokens for an audience; try gcloud
        Err(first) => match gcloud(&["auth".to_string(), "print-identity-token".to_string()]) {
            Ok(t) => Ok((t, now() + 3000.0)),
            Err(_) => Err(Error::Auth(format!(
                "could not get a GCP ID token for {audience}: {first}. On a laptop, use \
                 `impersonate_service_account:` or run as a service account."
            ))),
        },
    }
}

/// `build_auth(spec)`.
pub fn build_auth(spec: &Value) -> Result<Auth> {
    if !py::truthy(spec) {
        return Ok(Auth::none());
    }
    let kind = spec
        .get("type")
        .map(py::str_of)
        .unwrap_or_else(|| "none".into());
    if kind == "none" {
        return Ok(Auth::none());
    }
    let s = |k: &str| spec.get(k).map(py::str_of).unwrap_or_default();
    let truthy = |k: &str| spec.get(k).is_some_and(py::truthy);
    match kind.as_str() {
        "bearer" => {
            let v = if truthy("token") {
                format!("Bearer {}", s("token"))
            } else {
                String::new()
            };
            static_auth("Authorization", v)
        }
        "header" => {
            let header = spec
                .get("header")
                .map(py::str_of)
                .unwrap_or_else(|| "X-API-Key".into());
            static_auth(&header, s("value"))
        }
        "gcp_access_token" => {
            let scopes: Vec<String> = match spec.get("scopes") {
                Some(Value::Array(a)) if !a.is_empty() => a.iter().map(py::str_of).collect(),
                _ => vec![CLOUD_PLATFORM.to_string()],
            };
            let imp = spec
                .get("impersonate_service_account")
                .filter(|v| py::truthy(v))
                .map(py::str_of);
            Ok(Auth::with(Kind::Access {
                scopes,
                impersonate: imp,
            }))
        }
        "gcp_id_token" => {
            let audience = s("audience");
            if audience.is_empty() {
                return Err(Error::Auth(
                    "gcp_id_token needs `audience` (the Cloud Run URL, or the IAP OAuth client id)"
                        .into(),
                ));
            }
            let imp = spec
                .get("impersonate_service_account")
                .filter(|v| py::truthy(v))
                .map(py::str_of);
            Ok(Auth::with(Kind::Id {
                audience,
                impersonate: imp,
            }))
        }
        other => Err(Error::Auth(format!("unknown auth type: {other}"))),
    }
}

fn static_auth(header: &str, value: String) -> Result<Auth> {
    if value.is_empty() {
        return Err(Error::Auth(format!(
            "auth value for header {header} is empty (is the environment variable set?)"
        )));
    }
    Ok(Auth::with(Kind::Static(header.to_string(), value)))
}
