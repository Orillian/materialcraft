# Integration tests and CI

The engine and UI integration tests share one `it` executable per crate. This
avoids compiling and linking the same crate dependencies into a separate
executable for every feature. Feature modules keep their own helpers and tests.
When adding a file under `tests/it/`, register it with `mod name;` in that
folder's `main.rs` so Cargo runs it.

Run a feature module with a test-name filter, for example:

```sh
cargo test -p materialcraft-engine --test it graph_edit::
```

For faster optimized local verification, run the same workspace tests and doctests
with the `verify` profile:

```sh
cargo test --workspace --profile verify
```

`verify` inherits the release profile's optimization level and runtime checks, but
uses 16 codegen units and `lto = false`. Cargo retains thin LTO within each crate
without repeating cross-crate LTO for every test executable. The existing test
selection and ignore attributes still apply. Keep the target directory between
runs so Cargo can reuse unchanged build artifacts.

To compile the normal application binaries alongside the test binaries before
running them:

```sh
cargo build --workspace --bins --tests --profile verify
cargo test --workspace --profile verify
```

This profile is for local verification. Use `--release` for release validation and
performance measurements; its compiler settings remain unchanged. The regular
debug test profile and CI test selection also remain unchanged.

The standalone engine `session` target and UI `snapshot` target remain
available for the commands in `AGENTS.md`. The UI `normal_maps` and `resize`
targets isolate render waits from unrelated tests sharing the Rayon pool.
Tests in the shared executable can run concurrently across modules. Keep
temporary paths unique and avoid changing process-wide state.

CI continues to use the shared gate workflow and `cargo xtask ci` on Ubuntu and
Windows, using the shared workflow's stable Rust default: formatting, layering,
Clippy, workspace tests (including doctests) and isolated per-package WebAssembly
checks. Layering runs before Clippy and tests to reject structural failures early.
The caller disables the shared workflow's optional tool installation because this
gate uses `cargo test` and does not use nextest.

## GPU CI plan

Use the shared gate on Ubuntu and Windows. On Ubuntu, restrict Vulkan to Mesa's Lavapipe driver.
On Windows, select DX12 and FXC. The offscreen harness prefers a software adapter when available.

Select existing MaterialCraft snapshots after confirming that the cases pass on the baseline
and exercise GPU presentation and readback. Require each named case to run so a stale test
filter fails the job. Timing claims about a physical adapter require measurements on that adapter.

## Targeted verification

Start at the public entry point that promises the behavior, then trace the full operation
through its producers and consumers. Include rejection, retry, undo and document replacement
when they affect the result. Check that a failed open, save, import or export leaves the
previous usable state intact. Reopen written packages through a fresh session and compare
resources, references and decoded outputs. For UI state, exercise both the relevant window
action and the command path when each supports the operation.

Record the checks and environments that ran and the coverage that remains. When a regression
test exercises several distinct paths, check each path against the baseline so an early failure
cannot conceal a later case that passes on both revisions.

### Optimization targets

Start with a retrospective inventory of the workspace. Use representative workflows to cover
CPU and GPU costs, caches, resource lifetimes, I/O, shared dependencies, responsiveness, startup,
and builds where applicable. Record each subsystem's disposition, matched measurements, output
checks, and replay commands. [MaterialCraft workloads](optimization-refactor.md) · [Evidence guide](optimization-playbook/evidence-package.md)

### CPU and GPU performance

Compare release builds on matched inputs, hardware, worker counts and cache states. Pair
elapsed time with work counts and output checks. For a graph edit, distinguish the time
until the app shows a useful update from completion of the full cook. Check that unrelated
navigations and edits reuse results and that relevant changes invalidate the right nodes.
For GPU work, include initialization, transfers, queue wait and readback, and confirm the
backend and executed route. [Measurement guide](optimization-playbook/measurement.md)

### Cache effectiveness and startup

Compare cold, warm, invalidated and capacity-limited cooks and previews. Distinguish the process's
node-output and resource caches from persistent Library previews. Try an irrelevant and a relevant
graph edit, revisit a graph after eviction, and restart with an isolated Library cache before trying
a compatible saved cache. Count work the cache actually avoids, measure retained bytes, and compare
outputs with a fresh computation. Time launch to the first usable frame and the first edit separately.
[MaterialCraft cache ownership](architecture.md) · [Cache measurement guide](optimization-playbook/caching.md)

### I/O and interactive completion

Use the same inputs and storage to time open, save and export through usable results. Verify the SBS
and adjacent resources or the `.mcraft` archive as reopened data. On web, exercise the actual
download and reopen path, including the SBS transport ZIP when it carries resources. Repeat while
a cook or preview is in flight and record the longest UI stall and time to publish the final output.
[Project file behavior](architecture.md#files) · [Web packaging](../packaging/web/README.md)

### Shared dependency boundaries

Trace parsing, decoding, image conversion and archive work into the pinned craft-libs APIs when
profiles make those stages material. Check for existing bounded or streaming paths. Record the
representative workload, supporting measurements and relevant compatibility or resource constraints
for each upstream candidate. [Upstream optimization guide](optimization-playbook/dependencies-and-upstream.md)

### Memory optimization and leak detection

Measure both peak live resources and what remains after cooks, renders and queued work
finish. Account for retained undo snapshots, caches, worker copies, displayed textures and
saved outputs at their actual owners. Exercise replacement, cancellation and retry with
distinguishable documents so stale results and accidental retention are observable. Check
unique backing allocations separately from process memory where possible.
[Memory and ownership guide](optimization-playbook/deep-memory.md)

### User data and state transitions

Pair a rejected edit or write with a successful case that proves the intended side effect is
observable. Check document selection, image results, undo and affected files after the rejection
and retry. Switch between two packages with overlapping node IDs while a cook is pending and check
that old work never overwrites the current result. When changing a view, exercise edits from another
entry point while the view is hidden and inspect the result when it returns.
[Package resource tests](../crates/engine/tests/package_resources.rs) · [Worker tests](../crates/ui-egui/src/cook.test.rs)
