# Lucid Kernel + Gumball

A from-scratch, dual-architecture (**x86_64** + **AArch64**) hybrid kernel in `no_std` Rust designed around **Execution Personalities** for native Lucid, Linux (ELF64 / `.so` / `.ko`), and Darwin/macOS/iOS (Mach-O 64-bit / `.dylib` / `.kext`) compatibility — powering **Gumball**, the hybrid Darwin + Linux PID 1 userland.

## Stack Architecture

| Layer | Name | Responsibilities |
|---|---|---|
| **Kernel (EL1 / Ring 0)** | **Lucid Kernel** | Dual-arch HAL, PMM/VMM, Mach IPC ports, Linux + Darwin syscall router, universal `.ko` + `.kext` module loader & KPI shims |
| **Userland / PID 1 (EL0 / Ring 3)** | **Gumball** (`gumballd`) | Hybrid `launchd` + `systemd` supervisor, Mach bootstrap port registry, `/dev` & `/proc`, `.dylib` & `.so` dynamic loader support |
| **Desktop / Mobile Shell** | **Lucid-OS** | Compositor, apps, and UI built on top of Gumball |

## Binary & Driver Compatibility

- **Kernel Drivers (`.ko` & `.kext`)**: Unified `kmod` loader + `KSYMTAB` binds Linux `.ko` (`ET_REL`) drivers to `kpi::linux` (`printk`, `kmalloc`, `kfree`) and macOS `.kext` (`MH_KEXT_BUNDLE` / `MH_OBJECT`) drivers to `kpi::darwin` (`_IOLog`, `_IOMalloc`, `_IOFree`, `_IOService_register`).
- **Userspace Binaries & Shared Libraries (`.so` & `.dylib`)**: Dual ELF64 (`PT_LOAD` / `PT_INTERP`) and Mach-O 64-bit (`LC_SEGMENT_64` / `LC_LOAD_DYLINKER`) loader with automatic `Personality` assignment.
- **Multi-ABI Syscalls**:
  - **Darwin**: `svc #0x80` (`x16` >= 0 BSD, < 0 Mach) on AArch64; `syscall` (`rax` class-tagged) on x86_64.
  - **Linux**: `svc #0` (`x8`) on AArch64; `syscall` (`rax`) on x86_64.

## Quick Start

```bash
rustup target add aarch64-unknown-none-softfloat x86_64-unknown-none
rustup component add llvm-tools-preview
cargo install cargo-binutils

# Build & boot AArch64 in QEMU (runs full kernel + Gumball PID 1 self-tests)
make run-aarch64

# Build x86_64 kernel ELF
make build-x86_64
```
