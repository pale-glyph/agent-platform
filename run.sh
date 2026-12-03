#!/usr/bin/env bash

set -Eeuo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
cd "$script_dir"

if [[ ! -f .env ]]; then
  printf 'Missing .env. Create it from example.env before starting the stack.\n' >&2
  exit 1
fi

for command in docker kubectl k3s; do
  if ! command -v "$command" >/dev/null 2>&1; then
    printf 'Missing required command: %s\n' "$command" >&2
    exit 1
  fi
done

# Fail before building or starting services if the selected cluster is unavailable.
kubectl cluster-info --request-timeout=10s >/dev/null
project_scope="$(kubectl get crd projects.paleglyph.com --ignore-not-found -o jsonpath='{.spec.scope}')"
if [[ -n "$project_scope" && "$project_scope" != "Cluster" ]]; then
  printf 'The existing projects.paleglyph.com CRD is %s; Kubernetes cannot change its scope in place. See the Kubernetes Project resource migration notes in README.md before continuing.\n' "$project_scope" >&2
  exit 1
fi
if ! kubectl -n agent-platform-system get configmap agent-platform-clerk >/dev/null 2>&1; then
  printf 'Missing agent-platform-clerk ConfigMap in agent-platform-system; see the Kubernetes API and UI section in README.md.\n' >&2
  exit 1
fi
if [[ -z "$(kubectl -n agent-platform-system get configmap agent-platform-clerk -o jsonpath='{.data.publishable-key}')" ]]; then
  printf 'The agent-platform-clerk ConfigMap needs a publishable-key; see the Kubernetes API and UI section in README.md.\n' >&2
  exit 1
fi

# no longer needed
# docker compose --env-file .env build
# docker compose --env-file .env up --remove-orphans "$@" --detach

# Fresh tags make each rollout use the images just imported into K3s.
image_tag="$(date -u +%Y%m%d%H%M%S)-$$"
controller_image="agent-platform-project-controller:$image_tag"
api_image="agent-platform-k8s-api:$image_tag"
ui_image="agent-platform-k8s-ui:$image_tag"
docker build -f k8s/controllers/project-controller/Dockerfile -t "$controller_image" .
docker build -f k8s/services/api/Dockerfile -t "$api_image" .
docker build -f k8s/services/ui/Dockerfile -t "$ui_image" .
if [[ "$EUID" -eq 0 ]]; then
  docker save "$controller_image" "$api_image" "$ui_image" | k3s ctr images import -
else
  docker save "$controller_image" "$api_image" "$ui_image" | sudo k3s ctr images import -
fi

kubectl apply -f k8s/crds/project-crd.yaml -f k8s/crds/agent-role-crd.yaml -f k8s/crds/llm-crd.yaml
kubectl wait --for=condition=Established --timeout=60s crd/projects.paleglyph.com crd/agentroles.paleglyph.com crd/llms.paleglyph.com
sed "s|image: agent-platform-project-controller:latest|image: $controller_image|" \
  k8s/controllers/project-controller/deployment.yaml | kubectl apply -f -
kubectl rollout status deployment/project-controller -n agent-platform-system --timeout=120s
sed -e "s|image: agent-platform-k8s-api:latest|image: $api_image|" \
    -e "s|image: agent-platform-k8s-ui:latest|image: $ui_image|" \
  k8s/deploy/application.yaml | kubectl apply -f -
kubectl rollout status deployment/agent-platform-api -n agent-platform-system --timeout=120s
kubectl rollout status deployment/agent-platform-ui -n agent-platform-system --timeout=120s
kubectl apply -f k8s/deploy/ingress.yaml
