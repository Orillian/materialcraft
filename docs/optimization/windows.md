# Windows material and editor replay

Windows 11 Home build 26300 ran the x86-64 MSVC release builds with Rust 1.100.0. The Xeon E5-2697 v4 guest exposed eight cores and sixteen logical processors with 32 GiB RAM. The active Windows power plan was Balanced. The physical adapter was an NVIDIA GeForce GTX 1080 with 8 GiB dedicated memory and driver 582.78. The system also listed a Virtual Display Driver. The native offscreen editor reported Vulkan on the GTX 1080 under default presentation settings.

The original CPU revision was `66d9cd293a48d1f2e02976df55de6033f8507298`. The published MaterialCraft revision was `0be0e93a1231d2e8a412cfda78495c79d3c7078f`. The corresponding published craft-libs draft was `7a3c7e5efbd698c90a26c8afe07d96c5b340d809`. The independent application build uses the merged craft-libs revision in Cargo.lock, `b8c299587211efa43d6dc7891924670b997d75ed`.

## Original and published CPU results

The replay used eight Rayon workers and the default branch scheduler. Each column started a fresh CLI process. File-system cache state was uncontrolled. The unchanged repeat followed both the first full cook and the nine-map export. Native compilation overlapped these baseline runs. The durations describe this machine under that load.

| Bricks 001, CPU only | Original | Published draft | Windows revision |
| --- | ---: | ---: | ---: |
| 1024² full graph | 80.797 s | 87.349 s | 82.378 s |
| 2048² full graph | 357.880 s | 187.330 s | 177.893 s |
| 2048² unchanged repeat | 411.443 s | 37.6 ms | 98.3 ms |
| Cached top-level nodes on repeat | 2 / 144 | 144 / 144 | 144 / 144 |
| Completed GPU operations on repeat | CPU implementation | 0 | 0 |

All nine Windows PNG16 exports at 2², 1024² and 2048² match between these revisions, including file bytes and dimensions. The original 4096² export stopped at node 18 when Clouds 2 exhausted its pixel budget. The published CPU build completed all nine 4096² outputs and peaked at 14,911,932 KiB working set in the export-only run. Its 4096² output supplies the Windows CPU reference at that resolution. All nine 1024² images agree with the recorded Linux reference. Base Color and Diffuse differed between the Windows and Linux 2048² CPU references. [36 Windows SHA-256 values](windows-bricks-png16.json)

The revised CPU build matched all 18 original 1024² and 2048² files. It peaked at 4,994,692 KiB working set versus 5,012,128 KiB for the published build. Both builds reused the same nodes on repeat. The longer revised repeat and the overlapping compilation make the single end-to-end samples unsuitable for attributing a CPU cook speedup.

## Native presentation and compute

| Published automatic editor | First resized frame | First newly computed detail | Exact Base Color | Full graph |
| --- | ---: | ---: | ---: | ---: |
| 1024² → 2048² | 680 ms | 97.763 s | 97.763 s | 122.488 s |
| 2048² → 1024² | 447 ms | 28.966 s | 28.966 s | 31.164 s |
| 2² → 4096² | 599 ms | 11.822 s | 465.371 s | 548.846 s |

The published editor presented through Vulkan on the NVIDIA adapter. On the published CLI an explicit `WGPU_BACKEND=dx12` still dispatched Blur through Vulkan. The revised ordinary automatic 2048² Blur used Vulkan by default and used DX12 when explicitly selected. Each executed 10 kernels, uploaded 64 MiB and read back 64 MiB. The DX12 sample reported 1,361.59 ms for first device setup, 13.30 ms in the device pass and 104.97 ms from submission to host. The default Vulkan sample reported 1,776.35 ms setup and 17.62 ms in the pass. These are separate cold processes under load. CPU-only and GPU-preferred with no admitted backend (`WGPU_BACKEND=gl`) both completed with zero GPU work. The system still had a physical Vulkan device during the exclusion test.

On both backends the 2K Directional Warp replay dispatched on all six uncached cooks and matched the frozen CPU height SHA-256 `e5cd2e8b239aec5d715e6e8c336927d01b3f748694da6a14b8798fb620f99e40`. The backend-exclusion replay produced the same file using CPU. The compute executor still opens its device on demand through the cook worker. Shared resident Normal measurements belong to the separate craft-libs example. [Shared Windows measurements](https://github.com/storytold/craft-libs/pull/7139)

In the mixed graph, automatic DX12 left the 512² cold workload on CPU and dispatched both Blur and Directional Blur at 2048². GPU-preferred dispatched both at both sizes. CPU-only, automatic, GPU-preferred and the backend-exclusion route reproduced the Windows height and normal images across cold, repeat, edit and undo.

A connected Switch makes the distinction between an available backend and an eligible graph visible. Extracting the Warp and Switch through `graph.createFromSelection` authored three color input bridges. That graph completed on CPU under GPU preference. With explicit grayscale input bridges the instance submitted both Directional Warp and Switch on the physical GPU under normal routing. The rendered height hash was `a01f6ba370a8288587d39665e735f31a4e07bb077a8f766c581daab8184fd090` on CPU, Vulkan, DX12 and fallback. [Connected Switch replay](switch_replay.py)

## Cache and resource lifetime

The library reload path preserves an immutable package only after checking the SBS contents and each sidecar read by the parser. The revised thumbnail lookup follows those shared packages through instance dependencies. When a reachable package changes, it compares each requested graph's preview content, including resource bytes. A Windows disk cache reader now requests the right to update the tile's timestamp when the tile is old. A read-only handle returned Windows error 5. With another reader denying data writes, a read/write handle returned error 32 and the attribute-access handle succeeded.

The published 512² automatic lifetime replay ran 48 edits, 48 undos, 48 redos, close and reopen. Height changed on edit and restored exactly on undo. Normal stayed byte-identical. Before close, private memory was 306,868 KiB and working set was 313,272 KiB. After close, these were 177,464 KiB and 184,132 KiB. The peak working set was 320,452 KiB. GPU-preferred routed through Vulkan. Across the 48 edits WDDM reported 204,820 KiB dedicated and 79,148 KiB shared. After close the process retained 1,092 KiB dedicated and 7,184 KiB shared. These are per-process driver allocations, sampled at checkpoints. Windows did not supply Linux `/proc` or `wait4` counters.

## Reproduction in PowerShell

Run from the revised source tree. Use separate build directories for each revision and freeze their executables before replay. The replay's named builds are `original`, `release` and `candidate`. For the first two builds, set `$original` and `$published` to checkouts of the commits above. `$evidence` is an empty output directory.

```powershell
$env:RAYON_NUM_THREADS = '8'
$env:MATERIALCRAFT_SBS_DIR = (Resolve-Path assets/sbs).Path
$env:MATERIALCRAFT_COMPUTE_TIMESTAMPS = '1'
$env:PYTHONUTF8 = '1'
$root = (Resolve-Path .).Path
$builds = Join-Path $root 'target/optimization/reproduction'
cargo build --manifest-path "$original/Cargo.toml" --locked --release -p materialcraft-cli --target-dir "$builds/base-build"
cargo build --manifest-path "$published/Cargo.toml" --locked --release -p materialcraft-cli --target-dir "$published/target"
New-Item -ItemType Directory -Force "$root/target/release" | Out-Null
Copy-Item "$published/target/release/materialcraft-cli.exe" "$root/target/release/materialcraft-cli.exe"
cargo build --locked --release -p materialcraft-cli --target-dir "$builds/candidate-build"
$env:MATERIALCRAFT_COMPUTE = 'cpu'
python docs/optimization/brick_resize.py original "$evidence/original-up" --sizes 1024 2048 --export
python docs/optimization/brick_resize.py release "$evidence/published-up" --sizes 1024 2048 --reference "$evidence/original-up"
python docs/optimization/brick_resize.py candidate "$evidence/revised-up" --sizes 1024 2048 --reference "$evidence/original-up"
python docs/optimization/brick_resize.py release "$evidence/published-4k" --sizes 2 4096 --maps-only
python docs/optimization/brick_resize.py candidate "$evidence/revised-4k" --sizes 2 4096 --maps-only --reference "$evidence/published-4k"
```

The ignored editor replay opens the bundled material, selects Base Color, sends the normal Parent Size and edit-finish commands, and advances native offscreen editor frames. It reads the accessibility tree for the resized picture, newly computed draft and exact output, and waits independently for the full cook. A resize can reach exact detail without an intermediate draft. The timings include editor work up to each observed frame. Physical display latency is unavailable in this harness.

```powershell
$env:MATERIALCRAFT_COMPUTE = 'auto'
foreach ($direction in 'up', 'down', '4k') {
    $env:MC_BRICKS_RESIZE = $direction
    cargo test --locked --release -p materialcraft-ui-egui --test snapshot brick_resize::editor_resize_delivery -- --exact --ignored --nocapture --test-threads=1
}
cargo test --locked --release -p materialcraft-engine --lib validate_displayed_tiles_after_an_unrelated_library_edit -- --ignored --nocapture
cargo test --locked --release -p materialcraft-ui-egui --lib preview_disk_cache -- --include-ignored --nocapture --test-threads=1
```

```powershell
$env:MATERIALCRAFT_COMPUTE = 'cpu'
python docs/optimization/warp_replay.py candidate "$evidence/warp-cpu" --expect cpu
python docs/optimization/switch_replay.py candidate "$evidence/warp-cpu/warp.mcraft" "$evidence/switch-cpu" --expect cpu
$env:MATERIALCRAFT_COMPUTE = 'auto'
foreach ($backend in 'dx12', 'vulkan') {
    $env:WGPU_BACKEND = $backend
    python docs/optimization/warp_replay.py candidate "$evidence/warp-$backend" --expect gpu
    python docs/optimization/switch_replay.py candidate "$evidence/warp-cpu/warp.mcraft" "$evidence/switch-$backend" --expect gpu --reference "$evidence/switch-cpu/results.json"
}
$env:WGPU_BACKEND = 'gl'
$env:MATERIALCRAFT_COMPUTE = 'gpu'
python docs/optimization/switch_replay.py candidate "$evidence/warp-cpu/warp.mcraft" "$evidence/switch-fallback" --expect cpu --reference "$evidence/switch-cpu/results.json"
```
