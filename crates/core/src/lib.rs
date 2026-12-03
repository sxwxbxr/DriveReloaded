//! Fachlogik von DriveReloaded ohne HTTP: Ablage, Papierkorb, Versionen.
//! Server, MCP und Sync-Client bauen darauf auf; nichts hier kennt axum.

pub mod fs;
pub mod store;
