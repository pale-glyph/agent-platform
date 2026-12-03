# Kubernetes version specification

## Scope and status

The Kubernetes version of Agent Platform will implement its backend platform services, workers, and Kubernetes controllers in Rust. Its administration UI uses React, React Router, Tailwind, and TypeScript; the existing .NET deployment retains its Next.js administration UI. PostgreSQL and NATS JetStream remain the durable store and messaging infrastructure. This is a target architecture, not a claim that the full Rust version has been implemented.

The existing Compose application and its .NET services remain the current implementation. The Kubernetes Agency controller is implemented in Rust; its build, deployment, and test commands are documented in the [README](../README.md#kubernetes-agency-resource). The Rust API verifies Clerk session tokens and exposes Kubernetes Agency data to all signed-in users; the React Router/Tailwind UI lists and displays those resources. Platform business operations and finer-grained authorization remain planned; see [Kubernetes API and UI](../README.md#kubernetes-api-and-ui). The separate knowledge-base specification describes its current .NET design; any Kubernetes Rust implementation must preserve its documented service contracts and behavior.

## Platform requirements

- Preserve the platform's API and domain behavior, including project isolation, immutable agent versions, one conversation per pinned agent thread, and explicit per-tool MCP grants. The UI accesses business operations through the API, never directly through PostgreSQL or NATS.
- Keep PostgreSQL authoritative for business state and event history. Record state changes and outbound message intent atomically in a transactional outbox. JetStream is a delivery mechanism, not the sole business record.
- Make message handling safe for at-least-once delivery with stable identifiers, idempotent transitions, and acknowledgements only after durable success or safe retry recording. Publish lifecycle events to the pinned version's configured targets with stable event and schema identifiers.
- Persist ordered conversations and steering before dispatch. Record command outcomes, immutable run lifecycle transitions, audit decisions, and explicit deadlines and timeout outcomes for runs awaiting input.
- Enforce deny-by-default MCP access and project scope. Route built-in platform MCP mutations through the control-plane application layer, not directly to PostgreSQL or NATS.
- Keep domain logic independent of Kubernetes, database, messaging, and HTTP infrastructure. Use asynchronous I/O, cancellation and graceful shutdown; validate API input and return problem details. Use migrations for schema changes and keep secrets and sensitive payloads out of logs and source control.

## Kubernetes controller transition

The Rust Agency controller reconciles the cluster-scoped `paleglyph.com/v1alpha1` Agency resource, including ownership checks, namespace and quota management, managed services, deletion finalizers, and retry behavior. It must not silently adopt resources owned by another Agency. It handles repeated reconciliation safely and keeps Kubernetes Agencies separate from platform projects in PostgreSQL until an explicit synchronization design is introduced.

Agency replaces the previous Kubernetes Project kind and uses separate UID ownership labels and a finalizer. Existing Projects and their managed resources require a planned migration or reset; no automatic migration is implemented. The deployment has a single replica and uses the Recreate strategy. Stop any separately managed old controller before starting the Agency controller; leader election is not implemented.

## Verification

Rust changes must pass `cargo fmt` checks, `cargo clippy`, and relevant `cargo test` suites. Add domain unit tests and integration tests for PostgreSQL, NATS, and Kubernetes boundaries as they are introduced, including duplicate delivery and reconciliation, ownership conflicts, deletion, and restart recovery. Continue to run the repository's .NET and administration UI checks where applicable, and update the README when setup, configuration, architecture, or behavior changes.
