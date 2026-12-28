# Lucid Kernel

A from-scratch, dual-architecture (**x86_64** + **AArch64**) hybrid kernel in `no_std` Rust designed around **Execution Personalities** for native Lucid, Linux (ELF64), and Darwin/macOS/iOS (Mach-O 64-bit) syscall compatibility.

## Architecture Overview

- **Dual-Arch HAL (`src/arch/`)**: Clean separation between architecture-specific hardware layers (`x86_64` COM1/Limine higher-half & `aarch64` Linux `Image` header / PL011 / SDM660 `lavender` path) and core kernel logic.
- **Multi-ABI Syscall Router (`src/abi/`)**: Normalizes hardware traps into a shared `SyscallFrame` and dispatches by process `Personality`:
  - **Linux**: `syscall` (`rax`) on x86_64, `svc #0` (`x8`) on AArch64
  - **Darwin (macOS / iOS)**: `syscall` (`rax` class-tagged BSD/Mach) on x86_64, `svc #0x80` (`x16` >= 0 BSD, < 0 Mach) on AArch64
  - **Lucid Native**: Capability & port-based IPC core

## Quick Start

Install the bare-metal Rust targets and `llvm-tools`:

```bash
rustup target add aarch64-unknown-none-softfloat x86_64-unknown-none
rustup component add llvm-tools-preview
cargo install cargo-binutils
```

### Build & Boot AArch64 in QEMU

```bash
make run-aarch64
```

### Build x86_64 Kernel ELF

```bash
make build-x86_64
```

## Roadmap

- [x] **Milestone 1**: Dual-arch `no_std` Rust scaffold, ARM64 Linux `Image` boot stub, EL2->EL1 drop, PL011/COM1 serial output, multi-ABI dispatcher skeleton, CI builds
- [ ] **Milestone 2**: Limine UEFI ISO pipeline (x86_64) + `lavender` SimpleFB console (AArch64)
- [ ] **Milestone 3**: Exception/IDT/VBAR vectors, PMM, 4-level/L0-L3 MMU, preemptive scheduler
- [ ] **Milestone 4**: ELF64 loader + Linux personality (static `musl` BusyBox shell)
- [ ] **Milestone 5**: Mach-O 64-bit loader + Darwin BSD/Mach trap personality + `commpage`
