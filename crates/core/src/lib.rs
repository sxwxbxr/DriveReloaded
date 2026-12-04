//! Fachlogik von DriveReloaded ohne HTTP: Ablage, Papierkorb, Versionen, Konten.
//! Server, MCP und Sync-Client bauen darauf auf; nichts hier kennt axum.

pub mod accounts;
pub mod activity;
pub mod favorites;
pub mod fs;
pub mod photo;
pub mod store;
pub mod text;
pub mod vault;
