//! Plattformunabhängiger Sync-Kern von DriveReloaded.
//!
//! Der Kern gleicht einen lokalen Ordner mit dem Server ab. Er kennt weder
//! HTTP noch Tray oder Autostart: Der Server steckt hinter dem Trait
//! [`Remote`], die Plattform-Clients (Windows, macOS, später iPad) binden den
//! Kern nur ein.
//!
//! Ablauf eines Durchlaufs (siehe [`SyncEngine::sync`]):
//! 1. Neue Server-Änderungen aus dem Journal holen und mit dem Cursor in der
//!    Zustandsdatenbank vormerken ([`StateDb`]).
//! 2. Den lokalen Ordner scannen ([`scan`]).
//! 3. Pro Pfad lokal, Server und letzten gemeinsamen Stand vergleichen
//!    ([`plan::decide`]).
//! 4. Bei auffällig vielen Löschungen anhalten ([`guard`]).
//! 5. Aktionen einzeln ausführen; jede erfolgreiche Aktion wird sofort im
//!    Zustand festgehalten, damit ein Abbruch an der richtigen Stelle
//!    weitermacht.

pub mod conflict;
pub mod engine;
pub mod error;
pub mod guard;
pub mod hash;
pub mod ignore;
pub mod local_fs;
pub mod path;
pub mod placeholder;
pub mod plan;
pub mod remote;
pub mod scan;
pub mod state;
pub mod trash;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use engine::{SyncEngine, SyncOptions, SyncReport};
pub use error::{SyncError, SyncResult};
pub use hash::ContentHash;
pub use path::SyncPath;
pub use remote::{Remote, RemoteChange, RemoteChanges, RemoteError, RemoteFile, Revision};
pub use state::StateDb;
