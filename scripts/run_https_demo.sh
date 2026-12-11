#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CERT_DIR="${ROOT_DIR}/certs"
CERT_FILE="${CERT_DIR}/dashboard.crt"
KEY_FILE="${CERT_DIR}/dashboard.key"
HTTPS_ADDR="127.0.0.1:8443"
DASHBOARD_TOKEN="${DASHBOARD_TOKEN:-rover-2026-local}"

mkdir -p "${CERT_DIR}"

if [[ ! -f "${CERT_FILE}" || ! -f "${KEY_FILE}" ]]; then
  openssl req \
    -x509 \
    -newkey rsa:2048 \
    -nodes \
    -keyout "${KEY_FILE}" \
    -out "${CERT_FILE}" \
    -sha256 \
    -days 30 \
    -subj "/CN=127.0.0.1" \
    -addext "subjectAltName=IP:127.0.0.1,DNS:localhost"
fi

echo "HTTPS dashboard: https://${HTTPS_ADDR}/"
echo "The certificate is self-signed for local demo use."
echo "Dashboard API token: ${DASHBOARD_TOKEN}"

cd "${ROOT_DIR}"
cargo run -p station-sim -- \
  --https \
  --addr "${HTTPS_ADDR}" \
  --cert "${CERT_FILE}" \
  --key "${KEY_FILE}" \
  --token "${DASHBOARD_TOKEN}"
