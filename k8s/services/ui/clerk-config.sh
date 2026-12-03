#!/bin/sh
set -eu

case "${CLERK_PUBLISHABLE_KEY:-}" in
    pk_test_*|pk_live_*) ;;
    *) echo 'CLERK_PUBLISHABLE_KEY must be a Clerk publishable key' >&2; exit 1 ;;
esac
case "$CLERK_PUBLISHABLE_KEY" in
    *[!A-Za-z0-9_]*) echo 'CLERK_PUBLISHABLE_KEY contains invalid characters' >&2; exit 1 ;;
esac
printf '{"publishableKey":"%s"}\n' "$CLERK_PUBLISHABLE_KEY" > /tmp/agent-platform-config.json
