# Domain boundaries and application ports

This document describes the initial extraction of client domain contracts for [E2.1 / issue #24](https://github.com/glyph-platform/glyph-messenger/issues/24). Glyph remains a modular monolith: the desktop application composes the local adapters and capabilities in one process. The cloud delivery server remains a separate executable.

## Dependency direction

```text
glyph (desktop shell and presentation)
  └─ glyph-core (application facade, session composition and adapters)
       ├─ glyph-domain (pure domain types, transitions and capability ports)
       ├─ glyph-store (redb persistence)
       ├─ glyph-crypto (identity and MLS)
       ├─ glyph-net / glyph-sync (peer and cloud delivery)
       └─ glyph-protocol (wire representations)
```

This diagram shows the application boundary, not every existing dependency. The shell also composes platform, media, and network diagnostics integrations. Those adapters must not become dependencies of the domain.

`glyph-domain` contains the independent `identity`, `messaging`, `delivery`, `calls`, and `attachments` capabilities. Domain contracts do not import GPUI, redb, iroh, the wire protocol, or any implementation crate. Adapter-specific data is supplied through associated types and generic identifiers where appropriate. This keeps capability contracts independent from serialization, storage transactions, networking, and window lifetimes.

Persisted and UI-facing records retain their existing representations at the application boundary. Reusing these compatibility DTOs does not expose the database handle. Domain transition tests run with ordinary values and require no UI runtime or live endpoint.

The extracted rules are used by the running application: message receipt and timeout handling use domain `MessageStatus` transitions; call and shared-media handlers use the generic domain state machines; attachment classification uses the domain helper. `IdentityQueries` and `MessagingQueries` are implemented by core's private `StoreQueries` adapter. `DeliveryPort`, `CallPort` and `AttachmentPort` are implemented for `DeliveryContext` in `session/transport` and used for outbound peer, call and blob operations. Cloud synchronization and MLS orchestration remain in core adapters.

## Session and capability ownership

`glyph-core::Session` is the composition entry point. It creates identity, storage, crypto and network adapters, connects the event streams, and returns application commands, events and a read facade to the shell.

Session implementation is split by capability:

| Module | Responsibility |
| --- | --- |
| `session/runtime` | Command and event dispatch, application snapshots and integration orchestration |
| `session/identity` | Local profile, contacts and peer identity exchange |
| `session/messaging` | Conversation operations, incoming messages, receipts and MLS integration |
| `session/delivery` | Peer/cloud routing, outbox retry and sync event integration |
| `session/calls` | Call and shared-media lifecycle and transport coordination |
| `session/attachments` | Attachment ingestion, retrieval and destination handling |
| `session/transport` | Concrete network implementation of delivery, call and attachment ports |
| `session/backup` | Import/export coordination at the persistence boundary |
| `session/tests` | Existing session integration coverage |

Concrete adapter operations stay in `glyph-core` and the infrastructure crates. Moving an implementation into a capability module does not make redb or iroh part of the pure domain. The runtime remains responsible for sequencing the existing commands and events.

The capability contexts group state, but core handlers still receive shared `RunState`, use a common `Store`, and call across capability modules. They are not independently scheduled services or fully isolated persistence boundaries. The enforced crate boundary separates pure domain contracts and rules from infrastructure; further narrowing of core handler dependencies can proceed behind the same public facade.

## UI read and write boundary

The shell obtains `Session::queries()` and stores a `ReadModel`, whose four operations are defined by `ReadQueries`: `profile`, `contacts`, `chats` and `messages`. Chat and message records carry the unread and attachment data used by presentation features. The concrete storage adapter remains private to core; `Session` no longer exposes `Store`, and `glyph-core` no longer re-exports the concrete database handle.

Writes continue through `AppCommand` and their existing completion/events. A presentation feature must not open a database or acquire a writable persistence handle. A new query belongs on the application read contract and its core adapter; a new mutation belongs on the command boundary. UI state and navigation stores are unrelated to the persistence implementation.

Read queries currently preserve the existing synchronous call behavior. Asynchronous projections, pagination and removal of database latency from the UI thread belong to E2.2. This change also does not implement the supervised workers, deadlines and cancellation isolation planned in E2.5.

## Executable architecture rules

The `architecture` CI job runs independently of native desktop/media builds:

```sh
python -m unittest discover -s scripts -p 'test_check_architecture.py'
python scripts/check_architecture.py
cargo test -p glyph-domain --locked
```

The domain package depends only on serde and its derive support; selecting it does not compile or start the UI, database or network stack. Metadata resolution still covers the whole workspace to inspect dependency boundaries. The CI job overrides the repository's Linux linker flags to use the runner's system linker for this standalone build.

The checker reads `cargo metadata --locked --all-features` and validates:

1. The workspace crate graph is acyclic, including build, target-specific and workspace test dependencies.
2. The complete transitive dependency graph of `glyph-domain` contains no UI, redb, iroh, wire-protocol or implementation crates.
3. The `glyph` shell has no direct dependency on `glyph-store` or redb.

Checks use resolved package IDs and names, so dependency aliases do not bypass the policy. Missing domain packages, incomplete metadata and unresolved graphs fail the check. Regression fixtures cover cycles, indirect forbidden dependencies, renamed dependencies and permitted adapter-to-storage edges.

For a fully cached local checkout, use `python scripts/check_architecture.py --offline`. To inspect previously captured complete metadata, use `--metadata path/to/metadata.json`; metadata created with `--no-deps` is intentionally rejected. The regular Rust build enforces the unavailable concrete `Store` API at UI call sites. Compile-fail doctests also protect the missing `Store` export, missing `Session::store()` accessor, and the read facade's inability to write a profile.
