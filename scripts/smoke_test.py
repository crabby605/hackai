#!/usr/bin/env python3
"""Smoke test for a local or released HackAI API.
Exits non-zero if any expected endpoint misbehaves. Stdlib only.
"""
import argparse
import json
import sys
import urllib.request
import urllib.error

BASE = "http://127.0.0.1:3000"


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None  # don't follow redirects; surface the status as-is


def check(base, path, expect_statuses, method="GET", body=None):
    url = base + path
    data = None
    if body is not None:
        data = json.dumps(body).encode()
    req = urllib.request.Request(url, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    opener = urllib.request.build_opener(NoRedirect)
    try:
        with opener.open(req, timeout=5) as resp:
            status = resp.status
    except urllib.error.HTTPError as e:
        status = e.code
    except Exception as e:
        print(f"FAIL {method} {path}: connection error — {e}")
        return False
    ok = status in expect_statuses
    print(("PASS" if ok else "FAIL"), f"{method} {path} -> {status} (expect {expect_statuses})")
    return ok


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default=BASE, help="API origin to verify")
    parser.add_argument(
        "--without-oidc",
        action="store_true",
        help="Expect login to return 503 on a local API without OIDC configured",
    )
    args = parser.parse_args()
    base = args.base.rstrip("/")
    checks = [
        ("/healthz", {200}),
        ("/auth/login", {503} if args.without_oidc else {303}),
        ("/api/v1/me", {401}),           # no session -> unauthorized
        ("/api/v1/dashboard/stats", {401}),
        ("/api/v1/episodes", {401}),
        ("/api/v1/dashboard/snapshot", {401}),
        ("/api/v1/users", {404}),        # no route without trailing context
        ("/nonexistent", {404}),
    ]
    failures = 0
    for path, expects in checks:
        if not check(base, path, expects):
            failures += 1
    upload_probe = {
        "annotation_policy_sha256": "",
        "cli_release_sha256": "",
        "adapter_sha256": {},
        "annotations": [],
        "episodes": [],
        "token_usage": [],
        "prompt_metrics": [],
        "prompt_events": [],
        "harness_events": [],
        "user_feedback": [],
    }
    if not check(base, "/api/v2/upload", {401}, method="POST", body=upload_probe):
        failures += 1
    print()
    if failures:
        print(f"Smoke test FAILED: {failures} check(s) failed")
        sys.exit(1)
    print("Smoke test PASSED: all checks OK")


if __name__ == "__main__":
    main()
