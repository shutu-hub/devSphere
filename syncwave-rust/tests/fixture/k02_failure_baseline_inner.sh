#!/usr/bin/env bash
# Run only inside the Rust verification container. Mutates an isolated /tmp copy,
# never the mounted repository, and expects the genuine test assertion to fail.
set -euo pipefail
rm -rf /tmp/syncwave-baseline
cp -a /workspace /tmp/syncwave-baseline
sed -i 's/assert!(error.0.starts_with("config_"));/assert!(!error.0.starts_with("config_"));/' \
  /tmp/syncwave-baseline/crates/platform/tests/rules.rs
cd /tmp/syncwave-baseline
set +e
# Isolated target: a deliberately failing copy must never replace the real
# workspace's shared target artifacts.
CARGO_TARGET_DIR=/tmp/syncwave-baseline-target cargo test -p syncwave-platform --locked --test rules > /tmp/syncwave-baseline.log 2>&1
rc=$?
set -e
echo "expected_baseline_failed_rc=$rc"
test "$rc" -ne 0
cat /tmp/syncwave-baseline.log
