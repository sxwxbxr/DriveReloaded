//! „Dateien bei Bedarf“: Statt eine Server-Datei herunterzuladen, legt der
//! Client nur einen Platzhalter an; das Betriebssystem holt den Inhalt beim
//! ersten Öffnen über den Plattform-Client nach.

use std::io;
use std::path::Path;

use crate::remote::RemoteFile;

pub trait Placeholders: Send {
    /// Legt an `target` einen Platzhalter für `file` an. Eine vorhandene
    /// Datei dort ersetzt er; ihr Inhalt liegt dann nur noch auf dem Server.
    fn create(&self, target: &Path, file: &RemoteFile) -> io::Result<()>;
}
