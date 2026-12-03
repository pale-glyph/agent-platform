#!/usr/bin/env bash
set -Eeuo pipefail

usage() {
  cat <<'USAGE'
Usage: configure-clerk.sh

Create or update the agent-platform-clerk ConfigMap in the cluster selected
by the current kubectl context. The script prompts for any values not already
provided through these environment variables:

  CLERK_JWT_ISSUER          HTTPS issuer URL for the existing Clerk instance
  CLERK_AUTHORIZED_PARTIES  Comma-separated list of allowed frontend origins
  CLERK_PUBLISHABLE_KEY     Publishable key from the same Clerk instance

The ConfigMap contains public configuration. Do not supply a Clerk secret key.
Existing API and UI pods need a restart to pick up changed values.
USAGE
}

if [[ ${1:-} == '--help' || ${1:-} == '-h' ]]; then
  usage
  exit 0
fi
if (( $# != 0 )); then
  usage >&2
  exit 2
fi

prompt_if_missing() {
  local name="$1" label="$2" value
  if [[ -z "${!name:-}" || "${!name}" =~ ^[[:space:]]*$ ]]; then
    printf '%s: ' "$label" >&2
    if ! IFS= read -r value; then
      printf '\nNo value provided for %s.\n' "$name" >&2
      exit 1
    fi
    printf -v "$name" '%s' "$value"
  fi
  if [[ -z "${!name:-}" || "${!name}" =~ ^[[:space:]]*$ ]]; then
    printf 'A value is required for %s.\n' "$name" >&2
    exit 1
  fi
}

prompt_if_missing CLERK_JWT_ISSUER 'Clerk issuer URL (HTTPS)'
prompt_if_missing CLERK_AUTHORIZED_PARTIES 'Allowed frontend origins (comma-separated)'
prompt_if_missing CLERK_PUBLISHABLE_KEY 'Clerk publishable key'
if [[ ! "$CLERK_JWT_ISSUER" =~ ^https://[^/?#[:space:]]+/?$ ]]; then
  printf 'CLERK_JWT_ISSUER must be an HTTPS origin.\n' >&2
  exit 1
fi
if [[ ! "$CLERK_PUBLISHABLE_KEY" =~ ^pk_(test|live)_[a-zA-Z0-9_]+$ ]]; then
  printf 'CLERK_PUBLISHABLE_KEY must be a Clerk publishable key.\n' >&2
  exit 1
fi
if ! command -v kubectl >/dev/null 2>&1; then
  printf 'Missing required command: kubectl\n' >&2
  exit 1
fi

kubectl create namespace agent-platform-system --dry-run=client -o yaml | kubectl apply -f -
kubectl -n agent-platform-system create configmap agent-platform-clerk \
  --from-literal="issuer=$CLERK_JWT_ISSUER" \
  --from-literal="authorized-parties=$CLERK_AUTHORIZED_PARTIES" \
  --from-literal="publishable-key=$CLERK_PUBLISHABLE_KEY" \
  --dry-run=client -o yaml | kubectl apply -f -
printf 'Clerk configuration applied. Restart the API and UI deployments if they are already running.\n'
