"""Who may see and change what in the dashboard.

    access:
      mode: iap                       # open | token | iap
      iap_audience: /projects/123456789/locations/us-central1/services/aiqa-dashboard   # Cloud Run (deploy/iap-setup.sh prints it)
      roles:                          # first match wins: admin, then reviewer, then viewer
        admin:    [qa-lead@acme.com]
        reviewer: [alice@acme.com, bob@acme.com]
        viewer:   ["domain:acme.com"]

Modes:
  open   - local use (the default when no token is set): everyone is admin. Bind to 127.0.0.1 only.
  token  - anyone who can reach the dashboard can read; writes need the bearer token (AIQA_DASHBOARD_TOKEN).
  iap    - Cloud Run behind Identity-Aware Proxy: people sign in with their company Google account. aiqa
           verifies IAP's signed header (X-Goog-IAP-JWT-Assertion) against `iap_audience` and maps the email
           to a role. Needs `pip install "aiqa[gcp]"`. Without an audience it refuses to start, unless
           `trust_iap_header: true` (only safe when ingress is restricted to the load balancer).

Roles: viewer reads; reviewer also approves or rejects tests, proposes tests and labels answers; admin also
signs off releases. Every write is recorded in the audit log with the person's email.
"""
from __future__ import annotations

import hmac

ROLES = ["viewer", "reviewer", "admin"]
IAP_CERTS = "https://www.gstatic.com/iap/verify/public_key"


class Denied(Exception):
    def __init__(self, code: int, msg: str):
        super().__init__(msg)
        self.code = code


def _matches(email: str, rule: str) -> bool:
    rule = str(rule).strip().lower()
    if rule == "*":
        return True
    if rule.startswith("domain:"):
        return email.endswith("@" + rule[7:])
    return email == rule


class Access:
    def __init__(self, cfg, token: str | None = None):
        ac = cfg.get("access") or {}
        self.mode = ac.get("mode") or ("token" if token else "open")
        self.token = token
        self.roles = ac.get("roles") or {}
        self.audience = ac.get("iap_audience")
        self.trust_header = bool(ac.get("trust_iap_header"))
        if self.mode not in ("open", "token", "iap"):
            raise ValueError(f"access.mode must be open, token or iap (got {self.mode})")
        if self.mode == "token" and not token:
            raise ValueError("access.mode token needs --token or AIQA_DASHBOARD_TOKEN")
        if self.mode == "iap" and not self.audience and not self.trust_header:
            raise ValueError("access.mode iap needs access.iap_audience (or trust_iap_header: true behind a locked-down load balancer)")

    def role_for(self, email: str) -> str | None:
        email = email.lower()
        for role in reversed(ROLES):  # admin first
            if any(_matches(email, r) for r in self.roles.get(role) or []):
                return role
        return None

    def _iap_email(self, headers) -> str:
        jwt = headers.get("X-Goog-IAP-JWT-Assertion")
        if self.audience:
            if not jwt:
                raise Denied(401, "sign in through Identity-Aware Proxy")
            try:
                from google.auth.transport import requests as greq
                from google.oauth2 import id_token
            except ImportError as e:  # pragma: no cover - depends on optional extra
                raise Denied(500, 'IAP mode needs google-auth: pip install "aiqa[gcp]"') from e
            try:
                claims = id_token.verify_token(jwt, greq.Request(), audience=self.audience, certs_url=IAP_CERTS)
            except Exception as e:  # noqa: BLE001
                raise Denied(401, f"invalid IAP assertion: {type(e).__name__}") from e
            return str(claims.get("email", ""))
        raw = headers.get("X-Goog-Authenticated-User-Email", "")
        if not raw:
            raise Denied(401, "sign in through Identity-Aware Proxy")
        return raw.split(":", 1)[-1]

    def identify(self, headers) -> tuple[str, str]:
        """Returns (user, role) or raises Denied."""
        if self.mode == "open":
            return "local", "admin"
        if self.mode == "token":
            got = (headers.get("Authorization") or "").removeprefix("Bearer ").strip()
            if got and hmac.compare_digest(got, self.token):
                return "token holder", "admin"
            return "anonymous", "viewer"
        email = self._iap_email(headers)
        role = self.role_for(email)
        if not role:
            raise Denied(403, f"{email} has no aiqa role; ask an admin to add you under access.roles")
        return email, role

    @staticmethod
    def allows(role: str, needed: str) -> bool:
        return ROLES.index(role) >= ROLES.index(needed)
