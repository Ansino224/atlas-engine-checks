# Atlas crates

Crates are grouped by **tier**; a crate may depend only on crates of the same or a lower tier. The folder of a crate must match the `tier` in its `[package.metadata.atlas]` (checked by `atlas-ci layers`, which runs first in CI). Rules and rationale: [repository-organization.md](../docs/design/foundations/repository-organization.md), [ADR 0024](../docs/adr/0024-crate-tiers-and-layering-checker.md).

| Folder | Tier | Role | May depend on |
|---|---|---|---|
| `core/` | 0 | foundations without hardware or world knowledge | tier 0 |
| `platform/` | 1 | operating system and graphics hardware abstraction | tiers 0 to 1 |
| `services/` | 2 | engine services (spatial, collision, rendering, history) | tiers 0 to 2 |
| `framework/` | 3 | world model and simulation (ECS, reflection, simulation, replay, wire) | tiers 0 to 3 |
| `runtime/` | 4 | application assembly, networking (future) | tiers 0 to 4 |
| `tools/` | 5 | Studio-side and command-line tools | tiers 0 to 5 |

Outside this folder: `packages/` (tier 6, optional `atlas-pkg-*` and `atlas-xr-*`, future), `examples/` (tier 9, leaf programs and reference scenarios).

Every crate needs a module document `docs/modules/<crate>.md` (real API and measured results). New crate checklist: choose the tier, put it in that folder, declare `[package.metadata.atlas]`, write the module document, register it in `[workspace.dependencies]` of the root manifest.
