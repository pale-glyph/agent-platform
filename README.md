# Agent Platform

> A platform for operating long-running, message-driven AI agents: define an agent, give it work, observe its execution, and retain an auditable record of the result.

Agent Platform is an in-progress management and execution service built with **.NET**, **PostgreSQL**, and **NATS JetStream**. Its planned Kubernetes version will use **Rust** for platform services and controllers. It is designed around the concerns that emerge once agents move beyond a single request/response: durable work queues, retries, execution state, human steering, run history, and operational visibility.

## Why this project?

Most agent demos focus on prompting. This project focuses on the platform around the prompt: the control plane that manages agents and work, and the execution plane that processes that work reliably.

The goal is to demonstrate pragmatic backend engineering rather than to present a production-ready hosted service. The public API and implementation will evolve as the platform takes shape.

## Intended capabilities

- Register and version agent definitions, including configuration and execution policy.
- Submit asynchronous tasks to a named agent.
- Schedule, dispatch, and track execution runs through explicit state transitions.
- Exchange durable messages with an agent before and during a run, including steering instructions, clarifications, and approvals.
- Deliver steering commands to active workers promptly while retaining an ordered, auditable conversation history.
- Expose a built-in platform MCP server so UI-created, explicitly authorised agents can manage approved project resources through tools.
- Deliver work to workers through durable JetStream streams and consumers.
- Retry transient failures with bounded attempts and back-off; surface terminal failures for review.
- Cancel queued or running work where the worker supports cooperative cancellation.
- Store execution metadata, output references, and an append-only event history in PostgreSQL.
- Expose health, readiness, metrics, and structured logs suitable for local observability.

## Architecture

```mermaid
flowchart TB
    HUMAN["Human operator"]
    API["API / Control Plane<br/>ASP.NET Core (.NET)"]
    DB[("PostgreSQL<br/>agents, tasks, runs, events")]
    NATS[("NATS JetStream<br/>durable commands and events")]
    WORKER["Worker Services<br/>execute runs and publish lifecycle events"]

    HUMAN <--> API
    API --> DB
    API --> NATS
    NATS --> WORKER
    WORKER --> DB
    WORKER --> NATS
```

The API owns durable business state in PostgreSQL. JetStream is used for asynchronous commands and lifecycle events, allowing workers to scale independently from the API. Consumers must be idempotent: a message can be delivered more than once, while a run should be executed at most once from the application's point of view.

## Core domain

| Concept | Description |
| --- | --- |
| **Project** | The resource and isolation boundary for agents and MCP servers. |
| **Agent** | A reusable logical definition; immutable versions hold its executable configuration. |
| **Agent thread** | A stateful, durable conversation pinned to one agent version. |
| **MCP server** | A project-scoped tool integration available only through an explicit agent-version grant. |
| **Platform administration agent** | A regular project agent, created in the UI, with explicit grants to platform-configuration tools. |
| **Task** | A request submitted to an agent, with input and execution policy. |
| **Run** | One concrete attempt to execute a task. |
| **Conversation** | The ordered, durable exchange between a human operator and an agent for a task or run. |
| **Steering message** | An operator instruction or response that changes, clarifies, pauses, or approves work in progress. |
| **Worker** | A stateless process that claims and performs runs. |
| **Event** | An immutable lifecycle record, such as `RunQueued`, `RunStarted`, or `RunCompleted`. |

An initial run lifecycle is as follows. A running agent can emit a question or checkpoint; it then waits for an operator response or a configured timeout. Operators can also steer a run without a prior request.

```mermaid
stateDiagram-v2
    [*] --> Created
    Created --> Queued
    Queued --> Running
    Queued --> Cancelled
    Running --> Succeeded
    Running --> AwaitingInput: question or approval required
    AwaitingInput --> Running: operator response
    AwaitingInput --> Failed: input timeout
    Running --> Running: steering instruction
    Running --> RetryScheduled
    RetryScheduled --> Queued
    Running --> Failed
    Running --> Cancelled
```

## Technology choices

| Area | Choice | Role |
| --- | --- | --- |
| Runtime | .NET / ASP.NET Core (existing); Rust (planned Kubernetes version) | HTTP API, background services, workers, and Kubernetes controllers |
| Database | PostgreSQL | Source of truth for configuration and execution history |
| Messaging | NATS JetStream | Durable dispatch, consumer acknowledgements, event fan-out |
| Administration UI | Next.js (React) + TypeScript | Project administration, CRUD, agent-thread conversations, and run operations |
| Data access | Entity Framework Core (existing .NET services) | PostgreSQL migrations and persistence mapping |
| Observability | OpenTelemetry *(planned)* | Traces, metrics, and structured diagnostics |
| Local stack | Docker Compose | Reproducible API, worker, administration UI, PostgreSQL, and NATS environment |

## Design documents

- [System architecture diagram](docs/architecture.md) — current services, data stores, and communication paths.
- [High-level domain architecture](docs/design/001-high-level-domain-architecture.md) — project-scoped resources, agent definitions, MCP servers, and stateful agent threads.
- [Administration UI architecture](docs/design/002-administration-ui-architecture.md) — the Next.js-based administration application and its boundaries.
- [Platform administration agent](docs/design/003-platform-administration-agent.md) — a UI-created agent that configures its project through explicitly granted MCP tools.
- [Agent consumer specification](docs/agent-consumer-specification.md) — integrate a coding agent with chat threads and signed webhook events.
- [Knowledge Base microservice specification](docs/knowledge-base-microservice-specification.md) — proposed project-scoped documents, asynchronous pgvector indexing, and explicitly granted MCP retrieval.
- [Kubernetes version specification](docs/kubernetes-version-specification.md) — Rust implementation target, shared platform requirements, and transition from the existing controller.

## Repository status

Platform administrators can discover the built-in platform MCP tool catalog through the Clerk-authenticated `GET /api/platform-mcp/tools` endpoint (proxied by the admin application). Agent tool calls continue to use the agent API key and explicit grants.

This repository is at the foundation stage. It includes an initial .NET solution, separate frontend and application-facing thread API hosts, a worker host, a Next.js administration UI, PostgreSQL/NATS infrastructure, project/agent CRUD, project-scoped MCP server configuration, and project webhooks with transactional delivery retries. The built-in platform MCP endpoint can list projects, retrieve a project with its agents, MCP servers, and webhooks, and create, update, or delete those resources through the control-plane services. An agent may select one platform LLM configuration and receives MCP access only through explicit, persisted per-tool grants to servers in its project. The UI marks an agent without an LLM as misconfigured. MCP server tool definitions are cached durably for each server's configured TTL and can be cleared from the administration UI. Agent threads can now be triggered with an initial prompt; their durable, cursor-paginated timeline records messages and tool calls. Operators may send a queued message (one pending message at a time) or a steering message, which records a cooperative cancellation request for an active execution. Every stored message and tool call creates an `agent.message` or `agent.tool_call` webhook delivery in the same database transaction. Clerk protects the administration UI and browser-facing API endpoints. Authenticated Clerk users are tracked as accounts in PostgreSQL. Worker-side model invocation and MCP tool execution remain the next implementation stages.

Successful LLM completions are retained as 15-minute usage buckets. Each completion increments independent platform-, project-, agent-, and LLM-configuration-level aggregates. A bucket reports `callCount`, `inputTokens`, `cachedInputTokens`, `outputTokens`, `reasoningTokens`, and provider-reported `totalTokens`; token fields are zero when a compatible provider omits its `usage` object. Read the buckets with optional half-open `from`/`to` timestamps:

- `GET /api/usage/platform`
- `GET /api/projects/{projectId}/usage`
- `GET /api/projects/{projectId}/agents/{agentId}/usage`
- `GET /api/llm-configurations/{id}/usage`

The application-facing thread API, exposed locally at `http://localhost:8081`, requires an agent API key in `Authorization: Bearer <key>`. Keys are created, displayed once, and revoked from the selected agent's **API keys** control in the administration UI; each key is restricted to that agent's own threads. It provides:

- `POST /api/projects/{projectId}/agents/{agentId}/threads` with `{ "initialPrompt": "..." }`
- `GET /api/projects/{projectId}/agent-threads/{threadId}`
- `GET /api/projects/{projectId}/agent-threads/{threadId}/timeline?afterSequence={cursor}&limit={1..100}`
- `POST /api/projects/{projectId}/agent-threads/{threadId}/messages` with `{ "content": "...", "delivery": "Queued" | "Steering" }`
- `GET /api/projects/{projectId}/agent-threads/`
- `DELETE /api/projects/{projectId}/agent-threads/{threadId}`

## Kubernetes Agency resource

The Kubernetes version is specified to use Rust for its platform services and
controllers. The Agency controller is implemented in Rust. See the
[Kubernetes version specification](docs/kubernetes-version-specification.md).

The cluster-scoped `Agency` custom resource definition is in
`k8s/crds/agency-crd.yaml`, with an example in `k8s/crds/examples/agency-example.yaml`. Install
the definition with `kubectl apply -f k8s/crds/agency-crd.yaml`, then create the
example with `kubectl apply -f k8s/crds/examples/agency-example.yaml`.

Agencies use the `paleglyph.com/v1alpha1` API group. An Agency is a new
resource kind; Kubernetes does not rename existing Project resources or retain
their UIDs automatically.

`metadata.name` identifies the Kubernetes object across the cluster;
`spec.name` is the agency display name and must contain a non-whitespace
character and be at most 200 characters. The controller uses `metadata.name`,
not the display name, to name namespaces. There is no synchronization with the
platform API or PostgreSQL; PostgreSQL remains authoritative for platform projects.

The optional `spec.agentNamespaces` array describes agent namespaces by their
Kubernetes namespace name. Each entry requires `resourceLimits.cpu` and
`resourceLimits.memory` as strings using Kubernetes quantity notation, such
as `"2"` and `4Gi`. The controller creates an agency namespace named
`<metadata.name>`, an agent namespace named `<metadata.name>--<agent namespace name>`,
and a partner namespace named `<metadata.name>--<agent namespace name>--services`
for each entry. All generated names must be unique valid DNS labels of at most
63 characters. It applies a ResourceQuota for `limits.cpu` and `limits.memory` in each agent namespace;
the Kubernetes API validates quantity syntax. A quota requires workloads to
specify corresponding resource limits. The partner services namespace has no
ResourceQuota configured by the controller.

Each services namespace contains three controller-managed Deployments and
cluster-internal Services: `squid-proxy` on port 3128, and
`mcp-gateway` and `llm-gateway` on port 5678. Squid is a forward proxy; its
initial configuration denies all requests until filtering rules are defined.
Agents are not automatically configured or forced to route traffic through it;
network enforcement and proxy policy are not yet implemented.
The gateway Deployments run HTTP echo placeholders, not the final gateways.
Their pod templates carry the `paleglyph.com/workload-role` label with values
`proxy`, `mcp-gateway`, and `llm-gateway`. Agent workload creators should use
`paleglyph.com/workload-role: agent`. The API and UI display these roles alongside health without exposing workload
names; unlabeled agent entries default to Agent and unlabeled services to Unknown.
Existing managed workloads receive the new labels when the controller reconciles
their pod templates.
The Squid configuration is stored in the `squid-config` ConfigMap. The
controller restores its managed resources if they are changed or deleted.
The cluster must be able to pull the Squid and placeholder images.
On upgrade, the controller removes the previous `squid-reverse-proxy`
Deployment and Service when they belong to the Agency. Clients using that
Service's DNS name must switch to `squid-proxy`.

Build the controller image from the repository root with
`docker build -f k8s/controllers/agency-controller/Dockerfile -t agent-platform-agency-controller:latest .`.
Make that image available to the cluster (or change the image in the deployment),
then install it with `kubectl apply -f k8s/controllers/agency-controller/deployment.yaml`.
The controller runs in-cluster and reconciles every 10 seconds. Run one replica;
leader election is not implemented.

Run the controller's simulated API checks with
`cargo test --locked --manifest-path k8s/controllers/agency-controller/Cargo.toml`.
For a host build, install the Rust toolchain and run `cargo build --locked
--manifest-path k8s/controllers/agency-controller/Cargo.toml`.
VS Code recommends the rust-analyzer extension and is configured to load the
controller's Cargo project when the repository root is opened.

**Migration from Kubernetes Projects:** This is a breaking change. The new
`agencies.paleglyph.com` CRD, `/api/agencies` routes, agency controller, and
`paleglyph.com/agency-uid` ownership labels do not automatically migrate old
`projects.paleglyph.com` objects, `/api/projects` clients, or managed resources.
`run.sh` refuses to start while the old Project CRD exists. Do not delete a
Project or its CRD to bypass this check: the old finalizer deletes managed
namespaces and their contents, including role, LLM, and Secret resources.

Before upgrading an existing installation, back up Project specs, roles, LLMs,
Secrets, persistent volumes, and other workload data using your established
backup process. Plan and test restoration to newly provisioned Agency namespaces;
new Agencies have new UIDs and cannot adopt namespaces and workloads owned by
Projects. Project and Agency controllers must not concurrently manage the same
namespaces. After a verified backup and an explicitly planned migration or reset,
retire the old resources and controller and remove the old CRD; only then deploy
the Agency CRD and controller and restore the saved data. No automatic in-place
or lossless migration is provided.

The controller owns namespaces using the Agency UID and will not adopt an
existing namespace or quota. Agency names and generated namespace names are
cluster-wide and must be unique. Removing an
entry deletes its agent and services namespaces and everything in them. Deleting an Agency
deletes all its managed namespaces and their contents. The controller first deletes
its owned service Deployments and Services, including when a namespace is already
terminating; a finalizer waits for namespace deletion to finish. Kubernetes still
removes other namespace contents and any remaining finalizers. Keep the controller running while deleting Agencies. Errors
such as name collisions and invalid generated names are logged and retried.

## Kubernetes AgentRole resource

The namespace-scoped `AgentRole` CRD is defined alongside the agency controller
in `k8s/crds/agent-role-crd.yaml`. Install it with
`kubectl apply -f k8s/crds/agent-role-crd.yaml` and wait for it with
`kubectl wait --for=condition=Established --timeout=60s crd/agentroles.paleglyph.com`.
`run.sh` installs the Agency, AgentRole, Llm, and McpServer CRDs.

An AgentRole describes an AI agent's role through required nonblank `spec.role`,
`spec.roleDescription`, and `spec.systemPrompt` fields. Create it in the
agency namespace (named after the Agency's `metadata.name`) after the agency
controller has provisioned that namespace. The example in
`k8s/crds/examples/agent-role-example.yaml` targets `example-agency`; adjust
its namespace to your agency before applying it. Roles in different agency
namespaces are independent. Kubernetes namespace RBAC controls access to these
resources; the CRD itself can also be created in other namespaces. Deleting a
agency also deletes the roles in its agency namespace.

The agency workspace has sidebar navigation for its overview, agent namespaces,
agent roles, LLMs, and MCP servers. The agent roles page can list, create, edit, and delete
roles through the API.
The API exposes `GET` and `POST /api/agencies/{agency}/roles` and
`PATCH` and `DELETE /api/agencies/{agency}/roles/{name}`.
All signed-in users can read and manage roles across all agencies. This is the
current administrator model; agency-level authorization is not implemented.
Updates
and deletes reject stale versions. The API checks agency namespace ownership
before accessing roles; the API's Kubernetes service account has read and write
permissions on AgentRole resources. Role values, including prompts, are stored
in Kubernetes and should not contain credentials.

The resource is a role definition only: the controller does not currently create
agents, apply roles to them, or synchronize roles with PostgreSQL. It does not
change the requirement that an agent thread is pinned to an immutable agent
version. Do not include credentials or provider keys in role definitions.

## Kubernetes LLM resource

An `Llm` in an agency's namespace defines a display name, an HTTPS endpoint,
a nonempty set of model names, a default model from that set, and a reference
to a credential Secret and key in the same agency namespace. Install
`k8s/crds/llm-crd.yaml` or use `run.sh`; the example is in
`k8s/crds/examples/llm-example.yaml`. The agency page supports listing, creating,
editing, and deleting LLMs through `/api/agencies/{agency}/llms`. All signed-in
users can manage LLMs under the current administrator model. Updates and deletes
reject stale versions; deletion does not delete the referenced Secret.

The UI accepts a provider API key when creating an LLM and allows an optional
replacement when editing it. The API creates an immutable Kubernetes Secret in
the agency namespace using a generated name based on the LLM ID, and saves only
its name and key in the LLM resource. Responses report whether a reference is
configured without returning the reference or the API key. An edit without a new
key preserves the current reference. Existing external Secret references remain
supported by the API.

A rotation creates a new Secret before updating the LLM, so an unsuccessful or
concurrent update cannot overwrite a key already in use. Old Secrets, and any
unreferenced Secrets left by failed operations, are retained; deletion of an LLM
does not delete its Secrets. Operators should clean up unreferenced Secrets only
after verifying that no consumers need them. Deleting an agency removes its
namespace and its Secrets. The API service account has permission to create
Secrets, but not to read or list them. Restrict Kubernetes Secret access,
configure encryption at rest and transport security for the cluster and UI, and
avoid recording request bodies in proxies or audit logs. Kubernetes Secrets are
not encrypted at rest by default on all clusters. Do not put secrets in endpoint
URLs. URLs must use HTTPS and cannot contain user information, query parameters,
or fragments. Creating an LLM does not contact its provider, create an agent
version, or configure outbound network permissions; actual LLM execution and
credential consumption are not implemented by this resource.

## Kubernetes MCP server resource

An agency-scoped `McpServer` describes a name, an HTTPS endpoint, and an API key.
The agency's MCP servers page and `/api/agencies/{agency}/mcp-servers` support
listing, creation, updates, and deletion. The controller resources are defined
in `k8s/crds/mcp-server-crd.yaml`; a sample is in
`k8s/crds/examples/mcp-server-example.yaml`. The endpoint URL cannot contain user
information, query parameters, or fragments. Saving a server does not connect to
it, discover tools, or create an agent grant. MCP access remains deny-by-default:
a pinned agent version must have an explicit tool-level grant to a server in its
agency, subject to the platform server exception described in AGENTS.md.

API keys are write-only. As with LLM keys, the API creates immutable Secrets in
the agency namespace, retains existing keys on ordinary edits, and does not
return keys or Secret references. Rotations create new Secrets, and old or
unreferenced Secrets are retained for operator review; deleting a server does
not delete its Secrets. The encryption-at-rest, transport-security, and request
logging considerations above also apply to MCP keys. The current Kubernetes UI
and API do not yet execute MCP calls or apply agent tool grants.

## Kubernetes API and UI

The Kubernetes application includes an initial Rust asynchronous REST API in
`k8s/services/api` and a React, React Router, and Tailwind UI in `k8s/services/ui`. The API
provides `GET /api/health/live`, `GET /api/health/ready`, `GET /api/me`,
`GET /api/agencies`, `GET /api/agencies/{name}`, and
`GET /api/agencies/{agency}/agent-namespaces/{name}`.
The health endpoints report process health and do not check PostgreSQL, NATS,
or Kubernetes. All other routes require a Clerk session token in an
`Authorization: Bearer <token>` header; `/api/me` returns its user ID. The
API verifies RS256 signatures against the configured Clerk issuer's JWKS, the
issuer, expiry, not-before time, session ID, and any authorized-party claim.
It rejects pending sessions. Signing keys are cached for five minutes; a key
rotation can take up to five minutes to be recognized. Authentication does not
yet provide agency authorization; every signed-in user is currently treated as
an administrator. Other business operations require an authorization design. Every signed-in user can read all
Agency records, including their identifiers, display names, and creation times.
The API currently reads Kubernetes Agency resources; these are separate from
platform projects in PostgreSQL and are not synchronized. Agent information is
available as agent namespaces, agents, and services. The API uses readiness
conditions to report healthy, unhealthy, or unknown; missing readiness information
is unknown. Missing backing resources return unavailable lists rather than empty
ones. The API checks ownership before reading each backing namespace and uses a
dedicated service account with read-only Agency, namespace, and pod permissions,
AgentRole, Llm, and McpServer write permissions, and permission to create Secrets.
The UI uses Clerk sign-in and sign-up and calls the API with the signed-in user's
session token. The Kubernetes application is separate from the existing .NET API and Next.js administration
application.

For local development, install Rust and Node.js, then run these commands in
separate terminals from the repository root:

```bash
export CLERK_JWT_ISSUER='https://your-clerk-issuer.example'
export CLERK_AUTHORIZED_PARTIES='http://localhost:5173'
export VITE_CLERK_PUBLISHABLE_KEY='<your-clerk-publishable-key>'
cargo run --locked --manifest-path k8s/services/api/Cargo.toml
cd k8s/services/ui && npm ci && npm run dev
```

Use the same existing Clerk instance's issuer and publishable key, and a
comma-separated list of exact allowed frontend origins (without trailing
slashes); these example values are placeholders. Export the publishable key in
the terminal running Vite. The API fails to start if either of its settings is
absent or invalid. Configure the UI origin in the Clerk dashboard as needed.
Health checks do not require a token. Other requests require a Clerk session
token, for example `curl -H "Authorization: Bearer $CLERK_SESSION_TOKEN"
http://localhost:8080/api/me`. Do not put session tokens in source control.

Open the Vite URL printed in the terminal. Vite proxies `/api` to port 8080;
the API listens on `0.0.0.0:8080` by default, configurable with
`API_LISTEN_ADDRESS`. Run `cargo test --locked --manifest-path
k8s/services/api/Cargo.toml` (requires the `openssl` executable to generate a temporary
test key) and `npm run build` in `k8s/services/ui` to verify the applications.
VS Code's rust-analyzer configuration includes both Rust crates.

To build and deploy the initial Kubernetes containers:

```bash
docker build -f k8s/services/api/Dockerfile -t agent-platform-k8s-api:latest .
docker build -f k8s/services/ui/Dockerfile -t agent-platform-k8s-ui:latest .
export CLERK_PUBLISHABLE_KEY="$VITE_CLERK_PUBLISHABLE_KEY"
./k8s/scripts/configure-clerk.sh
kubectl apply -f k8s/deploy/application.yaml
kubectl -n agent-platform-system port-forward service/agent-platform-ui 8080:8080
```

Make both images available to the cluster nodes or update the manifest with
registry image references before applying it. Open
`http://localhost:8080` after port forwarding. The UI container proxies
same-origin `/api/` requests to the API Service. The Services are cluster-internal;
`run.sh` also applies the ingress described below. All signed-in users can manage roles across agencies; agency-level
authorization is not yet implemented. The ConfigMap contains public configuration, not the Clerk
secret key. The UI reads the publishable key at container startup, not build time.
Restart the API and UI deployments after changing the ConfigMap so new values
take effect; `run.sh` will also roll out fresh images.

`configure-clerk.sh` creates the namespace if needed and creates or updates the
Clerk ConfigMap in the current `kubectl` context. It prompts for the issuer,
allowed frontend origins, and publishable key when they are not already set in
`CLERK_JWT_ISSUER`, `CLERK_AUTHORIZED_PARTIES`, and `CLERK_PUBLISHABLE_KEY`;
`--help` lists the inputs. It does not read `.env` or restart existing
deployments. To apply changed values without running `run.sh`, use
`kubectl -n agent-platform-system rollout restart deployment/agent-platform-api deployment/agent-platform-ui`.

For access through the K3s Traefik ingress controller, `run.sh` applies the
ingress automatically. For a manual deployment, apply the ingress after
deploying the application:

```bash
kubectl apply -f k8s/deploy/ingress.yaml
```

Point the host configured in `k8s/deploy/ingress.yaml` at the ingress
controller's reachable address, then open `http://<ingress-host>/`. Requests to `/api` and its subpaths go
directly to the API Service without rewriting the path; all other paths go to
the UI Service. For example, `/api/health/ready` returns the API readiness
response. The ingress uses the `traefik` ingress class and plain HTTP for local
development; change the host and ingress class for your environment. Configure
TLS and appropriate authorization before exposing the application beyond a trusted
local environment. The existing UI port-forward remains available without applying
the ingress; its origin must also be allowed by Clerk and the API.

## Project layout

```text
apps/
  agent-platform-admin/         Next.js administration UI
  agent-platform-services/
    src/
      AgentPlatform.Api/        Platform HTTP endpoints and control-plane services
      AgentPlatform.Application/ Use cases, contracts, and domain orchestration
      AgentPlatform.Domain/      Domain model and business rules
      AgentPlatform.Infrastructure/ PostgreSQL and NATS implementations
      AgentPlatform.Worker/      Background execution host
  knowledge-base/               Independently deployable knowledge-base solution
    src/
      KnowledgeBase.Api/         Project-scoped knowledge-base HTTP API
      KnowledgeBase.Core/        Knowledge-base domain and persistence port
      KnowledgeBase.Service/     PostgreSQL persistence adapter
      KnowledgeBase.Worker/      Independent document-indexing worker
tests/
  AgentPlatform.UnitTests/
  AgentPlatform.IntegrationTests/
docker-compose.yml              Local application and infrastructure stack
run.sh                          Starts the local stack and deploys the Kubernetes services to K3s
AGENTS.md                       Repository instructions for coding agents
docs/design/                    Architecture and design records
```

## Local development

Prerequisites:

- Docker with Docker Compose
- A local single-node K3s cluster, `kubectl` configured for that cluster, and
  permission to apply cluster-scoped resources. The local `k3s` command needs
  root access; `run.sh` uses `sudo` for the image import when run as a non-root user.

Create your local configuration from the tracked template, then update any values required for your machine. `.env` is deliberately ignored by Git.

```bash
cp example.env .env
```

Set `NEXT_PUBLIC_CLERK_PUBLISHABLE_KEY`, `CLERK_SECRET_KEY`, and `CLERK_JWT_ISSUER` in `.env` for one Clerk instance. The issuer is the instance URL (for example, `https://example.clerk.accounts.dev`). The administration UI forwards Clerk session tokens to the control-plane API, where they are validated and used to create/update durable account records. Never commit the secret key.

The control plane is deny-by-default. Set `ADMINISTRATION__BOOTSTRAP_ADMIN_CLERK_USER_IDS` to one or more comma-separated Clerk user IDs before the first administrator signs in. Bootstrap identities are persisted as administrators; administrators may then list accounts and grant or revoke administrator status through `PUT /api/accounts/{clerkUserId}/administrator` with `{ "isAdmin": true | false }`. All non-administrator accounts receive `403` from control-plane endpoints.

To enable the dedicated administration chat, create a normal project agent named Jim, grant it the required platform MCP tools, create an API key for it in **Agents → API keys**, then set its UUID as `JIM_AGENT_ID` and the generated key as `JIM_AGENT_API_KEY` in `.env`. The API key is server-only and must not use a `NEXT_PUBLIC_` prefix. Rebuild the administration image after changing either value.

Before running `run.sh`, create the namespace and `agent-platform-clerk`
ConfigMap as shown in [Kubernetes API and UI](#kubernetes-api-and-ui), using
your existing Clerk issuer and the origins permitted to obtain session tokens.
For an ingress, include its actual UI origin in `CLERK_AUTHORIZED_PARTIES`.
Existing ConfigMaps must be updated with the `publishable-key` field as shown
above. The script checks that the ConfigMap and publishable key exist before
starting Compose services.

Build and start the Compose services, then build and import the Agency
controller, Kubernetes API, and UI images into local K3s and deploy the CRD,
controller, application, and ingress:

```bash
./run.sh -d
docker compose ps
```

`run.sh` deploys to the cluster selected by the current `kubectl` context; it
does not create the example Agency. The images are imported only into the local
K3s node, so multi-node clusters need a registry or image distribution to every
eligible node. The script waits for the CRD and all three deployment rollouts
and exits with an error if any fails. Compose services may already be running if a
later Kubernetes deployment step fails.

### Knowledge bases

The dedicated `knowledge-base-api` container exposes project-scoped knowledge bases at
`/api/projects/{projectId}/knowledge-bases`. Creating or replacing a document
persists its source revision, indexing job, and transactional outbox intent
before returning `202 Accepted`. The independently deployed `embedding-worker`
Compose service claims those durable jobs and writes the replacement chunk set
atomically. It owns a separate `knowledge_base` database on the platform PostgreSQL server.
`project_id` is an opaque platform reference: the knowledge-base schema has no
foreign keys to platform tables. The platform validates agent grant references
through the service's internal validation endpoint, authenticated with
`KNOWLEDGE_BASE_SERVICE_KEY`.

The administration UI is exposed through the external Traefik gateway at
`https://agent-platform.${DNS_SUFFIX}`.
Set `DNS_SUFFIX` in the environment used to run Compose. PostgreSQL remains
published on the host at `localhost:${POSTGRES_PORT}` (5420 in the provided
`.env`); the application APIs and administration UI are available only on the
internal Compose networks.

### External MCP servers

The API and worker also join the external Docker network named by `MCP_NETWORK_NAME` (default: `agent-platform-mcp`). Create it once before starting the stack:

```bash
docker network create agent-platform-mcp
```

Attach each separately deployed MCP server container to that network. Configure its project MCP-server endpoint using that container's network DNS name, for example `http://my-mcp-server:3000/mcp`. MCP server ports do not need to be published to the host unless another host-side client needs access.

Before configuring an LLM, webhook, or MCP server, allowlist its hostname in `.env`. `OUTBOUND_HTTP__ALLOWED_LLM_HOSTS`, `OUTBOUND_HTTP__ALLOWED_WEBHOOK_HOSTS`, and `OUTBOUND_HTTP__ALLOWED_MCP_HOSTS` are comma-separated and deny all destinations by default. All LLM and webhook destinations must be public HTTPS endpoints. An internal HTTP MCP hostname must appear in both `OUTBOUND_HTTP__ALLOWED_MCP_HOSTS` and `OUTBOUND_HTTP__INTERNAL_MCP_HOSTS`; use this narrowly for the named Docker MCP network.

For host-based development, install the .NET SDK and Node.js as well. The backend projects are under `apps/agent-platform-services/src`:

```bash
dotnet restore
dotnet test
dotnet run --project apps/agent-platform-services/src/AgentPlatform.Api --urls http://localhost:8080
dotnet run --project apps/agent-platform-services/src/AgentPlatform.AgentApi --urls http://localhost:8081
dotnet run --project apps/agent-platform-services/src/AgentPlatform.Worker

cd apps/agent-platform-admin
npm install
npm run dev
```

The browser accesses projects through same-origin Next.js route handlers; the
administration container forwards control-plane calls to the frontend API and
thread interactions to the thread API over the internal Compose network. For
host-based backend development, provide equivalent environment variables through
your preferred local-secret mechanism.

Persistent local data is held in named Docker volumes. Stop the stack with `docker compose down`; include `--volumes` only when you intentionally want to discard local data.

Never commit credentials or provider keys. Keep them in the ignored `.env` file or a local secret manager.

## Engineering principles

- **Durability first:** state changes are recorded before work is considered accepted.
- **Idempotency by design:** handlers tolerate redelivery and retry safely.
- **Explicit state:** lifecycle transitions are validated and observable.
- **Separation of concerns:** API/control-plane responsibilities remain separate from execution workers.
- **Operability:** failures should be diagnosable from logs, metrics, traces, and persisted events.

## Roadmap

- [ ] Solution scaffold, local Docker Compose stack, and configuration validation
- [ ] Agent and task APIs with PostgreSQL migrations
- [ ] Transactional outbox and JetStream dispatch
- [ ] Worker execution host with retries, leases, and cancellation
- [ ] Durable operator conversations, run checkpoints, and in-flight steering
- [ ] Run history, filtering, and event timeline endpoints
- [ ] OpenTelemetry instrumentation and integration tests
- [ ] Example agent implementation and end-to-end demo

## License

A license will be selected before the first public release.

## C# formatting

C# files use the repository's `.editorconfig`: four-space indentation, LF line endings, a final newline, and braces and control-flow keywords on separate lines. Use `dotnet format AgentPlatform.sln` to apply the .NET formatting rules, and `dotnet format AgentPlatform.sln --verify-no-changes` to check them. The knowledge-base solution can also be formatted independently with `dotnet format apps/knowledge-base/KnowledgeBase.sln`.

Keep at most one consecutive blank line in C# files. Check this separately with `python3 scripts/check-csharp-blank-lines.py`; `dotnet format` does not enforce that limit.
