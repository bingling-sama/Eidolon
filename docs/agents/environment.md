# Test environment

## GPU access is unavailable in sandboxed agent sessions

The agent execution sandbox runs as an isolated container (`systemd-detect-virt` → `container-other`)
whose `/dev` exposes only basic nodes. `/dev/dri` and `/dev/nvidia*` are not mounted and
`DISPLAY`/`WAYLAND_DISPLAY` are unset, so anything that creates a wgpu device fails with:

```
Gpu("failed to request GPU device: Parent device is lost")
```

Affected: every test or benchmark that constructs a `Renderer` — e.g.
`crates/core/tests/integration.rs`, `examples/server` HTTP tests that render scenes, and
`cargo bench -p eidolon-core` (all groups except the headless `gif_quantize_benchmark` target).
CPU-only checks (`dprint check`, `cargo clippy`, `cargo test -p eidolon-core --lib`) run fine in-sandbox.

## Run GPU-dependent tests and benches on the host

Escalate to the host environment before running them: run the commands in a host terminal
outside the sandbox, or disable the sandbox (Settings → 安全中心) and retry. The host has a
working NVIDIA driver (open kernel module 620.85.02, `dkms status` reports `installed`), so
GPU paths work there.

## CPU software fallback (optional)

If the sandbox must stay on, install Mesa software rendering on the host (Arch):

```bash
sudo pacman -S mesa vulkan-swrast
```

The sandbox shares the host `/usr`, so the lavapipe Vulkan ICD (`lvp_icd.x86_64.json`) becomes
visible in-sandbox and lavapipe needs no device nodes. Force the Vulkan loader onto lavapipe
explicitly (the NVIDIA ICD is also visible, and adapter order is unspecified):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json cargo test -p eidolon-core
```

For the GL path add `MESA_LOADER_DRIVER_OVERRIDE=llvmpipe`, as CI does.
