//! MCP-Server für DriveReloaded: KI-Clients (Claude, Gemini, …) lesen, durchsuchen
//! und verwalten darüber die Dateien eines Nutzers.
//!
//! Schichten, von aussen nach innen:
//! - [`tools`]: die MCP-Werkzeuge
//! - [`policy`]: Pfadprüfung, Tresor-Sperre, Lese-/Schreibrecht
//! - [`text`]: Textauszug aus Dateiinhalt
//! - [`api`]: Zugriff auf die REST-API des Servers

pub mod api;
pub mod config;
pub mod policy;
pub mod text;
pub mod tools;

#[cfg(test)]
mod testing;
