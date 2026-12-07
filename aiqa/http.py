"""Tiny stdlib HTTP helper with retries (no third-party HTTP dependency)."""
from __future__ import annotations

import json
import random
import time
import urllib.error
import urllib.request
from typing import Any

RETRY_STATUS = {408, 409, 425, 429, 500, 502, 503, 504}


class HttpError(Exception):
    def __init__(self, msg: str, status: int | None = None, body: str = ""):
        super().__init__(msg)
        self.status = status
        self.body = body


def request_json(
    method: str,
    url: str,
    body: Any = None,
    headers: dict | None = None,
    timeout: float = 60,
    max_retries: int = 3,
) -> Any:
    data = json.dumps(body).encode() if body is not None else None
    hdrs = {"Content-Type": "application/json", "Accept": "application/json"}
    hdrs.update({k: v for k, v in (headers or {}).items() if v not in (None, "")})
    last: Exception | None = None
    for attempt in range(max_retries + 1):
        req = urllib.request.Request(url, data=data, headers=hdrs, method=method)
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                text = resp.read().decode("utf-8", errors="replace")
                try:
                    return json.loads(text) if text else None
                except json.JSONDecodeError:
                    return text
        except urllib.error.HTTPError as e:
            text = e.read().decode("utf-8", errors="replace")
            last = HttpError(f"HTTP {e.code} from {url}: {text[:300]}", e.code, text)
            if e.code not in RETRY_STATUS:
                raise last
            retry_after = e.headers.get("Retry-After") if e.headers else None
            delay = float(retry_after) if retry_after and retry_after.isdigit() else None
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
            last = HttpError(f"Request to {url} failed: {e}")
            delay = None
        if attempt < max_retries:
            time.sleep(delay if delay is not None else min(30, (2 ** attempt) + random.random()))
    raise last  # type: ignore[misc]


class RateLimiter:
    """Simple thread-safe limiter: at most `rpm` requests per minute (evenly spaced). rpm<=0 disables."""

    def __init__(self, rpm: float | None):
        import threading
        self.interval = 60.0 / rpm if rpm and rpm > 0 else 0.0
        self._lock = threading.Lock()
        self._next = 0.0

    def wait(self) -> None:
        if not self.interval:
            return
        with self._lock:
            now = time.monotonic()
            slot = max(now, self._next)
            self._next = slot + self.interval
        if slot > now:
            time.sleep(slot - now)


def call_with_auth(method: str, url: str, body, headers: dict, auth, limiter: "RateLimiter | None",
                   timeout: float, max_retries: int):
    """request_json with auth headers; on 401 refreshes the token once and retries."""
    for attempt in range(2):
        if limiter:
            limiter.wait()
        hdrs = dict(headers or {})
        if auth is not None:
            hdrs.update(auth.headers())
        try:
            return request_json(method, url, body, hdrs, timeout=timeout, max_retries=max_retries)
        except HttpError as e:
            if e.status == 401 and attempt == 0 and auth is not None:
                auth.invalidate()
                continue
            raise
