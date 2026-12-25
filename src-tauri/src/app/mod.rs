//! Casos de uso: orquestan la infraestructura y aplican las reglas de negocio.

pub mod accounts;
pub mod action_log;
pub mod ai;
pub mod alerts;
pub mod app_config;
pub mod appearance;
#[rustfmt::skip] // formato a mano a propósito
pub mod applications;
pub mod apps_catalog;
pub mod backup;
pub mod catalog;
pub mod deb_updates;
pub mod detection;
pub mod dev_services;
pub mod disks;
pub mod health;
pub mod identity;
pub mod jobs;
pub mod maintenance;
pub mod migration;
pub mod modes;
pub mod packages;
pub mod profiles;
pub mod projects;
pub mod recommended;
pub mod rescue;
pub mod restore_points;
pub mod security;
pub mod settings;
pub mod space;
pub mod startup;
pub mod toolchains;
#[rustfmt::skip] // formato a mano a propósito
pub mod uninstall;
pub mod updates;
