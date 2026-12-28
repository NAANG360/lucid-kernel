//! # Kernel Programming Interfaces (`kpi`)
//!
//! Exports the native Lucid KPI (`lucid`) for `.lkx` modules, plus optional
//! compatibility shims (`linux` for `.ko`, `darwin` for `.kext`).

pub mod darwin;
pub mod linux;
pub mod lucid;
