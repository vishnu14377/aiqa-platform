//! Who may see and change what in the dashboard: open, token or IAP mode, and viewer/reviewer/admin roles.

use crate::config::Config;
use crate::error::{Error, Result};
use crate::py::{self, get, str_of, truthy};
use serde_json::Value;

pub const ROLES: [&str; 3] = ["viewer", "reviewer", "admin"];
pub const IAP_CERTS: &str = "https://www.gstatic.com/iap/verify/public_key";

#[derive(Debug)]
pub struct Denied {
    pub code: u16,
    pub msg: String,
}

fn matches(email: &str, rule: &Value) -> bool {
    let rule = py::strip(&str_of(rule)).to_lowercase();
    if rule == "*" {
        return true;
    }
    if let Some(domain) = rule.strip_prefix("domain:") {
        return email.ends_with(&format!("@{domain}"));
    }
    email == rule
}

pub struct Access {
    pub mode: String,
    token: Option<String>,
    roles: Value,
    audience: Option<String>,
    trust_header: bool,
}

/// Request headers, looked up without regard to case as `http.client` does.
pub trait Headers {
    fn header(&self, name: &str) -> Option<String>;
}

impl Access {
    pub fn new(cfg: &Config, token: Option<&str>) -> Result<Access> {
        let ac = cfg.get("access");
        let token = token.filter(|t| !t.is_empty()).map(String::from);
        let m = get(ac, "mode");
        let mode = if truthy(m) {
            str_of(m)
        } else if token.is_some() {
            "token".into()
        } else {
            "open".into()
        };
        let roles = get(ac, "roles").clone();
        let aud = get(ac, "iap_audience");
        let a = Access {
            mode: mode.clone(),
            token: token.clone(),
            roles: if truthy(&roles) {
                roles
            } else {
                Value::Object(Default::default())
            },
            audience: if truthy(aud) { Some(str_of(aud)) } else { None },
            trust_header: truthy(get(ac, "trust_iap_header")),
        };
        if !["open", "token", "iap"].contains(&mode.as_str()) {
            return Err(Error::Value(format!(
                "access.mode must be open, token or iap (got {mode})"
            )));
        }
        if mode == "token" && token.is_none() {
            return Err(Error::Value(
                "access.mode token needs --token or AIQA_DASHBOARD_TOKEN".into(),
            ));
        }
        if mode == "iap" && a.audience.is_none() && !a.trust_header {
            return Err(Error::Value(
                "access.mode iap needs access.iap_audience (or trust_iap_header: true behind a locked-down load balancer)".into(),
            ));
        }
        Ok(a)
    }

    pub fn role_for(&self, email: &str) -> Option<&'static str> {
        let email = email.to_lowercase();
        for role in ROLES.iter().rev() {
            let rules = get(&self.roles, role);
            if truthy(rules)
                && rules
                    .as_array()
                    .is_some_and(|a| a.iter().any(|r| matches(&email, r)))
            {
                return Some(role);
            }
        }
        None
    }

    fn iap_email(&self, headers: &dyn Headers) -> std::result::Result<String, Denied> {
        let jwt = headers
            .header("X-Goog-IAP-JWT-Assertion")
            .filter(|j| !j.is_empty());
        if let Some(aud) = &self.audience {
            let Some(jwt) = jwt else {
                return Err(Denied {
                    code: 401,
                    msg: "sign in through Identity-Aware Proxy".into(),
                });
            };
            return match verify_iap(&jwt, aud) {
                Ok(claims) => Ok(claims.get("email").map(str_of).unwrap_or_default()),
                Err(kind) => Err(Denied {
                    code: 401,
                    msg: format!("invalid IAP assertion: {kind}"),
                }),
            };
        }
        let raw = headers
            .header("X-Goog-Authenticated-User-Email")
            .unwrap_or_default();
        if raw.is_empty() {
            return Err(Denied {
                code: 401,
                msg: "sign in through Identity-Aware Proxy".into(),
            });
        }
        Ok(raw
            .split_once(':')
            .map(|(_, e)| e.to_string())
            .unwrap_or(raw))
    }

    /// (user, role), or Denied.
    pub fn identify(&self, headers: &dyn Headers) -> std::result::Result<(String, String), Denied> {
        if self.mode == "open" {
            return Ok(("local".into(), "admin".into()));
        }
        if self.mode == "token" {
            let auth = headers.header("Authorization").unwrap_or_default();
            let got = py::strip(auth.strip_prefix("Bearer ").unwrap_or(&auth)).to_string();
            let want = self.token.clone().unwrap_or_default();
            if !got.is_empty() && constant_eq(got.as_bytes(), want.as_bytes()) {
                return Ok(("token holder".into(), "admin".into()));
            }
            return Ok(("anonymous".into(), "viewer".into()));
        }
        let email = self.iap_email(headers)?;
        match self.role_for(&email) {
            Some(role) => Ok((email, role.into())),
            None => Err(Denied {
                code: 403,
                msg: format!(
                    "{email} has no aiqa role; ask an admin to add you under access.roles"
                ),
            }),
        }
    }

    pub fn allows(role: &str, needed: &str) -> bool {
        let idx = |r: &str| ROLES.iter().position(|x| *x == r).unwrap_or(0);
        idx(role) >= idx(needed)
    }
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Verifies IAP's signed header (ES256, keys from IAP_CERTS) for the audience; Err is the error kind.
fn verify_iap(
    jwt: &str,
    audience: &str,
) -> std::result::Result<serde_json::Map<String, Value>, String> {
    use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
    let header = decode_header(jwt).map_err(|_| "ValueError".to_string())?;
    let kid = header.kid.ok_or_else(|| "ValueError".to_string())?;
    let certs = crate::http::request_json("GET", IAP_CERTS, None, &[], 30.0, 2)
        .map_err(|e| e.type_name().to_string())?;
    let pem = certs
        .get(&kid)
        .and_then(Value::as_str)
        .ok_or_else(|| "ValueError".to_string())?;
    let key = DecodingKey::from_ec_pem(pem.as_bytes()).map_err(|_| "ValueError".to_string())?;
    let mut v = Validation::new(Algorithm::ES256);
    v.set_audience(&[audience]);
    v.leeway = 0;
    let data = decode::<serde_json::Map<String, Value>>(jwt, &key, &v)
        .map_err(|_| "InvalidValue".to_string())?;
    Ok(data.claims)
}
