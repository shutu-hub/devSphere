#!/usr/bin/env python3
"""K12: >=10 minute observation with 1/5/10 sustained workers and inside-window fault/exit.

Runs only against the fixture project's own services/containers. Services must be
running at 127.0.0.1:17001/17002/17003 via the documented WSL Docker network.
"""
import concurrent.futures
import http.client
import json
import statistics
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

OUT = Path(sys.argv[1])
PREFIX = sys.argv[2] if len(sys.argv) > 2 else "k12v2"
OUT.mkdir(parents=True, exist_ok=True)
ROOT = Path(__file__).resolve().parents[3]
COMPOSE = [
    "docker", "compose", "-p", "syncwave-s1-20261215",
    "--env-file", str(ROOT / "syncwave-rust/.env"),
    "-f", str(ROOT / "syncwave-rust/deploy/compose/docker-compose.dev.yml"),
]
SERVICES = [("identity", 17001), ("collaboration", 17002), ("realtime", 17003)]
APPS = ["syncwave-s1-identity-app", "syncwave-s1-collaboration-app", "syncwave-s1-realtime-app"]
CONTAINERS = APPS + [
    "syncwave-s1-20261215-postgres-1",
    "syncwave-s1-20261215-redis-1",
    "syncwave-s1-20261215-nats-1",
]
TIERS = [(1, 200), (5, 200), (10, 200)]
START = time.monotonic()


def elapsed():
    return time.monotonic() - START


def run(cmd, check=False):
    result = subprocess.run(cmd, text=True, capture_output=True, check=check)
    return result


def sample_resources():
    result = run(["docker", "stats", "--no-stream", "--format",
                  "{{.Name}}|{{.CPUPerc}}|{{.MemUsage}}", *CONTAINERS])
    return {"time_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "elapsed_s": round(elapsed(), 2), "stats": result.stdout.strip(),
            "error": result.stderr.strip() if result.returncode else ""}


def one_ready(port):
    began = time.monotonic()
    code, status = 0, "network_error"
    try:
        req = urllib.request.Request(f"http://127.0.0.1:{port}/health/ready")
        try:
            response = urllib.request.urlopen(req, timeout=3)
        except urllib.error.HTTPError as failure:
            response = failure
        with response:
            code = response.status
            body = json.loads(response.read(65536))
            status = body.get("status", "invalid_response")
    except Exception as failure:
        status = type(failure).__name__
    return code, status, (time.monotonic() - began) * 1000


def worker_loop(deadline, tier, lock, results):
    connections = {}
    while time.monotonic() < deadline:
        for service, port in SERVICES:
            started_at = elapsed()
            injected = (428 <= started_at < 455) or (504 <= started_at < 513)
            began = time.monotonic()
            code, status, detail = 0, "network_error", ""
            try:
                connection = connections.get(service)
                if connection is None:
                    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
                    connections[service] = connection
                connection.request("GET", "/health/ready")
                response = connection.getresponse()
                raw = response.read(65536)
                code = response.status
                status = json.loads(raw).get("status", "invalid_response")
                if response.will_close:
                    connection.close()
                    connections[service] = None
            except Exception as failure:
                detail = f"{type(failure).__name__}: {str(failure)[:160]}"
                try:
                    if connections.get(service) is not None:
                        connections[service].close()
                except Exception:
                    pass
                connections[service] = None
            latency = (time.monotonic() - began) * 1000
            with lock:
                key = f"{tier}:{service}"
                slot = results[key]
                slot["attempts"] += 1
                slot["http"][str(code)] += 1
                slot["status"][status] += 1
                slot["latencies"].append(latency)
                if injected:
                    slot["injected_attempts"] += 1
                else:
                    slot["normal_attempts"] += 1
                    if code != 200 or status != "ok":
                        slot["normal_bad"] += 1
                if detail:
                    slot["errors"][detail] += 1
        time.sleep(0.25)
    for connection in connections.values():
        try:
            if connection is not None:
                connection.close()
        except Exception:
            pass


def summarise_latencies(values):
    if not values:
        return {}
    ordered = sorted(values)
    def q(p):
        return ordered[min(len(ordered) - 1, int((len(ordered) - 1) * p))]
    return {"p50": round(q(.50), 3), "p95": round(q(.95), 3),
            "p99": round(q(.99), 3), "max": round(ordered[-1], 3)}


def main():
    events = []
    pre = []
    for index in range(5):
        pre.append(sample_resources())
        if index < 4:
            time.sleep(2)
    (OUT / f"{PREFIX}-pre-resources.jsonl").write_text(
        "".join(json.dumps(item) + "\n" for item in pre), encoding="utf-8")

    results = defaultdict(lambda: {"attempts": 0, "http": Counter(),
                                    "status": Counter(), "latencies": [],
                                    "normal_attempts": 0, "normal_bad": 0,
                                    "injected_attempts": 0, "errors": Counter()})
    lock = threading.Lock()
    resource_samples = []
    def sample_loop():
        while elapsed() < 600:
            resource_samples.append(sample_resources())
            time.sleep(5)
    sample_thread = threading.Thread(target=sample_loop, daemon=True)
    sample_thread.start()

    def inject_faults():
        # Redis outage: 20 s; in-flight graceful process exit/restart: real-time app.
        schedule = [
            (430, "stop_redis"), (450, "start_redis"),
            (505, "stop_realtime"), (507.5, "start_realtime"),
        ]
        for at, action in schedule:
            delay = at - elapsed()
            if delay > 0:
                time.sleep(delay)
            started = elapsed()
            if action == "stop_redis":
                result = run(COMPOSE + ["stop", "redis"])
            elif action == "start_redis":
                result = run(COMPOSE + ["start", "redis"])
            elif action == "stop_realtime":
                result = run(["docker", "stop", "-t", "5", "syncwave-s1-realtime-app"])
            else:
                result = run(["docker", "start", "syncwave-s1-realtime-app"])
            events.append({"at_s": round(started, 2), "action": action,
                           "returncode": result.returncode,
                           "stderr": result.stderr.strip()[:1000]})

    fault_thread = threading.Thread(target=inject_faults, daemon=True)
    fault_thread.start()

    tier_starts = {}
    for tier, duration in TIERS:
        while elapsed() < 200 * TIERS.index((tier, duration)):
            time.sleep(0.05)
        tier_starts[tier] = round(elapsed(), 2)
        deadline = time.monotonic() + duration
        with concurrent.futures.ThreadPoolExecutor(max_workers=tier) as pool:
            jobs = [pool.submit(worker_loop, deadline, tier, lock, results) for _ in range(tier)]
            for job in jobs:
                job.result()

    # Ensure in-window fault thread completed and services have recovered.
    fault_thread.join(timeout=10)
    sample_thread.join(timeout=10)
    result = {"window_start": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() - elapsed())),
              "duration_s": round(elapsed(), 2), "tier_starts_s": tier_starts,
              "events": events,
              "tiers": {}}
    for key, slot in sorted(results.items()):
        result["tiers"][key] = {
            "attempts": slot["attempts"], "http": dict(slot["http"]),
            "status": dict(slot["status"]),
            "normal_attempts": slot["normal_attempts"],
            "normal_bad": slot["normal_bad"],
            "injected_attempts": slot["injected_attempts"],
            "errors": dict(slot["errors"]),
            "latency_ms": summarise_latencies(slot["latencies"]),
        }
    # Recovery check performed after the final workload: one direct read per service.
    result["post_window_ready"] = {}
    for service, port in SERVICES:
        code, status, _ = one_ready(port)
        result["post_window_ready"][service] = {"http": code, "status": status}
    post = []
    for index in range(5):
        post.append(sample_resources())
        if index < 4:
            time.sleep(2)
    (OUT / f"{PREFIX}-post-resources.jsonl").write_text(
        "".join(json.dumps(item) + "\n" for item in post), encoding="utf-8")
    (OUT / f"{PREFIX}-resources.jsonl").write_text(
        "".join(json.dumps(item) + "\n" for item in resource_samples), encoding="utf-8")
    (OUT / f"{PREFIX}-summary.json").write_text(json.dumps(result, ensure_ascii=False, indent=2),
                                              encoding="utf-8")
    print(json.dumps({"duration_s": result["duration_s"], "events": events,
                      "post_window_ready": result["post_window_ready"],
                      "tiers": {k: {"attempts": v["attempts"], "http": v["http"],
                                    "status": v["status"],
                                    "normal_attempts": v["normal_attempts"],
                                    "normal_bad": v["normal_bad"],
                                    "injected_attempts": v["injected_attempts"]}
                                for k, v in result["tiers"].items()}},
                     ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
