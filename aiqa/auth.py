"""Authentication for targets, the judge and shadow candidates.

auth:
  type: none | bearer | header | gcp_access_token | gcp_id_token

  bearer            token: ${MY_TOKEN}                     -> Authorization: Bearer <token>
  header            header: X-API-Key, value: ${MY_KEY}     -> any static header
  gcp_access_token  OAuth access token (Vertex AI endpoints, Vertex Gemini as judge, Apigee, most Google APIs)
                    scopes: [https://www.googleapis.com/auth/cloud-platform]   (default)
  gcp_id_token      OIDC identity token (Cloud Run / Cloud Functions with auth required, IAP, API Gateway)
                    audience: https://my-service-abc123-uc.a.run.app          (IAP: the OAuth client id)
  Both GCP types also accept:
    impersonate_service_account: qa-runner@my-project.iam.gserviceaccount.com

GCP tokens come from Application Default Credentials (a service account on GCE/GKE/Cloud Run/Cloud Build,
Workload Identity Federation in GitHub Actions, or `gcloud auth application-default login` on a laptop).
No long-lived key is stored anywhere. Tokens are cached, refreshed 5 minutes before expiry, and refreshed
immediately if the endpoint answers 401.
"""
from __future__ import annotations

import subprocess
import threading
import time

CLOUD_PLATFORM = "https://www.googleapis.com/auth/cloud-platform"
REFRESH_MARGIN_S = 300


class AuthError(Exception):
    pass


class Auth:
    def headers(self) -> dict:
        return {}

    def invalidate(self) -> None:
        pass


class StaticAuth(Auth):
    def __init__(self, header: str, value: str):
        if not value:
            raise AuthError(f"auth value for header {header} is empty (is the environment variable set?)")
        self._h = {header: value}

    def headers(self) -> dict:
        return dict(self._h)


class _TokenAuth(Auth):
    """Caches a short-lived token and refreshes it before expiry; thread-safe."""

    def __init__(self):
        self._lock = threading.Lock()
        self._token: str | None = None
        self._expires_at = 0.0

    def _fetch(self) -> tuple[str, float]:
        raise NotImplementedError

    def headers(self) -> dict:
        with self._lock:
            if not self._token or time.time() > self._expires_at - REFRESH_MARGIN_S:
                self._token, self._expires_at = self._fetch()
            return {"Authorization": f"Bearer {self._token}"}

    def invalidate(self) -> None:
        with self._lock:
            self._token = None


def _expiry(creds) -> float:
    exp = getattr(creds, "expiry", None)
    if exp is None:
        return time.time() + 3000
    import calendar
    return calendar.timegm(exp.timetuple())


def _gcloud(args: list[str]) -> str:
    try:
        out = subprocess.run(["gcloud", *args], capture_output=True, text=True, timeout=60)
    except FileNotFoundError as e:
        raise AuthError("neither google-auth (pip install 'aiqa[gcp]') nor gcloud is available") from e
    if out.returncode != 0:
        raise AuthError(f"gcloud {' '.join(args[:3])} failed: {out.stderr.strip()[:300]}")
    return out.stdout.strip()


class GcpAccessToken(_TokenAuth):
    def __init__(self, scopes: list[str] | None = None, impersonate: str | None = None):
        super().__init__()
        self.scopes = scopes or [CLOUD_PLATFORM]
        self.impersonate = impersonate

    def _fetch(self) -> tuple[str, float]:
        try:
            import google.auth
            from google.auth.transport.requests import Request
        except ImportError:
            args = ["auth", "print-access-token"]
            if self.impersonate:
                args.append(f"--impersonate-service-account={self.impersonate}")
            return _gcloud(args), time.time() + 3000
        try:
            creds, _ = google.auth.default(scopes=self.scopes)
            if self.impersonate:
                from google.auth import impersonated_credentials
                creds = impersonated_credentials.Credentials(
                    source_credentials=creds, target_principal=self.impersonate,
                    target_scopes=self.scopes, lifetime=3600)
            creds.refresh(Request())
            return creds.token, _expiry(creds)
        except Exception as e:  # noqa: BLE001 - surface a clear message instead of a library traceback
            raise AuthError(f"could not get a GCP access token: {e}") from e


class GcpIdToken(_TokenAuth):
    def __init__(self, audience: str, impersonate: str | None = None):
        super().__init__()
        if not audience:
            raise AuthError("gcp_id_token needs `audience` (the Cloud Run URL, or the IAP OAuth client id)")
        self.audience = audience
        self.impersonate = impersonate

    def _fetch(self) -> tuple[str, float]:
        try:
            import google.auth
            from google.auth.transport.requests import Request
            from google.oauth2 import id_token
        except ImportError:
            args = ["auth", "print-identity-token", f"--audiences={self.audience}"]
            if self.impersonate:
                args += [f"--impersonate-service-account={self.impersonate}", "--include-email"]
            try:
                return _gcloud(args), time.time() + 3000
            except AuthError:
                if self.impersonate:
                    raise
                # user accounts can't set --audiences; their plain identity token works for Cloud Run invoker
                return _gcloud(["auth", "print-identity-token"]), time.time() + 3000
        try:
            if self.impersonate:
                from google.auth import impersonated_credentials
                source, _ = google.auth.default(scopes=[CLOUD_PLATFORM])
                target = impersonated_credentials.Credentials(
                    source_credentials=source, target_principal=self.impersonate,
                    target_scopes=[CLOUD_PLATFORM], lifetime=3600)
                creds = impersonated_credentials.IDTokenCredentials(
                    target, target_audience=self.audience, include_email=True)
                creds.refresh(Request())
                return creds.token, _expiry(creds)
            # works for service accounts, metadata server (GCE/GKE/Cloud Run/Cloud Build) and WIF
            tok = id_token.fetch_id_token(Request(), self.audience)
            return tok, time.time() + 3000
        except Exception as e:  # noqa: BLE001
            # user credentials on a laptop can't mint ID tokens for an audience via google-auth; try gcloud
            try:
                return _gcloud(["auth", "print-identity-token"]), time.time() + 3000
            except AuthError:
                raise AuthError(f"could not get a GCP ID token for {self.audience}: {e}. On a laptop, use "
                                "`impersonate_service_account:` or run as a service account.") from e


def build_auth(spec: dict | None) -> Auth:
    if not spec or spec.get("type", "none") == "none":
        return Auth()
    kind = spec["type"]
    if kind == "bearer":
        return StaticAuth("Authorization", f"Bearer {spec.get('token', '')}" if spec.get("token") else "")
    if kind == "header":
        return StaticAuth(spec.get("header", "X-API-Key"), spec.get("value", ""))
    if kind == "gcp_access_token":
        return GcpAccessToken(spec.get("scopes"), spec.get("impersonate_service_account"))
    if kind == "gcp_id_token":
        return GcpIdToken(spec.get("audience", ""), spec.get("impersonate_service_account"))
    raise AuthError(f"unknown auth type: {kind}")
