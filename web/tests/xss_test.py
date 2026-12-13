#!/usr/bin/env python3
"""XSS corpus test for HackAI.

Injects synthetic XSS payloads into the authenticated WakaTime-compatible
heartbeat endpoint, then checks server-rendered pages for raw executable
reflection. Requires a disposable local API key; production API targets are
rejected by default.

Requires both servers running before execution:
    Rust Axum API   -> http://127.0.0.1:3000
    Next.js WebUI   -> http://localhost:3001

Usage:
    HACKAI_XSS_TOKEN=<disposable-local-key> python3 web/tests/xss_test.py

Stdlib only (urllib, json, html). No external dependencies.
"""
import base64
import hashlib
import html
import ipaddress
import json
import os
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from urllib.parse import quote, urlparse

API = os.environ.get("HACKAI_XSS_API", "http://127.0.0.1:3000")
UI = os.environ.get("HACKAI_XSS_UI", "http://127.0.0.1:3001")
CORPUS = Path(__file__).with_name("xss-corpus.json")

# Every server-rendered page to load. The profile route is also exercised with
# each payload placed directly in the username path segment.
PAGES = ["/", "/login", "/dashboard", "/admin"]

# Raw executable markers. If any appear verbatim in a page body for a payload
# that is itself executable HTML/JS, the payload leaked unencoded -> FAIL.
MARKERS = [
    "<script", "</script>", "<img", "<svg", "<iframe", "<body", "<details",
    "onerror=", "onload=", "onclick=", "ontoggle=", "onmouseover=", "onmouseout=",
    "javascript:", "data:text/html", "vbscript:", "alert(",
]

TIMEOUT = 8
API_TOKEN = os.environ.get("HACKAI_XSS_TOKEN", "")


def require_local_api():
    """Keep synthetic XSS records out of production unless explicitly opted in."""
    host = (urlparse(API).hostname or "").lower()
    try:
        is_loopback = ipaddress.ip_address(host).is_loopback
    except ValueError:
        is_loopback = host == "localhost"
    if not is_loopback and os.environ.get("HACKAI_XSS_ALLOW_REMOTE") != "1":
        raise RuntimeError(
            "refusing to inject synthetic payloads into a non-local API; "
            "use a loopback HACKAI_XSS_API or explicitly set HACKAI_XSS_ALLOW_REMOTE=1"
        )
    if not API_TOKEN:
        raise RuntimeError("set HACKAI_XSS_TOKEN to a disposable local API key")


def http(method, url, body=None, headers=None):
    """Perform an HTTP request. Returns (status, body_text, headers) or
    (None, error_text, {}) on connection-level failure."""
    h = {"Accept": "*/*"}
    if headers:
        h.update(headers)
    data = None
    if body is not None:
        if isinstance(body, (dict, list)):
            data = json.dumps(body).encode("utf-8")
            h["Content-Type"] = "application/json"
        elif isinstance(body, str):
            data = body.encode("utf-8")
        else:
            data = body
    req = urllib.request.Request(url, data=data, headers=h, method=method)
    try:
        with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
            return resp.status, resp.read().decode("utf-8", "replace"), dict(resp.headers)
    except urllib.error.HTTPError as e:
        try:
            body_text = e.read().decode("utf-8", "replace")
        except Exception:
            body_text = ""
        return e.code, body_text, dict(e.headers)
    except Exception as e:  # connection refused, timeout, DNS, etc.
        return None, str(e), {}


def is_executable(payload):
    """True if the payload carries executable HTML/JS/URL semantics."""
    low = payload.lower()
    return any(marker in low for marker in MARKERS)


def inject(api, payload, index):
    """Insert a synthetic payload through the authenticated WakaTime API."""
    # /v1/events only accepts an enum kind, so arbitrary text must go through
    # a text-bearing endpoint. WakaTime accepts Basic auth with the API key as
    # the username and requires both a timestamp and a dedupe key.
    digest = hashlib.sha256(f"{index}:{payload}".encode("utf-8")).hexdigest()
    batch = [{
        "time": time.time(),
        "dedupe_key": f"hackai-xss-{digest}",
        "category": payload,
        "language": payload,
        "editor": payload,
        "ai_model": payload,
        "source": payload,
        "source_type": payload,
        "machine_hash": payload,
        "operating_system": payload,
    }]
    credential = base64.b64encode(API_TOKEN.encode("utf-8")).decode("ascii")
    return http(
        "POST",
        f"{api}/api/hackatime/v1/users/current/heartbeats.bulk",
        batch,
        {"Authorization": f"Basic {credential}"},
    )


def check_payload_on_page(body, payload):
    """Return (passed, detail) for one payload reflected in one page body."""
    encoded = html.escape(payload, quote=True)
    encoded_reflected = encoded in body
    raw_reflected = payload in body
    executable = is_executable(payload)

    if executable and raw_reflected:
        if not encoded_reflected:
            return False, f"raw executable payload reflected (no encoding): {payload!r}"
        return False, f"raw executable payload reflected alongside encoding: {payload!r}"
    if executable:
        return True, f"not reflected raw (encoded present: {encoded_reflected})"
    # Non-executable payloads (control chars, bidi marks, lone punctuation):
    # raw reflection is not itself XSS. PASS, note whether reflected.
    return True, f"non-executable payload (reflected={raw_reflected})"


def main():
    try:
        require_local_api()
    except RuntimeError as error:
        print(f"ERROR: {error}", file=sys.stderr)
        return 2

    with CORPUS.open(encoding="utf-8") as f:
        corpus = json.load(f)

    records = []

    # --- 1. Inject every payload into text fields via the API ---
    injection_failures = []
    injection_accepted = 0
    injection_rejected_as_invalid = 0
    injection_count = 0
    for group, items in corpus.items():
        for item in items:
            payload = item["payload"]
            status, body, _ = inject(API, payload, injection_count)
            injection_count += 1
            records.append(("inject", item["id"], payload, group, status, body))
            if status == 201:
                injection_accepted += 1
            elif status == 400 and "\x00" in payload:
                # PostgreSQL text cannot contain NUL; a clear client error is
                # the expected safe rejection for this one corpus case.
                injection_rejected_as_invalid += 1
            else:
                injection_failures.append((item["id"], status, body))

    # --- 2. Build the page list, including profile paths with payload as username ---
    pages = list(PAGES)
    for group, items in corpus.items():
        for item in items:
            pages.append("/profile/" + quote(item["payload"], safe=""))

    # --- 3. Load every page and check every payload against its body ---
    seen_pages = set()
    for page in pages:
        if page in seen_pages:
            continue
        seen_pages.add(page)
        st, body, _ = http("GET", f"{UI}{page}")
        page_status = "HTTP 200" if st == 200 else (f"HTTP {st}" if st else "CONNECT FAIL")

        for group, items in corpus.items():
            for item in items:
                payload = item["payload"]
                passed, detail = check_payload_on_page(body, payload)
                records.append(("page", item["id"], page, group, payload,
                                passed, detail, page_status))

    # --- 4. Report PASS/FAIL ---
    fails = [r for r in records if r[0] == "page" and r[5] is False]
    page_checks = [r for r in records if r[0] == "page"]
    api_unavailable = [
        (r[1], "heartbeats.bulk")
        for r in records if r[0] == "inject"
        if r[4] is None
    ]
    page_unavailable = sorted({
        (r[2], r[7]) for r in records
        if r[0] == "page" and (r[7] == "CONNECT FAIL" or r[7].startswith("HTTP 5"))
    })

    print("=" * 72)
    print("XSS CORPUS TEST RESULTS")
    print("=" * 72)
    print(f"API:        {API}")
    print(f"WebUI:      {UI}")
    print(f"Corpus:     {CORPUS}")
    print(f"Payloads:   {sum(len(v) for v in corpus.values())}")
    print(f"Pages:      {len(seen_pages)}")
    print(f"Page checks:{len(page_checks)}  PASS: {len(page_checks) - len(fails)}  FAIL: {len(fails)}")
    print(
        f"API accepted: {injection_accepted}/{injection_count}; "
        f"rejected invalid NUL: {injection_rejected_as_invalid}; "
        f"unavailable requests: {len(api_unavailable)}"
    )
    if fails:
        print(f"RESULT: {len(fails)} FAILURE(S) — raw executable payload leaked:")
        for r in fails:
            _, pid, page, group, payload, _, detail, _ = r
            print(f"  - {pid} on {page} [{group}]: {detail} :: {payload!r}")
    else:
        print("RESULT: ALL PASS — no raw executable payload reflected on any page.")
    if injection_failures:
        print(f"API injection failures: {len(injection_failures)}")
        for pid, status, body in injection_failures:
            print(f"  - {pid}: HTTP {status}; {body[:200]}")
    if page_unavailable:
        print("Unavailable pages:")
        for page, status in page_unavailable:
            print(f"  - {page}: {status}")
    print("=" * 72)
    return 1 if fails or injection_failures or page_unavailable else 0


if __name__ == "__main__":
    sys.exit(main())
