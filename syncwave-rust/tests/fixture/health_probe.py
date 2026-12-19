#!/usr/bin/env python3
"""Real HTTP attempts, no retry; emit all failures and low-sample distributions."""
import argparse
import concurrent.futures
import json
import time
import urllib.error
import urllib.request

parser = argparse.ArgumentParser()
parser.add_argument("--service", choices=["identity", "collaboration", "realtime"], required=True)
parser.add_argument("--port", type=int, required=True)
parser.add_argument("--endpoint", choices=["live", "ready"], required=True)
parser.add_argument("--expected-status", type=int, default=200)
parser.add_argument("--expected-health", choices=["ok", "degraded", "unavailable"], default="ok")
parser.add_argument("--workers", type=int, choices=[1, 5, 10], default=1)
parser.add_argument("--attempts", type=int, default=20)
args = parser.parse_args()
if args.attempts < 1:
    parser.error("attempts must be positive")


def attempt(number):
    started = time.monotonic()
    status, body, error = 0, None, None
    try:
        # Only loopback, fixed service endpoint; never sends credentials or retries.
        request = urllib.request.Request(f"http://127.0.0.1:{args.port}/health/{args.endpoint}")
        try:
            response = urllib.request.urlopen(request, timeout=2.5)
        except urllib.error.HTTPError as failure:
            response = failure
        with response:
            status = response.status
            raw = response.read(65536)
            body = json.loads(raw)
        conforms = status == args.expected_status and body.get("service") == args.service and body.get("status") == args.expected_health
        conforms = conforms and isinstance(body.get("checks"), dict) and isinstance(body.get("request_id"), str)
        conforms = conforms and all(isinstance(check, dict) and check.get("status") in ("ok", "unavailable", "timeout") for check in body["checks"].values())
        forbidden = ("postgres://", "redis://", "nats://", "password", "stacktrace", "dsn")
        conforms = conforms and not any(value in raw.decode().lower() for value in forbidden)
    except Exception as failure:
        error = type(failure).__name__  # Safe diagnostics, never raw response exceptions.
        conforms = False
    return {"attempt": number, "http_status": status, "body": body, "error": error, "conforms": conforms, "latency_ms": round((time.monotonic() - started) * 1000, 3)}


started = time.monotonic()
with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as executor:
    results = list(executor.map(attempt, range(args.attempts)))
elapsed = time.monotonic() - started
latencies = sorted(item["latency_ms"] for item in results)
percentile = lambda ratio: latencies[min(len(latencies) - 1, int((len(latencies) - 1) * ratio))]
report = {"service": args.service, "endpoint": args.endpoint, "workers": args.workers, "attempts": args.attempts,
          "expected_http_status": args.expected_status, "expected_health": args.expected_health,
          "conforming": sum(item["conforms"] for item in results), "http_2xx": sum(200 <= item["http_status"] < 300 for item in results),
          "elapsed_s": elapsed, "throughput_per_s": len(results) / elapsed,
          "p50_ms": percentile(.5), "p95_ms": percentile(.95), "p99_ms": percentile(.99),
          "note": "low-sample window observations, not production capacity; every attempt retained", "results": results}
print(json.dumps(report, ensure_ascii=False, indent=2))
raise SystemExit(0 if all(item["conforms"] for item in results) else 1)
