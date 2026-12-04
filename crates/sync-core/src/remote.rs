//! Schnittstelle zum Server. Der Kern kennt nur diesen Trait; die
//! HTTP-Umsetzung gegen die Server-API kommt in einem eigenen Modul.

use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;

use crate::hash::ContentHash;
use crate::path::SyncPath;

/// Versionskennung einer Datei auf dem Server, für den Kern undurchsichtig.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Revision(pub String);

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFile {
    pub path: SyncPath,
    pub rev: Revision,
    pub size: u64,
    /// `None`, solange der Server die Datei noch nicht gehasht hat (z. B.
    /// per Samba gekommen). Dann entscheidet die Revision bzw. der Download.
    pub hash: Option<ContentHash>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteChange {
    Upsert(RemoteFile),
    /// Ordner angelegt oder (beim Umbenennen) unter neuem Pfad.
    Folder(SyncPath),
    /// Datei oder Ordner gelöscht; ein Ordner nimmt alles darunter mit.
    Delete(SyncPath),
}

impl RemoteChange {
    pub fn path(&self) -> &SyncPath {
        match self {
            Self::Upsert(file) => &file.path,
            Self::Folder(path) | Self::Delete(path) => path,
        }
    }
}

/// Antwort auf eine Journal-Abfrage.
#[derive(Clone, Debug, Default)]
pub struct RemoteChanges {
    /// Cursor für die nächste Abfrage.
    pub cursor: u64,
    /// Änderungen in Journal-Reihenfolge.
    pub changes: Vec<RemoteChange>,
    /// `true`, wenn `changes` der vollständige Serverstand ist. Was darin
    /// fehlt, gibt es auf dem Server nicht mehr.
    pub is_full_listing: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    /// Die erwartete Revision stimmt nicht mehr (HTTP 412) oder die Datei
    /// existiert schon. Der nächste Durchlauf holt den neuen Stand.
    #[error("Datei wurde auf dem Server inzwischen geändert")]
    Conflict,
    #[error("Datei gibt es auf dem Server nicht")]
    NotFound,
    /// Der Cursor ist älter als das aufbewahrte Journal (HTTP 410).
    #[error("Journal-Cursor ist abgelaufen")]
    CursorExpired,
    /// Netz weg, Server nicht erreichbar oder überlastet. Später erneut versuchen.
    #[error("Server nicht erreichbar: {0}")]
    Unavailable(String),
    /// Das Geräte-Token fehlt, ist ungültig oder widerrufen (HTTP 401).
    #[error("Geräte-Token ungültig oder widerrufen")]
    Unauthorized,
    /// Die Datei überschreitet die Upload-Grenze des Servers (HTTP 413).
    #[error("Datei zu gross für den Server")]
    TooLarge,
    /// Platte voll oder Kontingent erreicht (HTTP 507).
    #[error("Speicher auf dem Server voll")]
    StorageFull,
    /// Der Server lehnt die Anfrage ab (Fehlercode aus dem API-Vertrag, z. B.
    /// `forbidden`). Erneutes Versuchen hilft erst nach einer Änderung.
    #[error("Server lehnt ab: {0}")]
    Rejected(String),
}

pub trait Remote {
    /// Änderungen seit `cursor`; `None` liefert den vollständigen Stand.
    fn changes_since(&self, cursor: Option<u64>) -> Result<RemoteChanges, RemoteError>;

    /// Schreibt den aktuellen Inhalt nach `out` und gibt dessen Stand zurück.
    fn download(&self, path: &SyncPath, out: &mut dyn Write) -> Result<RemoteFile, RemoteError>;

    /// Lädt `content` hoch. Mit `expected` nur, wenn der Server noch diese
    /// Revision hat; ohne nur, wenn die Datei dort noch nicht existiert.
    /// `size` ist die Grösse aus dem Scan; grosse Dateien gehen damit in
    /// Stücken hoch. Weicht der Inhalt davon ab, darf der Upload scheitern.
    fn upload(
        &self,
        path: &SyncPath,
        content: &mut dyn Read,
        size: u64,
        expected: Option<&Revision>,
    ) -> Result<RemoteFile, RemoteError>;

    /// Verschiebt die Datei in den Papierkorb des Servers, falls sie noch `expected` hat.
    fn delete(&self, path: &SyncPath, expected: &Revision) -> Result<(), RemoteError>;

    /// Benennt um, falls `from` noch `expected` hat und `to` frei ist.
    /// id, Revision und Versionen bleiben erhalten.
    fn move_file(
        &self,
        from: &SyncPath,
        to: &SyncPath,
        expected: &Revision,
    ) -> Result<RemoteFile, RemoteError>;

    /// Legt einen Ordner an; den Elternordner gibt es schon. Ist er schon da: `Conflict`.
    fn create_folder(&self, path: &SyncPath) -> Result<(), RemoteError>;

    /// Verschiebt einen Ordner samt Inhalt in den Papierkorb des Servers.
    fn delete_folder(&self, path: &SyncPath) -> Result<(), RemoteError>;
}

impl<R: Remote + ?Sized> Remote for Arc<R> {
    fn changes_since(&self, cursor: Option<u64>) -> Result<RemoteChanges, RemoteError> {
        (**self).changes_since(cursor)
    }

    fn download(&self, path: &SyncPath, out: &mut dyn Write) -> Result<RemoteFile, RemoteError> {
        (**self).download(path, out)
    }

    fn upload(
        &self,
        path: &SyncPath,
        content: &mut dyn Read,
        size: u64,
        expected: Option<&Revision>,
    ) -> Result<RemoteFile, RemoteError> {
        (**self).upload(path, content, size, expected)
    }

    fn delete(&self, path: &SyncPath, expected: &Revision) -> Result<(), RemoteError> {
        (**self).delete(path, expected)
    }

    fn move_file(
        &self,
        from: &SyncPath,
        to: &SyncPath,
        expected: &Revision,
    ) -> Result<RemoteFile, RemoteError> {
        (**self).move_file(from, to, expected)
    }

    fn create_folder(&self, path: &SyncPath) -> Result<(), RemoteError> {
        (**self).create_folder(path)
    }

    fn delete_folder(&self, path: &SyncPath) -> Result<(), RemoteError> {
        (**self).delete_folder(path)
    }
}
