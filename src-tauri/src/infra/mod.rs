//! Adaptadores hacia el sistema operativo: systemd (D-Bus), Docker (API),
//! `/proc` y `sysinfo`. Ninguno lanza procesos ni usa una shell.

pub mod disks;
pub mod docker;
pub mod gpu;
pub mod history;
pub mod journal;
pub mod keyring;
pub mod portal;
pub mod privileged;
pub mod procfs;
pub mod sysmon;
pub mod systemd;
pub mod webview;
