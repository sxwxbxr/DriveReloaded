//! Was das Tray-Symbol zeigt: Statuszeile, Plakette und letzte Änderungen.
//! Ohne Abhängigkeit von der Oberfläche, damit es überall testbar ist.

use std::collections::VecDeque;
use std::time::Duration;

use drivereloaded_sync_agent::Status;
use drivereloaded_sync_core::SyncReport;

pub fn status_line(status: &Status) -> String {
    match status {
        Status::Syncing => "Wird abgeglichen …".into(),
        Status::UpToDate(_) => "Auf dem neuesten Stand".into(),
        Status::Incomplete(report) if report.storage_full => {
            "Speicher auf dem Server voll, Hochladen pausiert".into()
        }
        Status::Incomplete(report) if report.failed.is_empty() && report.too_large.is_empty() => {
            format!(
                "{} nicht abgelegt, Name gibt es schon in anderer Gross-/Kleinschreibung",
                files(report.case_conflicts.len())
            )
        }
        Status::Incomplete(report) if report.failed.is_empty() => {
            format!("{} zu gross für den Server", files(report.too_large.len()))
        }
        Status::Incomplete(report) => format!(
            "{} nicht abgeglichen, neuer Versuch folgt",
            files(report.failed.len())
        ),
        Status::Paused => "Pausiert".into(),
        Status::Offline { retry_in } => format!(
            "Server nicht erreichbar, neuer Versuch in {}",
            duration(*retry_in)
        ),
        Status::Unauthorized => {
            "Geräte-Token ungültig, bitte in den Einstellungen neu eintragen".into()
        }
        Status::NeedsConfirmation(mass) => format!(
            "{} Löschungen zurückgehalten (von {} Dateien)",
            mass.deletions, mass.known_files
        ),
        Status::Failed(error) => format!("Fehler: {error}"),
    }
}

fn files(count: usize) -> String {
    match count {
        1 => "1 Datei".into(),
        n => format!("{n} Dateien"),
    }
}

fn duration(d: Duration) -> String {
    match d.as_secs() {
        s if s < 60 => format!("{s} s"),
        s => format!("{} min", s.div_ceil(60)),
    }
}

/// Kleiner Punkt unten rechts am sonst einfarbigen Symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    None,
    Busy,
    Paused,
    Warning,
    Error,
}

impl Badge {
    pub fn of(status: &Status) -> Self {
        match status {
            Status::UpToDate(_) => Self::None,
            Status::Syncing => Self::Busy,
            Status::Paused => Self::Paused,
            Status::Incomplete(_) | Status::Offline { .. } => Self::Warning,
            Status::NeedsConfirmation(_) | Status::Unauthorized | Status::Failed(_) => Self::Error,
        }
    }

    fn color(self) -> Option<[u8; 3]> {
        match self {
            Self::None => None,
            Self::Busy => Some([0x0f, 0x76, 0x6e]), // Petrol, der Akzent
            Self::Paused => Some([0x78, 0x71, 0x6c]), // warmes Grau
            Self::Warning => Some([0xd9, 0x77, 0x06]),
            Self::Error => Some([0xdc, 0x26, 0x26]),
        }
    }
}

pub const ICON_SIZE: u32 = 32;
// shortcut: ein helles Grau für helle und dunkle Taskleisten; bei Bedarf je Systemfarbe umschalten.
const GLYPH: [u8; 3] = [0xd6, 0xd3, 0xd1];

/// RGBA-Pixel des Symbols: ein Ring (der Ablageort) und die Plakette.
pub fn icon_rgba(badge: Badge) -> Vec<u8> {
    let size = ICON_SIZE as f32;
    let center = size / 2.0;
    let (badge_center, badge_radius) = (size - 7.0, 6.0);
    let mut pixels = Vec::with_capacity((ICON_SIZE * ICON_SIZE * 4) as usize);
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ring = (px - center).hypot(py - center);
            let to_badge = (px - badge_center).hypot(py - badge_center);
            let pixel = match badge.color() {
                Some(color) if to_badge <= badge_radius => [color[0], color[1], color[2], 255],
                // Lücke um die Plakette, damit sie sich vom Ring abhebt.
                Some(_) if to_badge <= badge_radius + 2.0 => [0; 4],
                _ if (10.0..=14.0).contains(&ring) => [GLYPH[0], GLYPH[1], GLYPH[2], 255],
                _ => [0; 4],
            };
            pixels.extend_from_slice(&pixel);
        }
    }
    pixels
}

/// Die jüngsten Änderungen, neueste zuerst.
#[derive(Default)]
pub struct RecentChanges(VecDeque<String>);

const RECENT_LIMIT: usize = 5;

impl RecentChanges {
    pub fn record(&mut self, report: &SyncReport) {
        let labelled = [
            ("Hochgeladen", &report.uploaded),
            ("Heruntergeladen", &report.downloaded),
            ("Hier gelöscht", &report.deleted_local),
            ("Auf dem Server gelöscht", &report.deleted_remote),
            ("Umbenannt", &report.moved),
            ("Konfliktkopie", &report.conflict_copies),
        ];
        for (label, paths) in labelled {
            for path in paths {
                self.0.push_front(format!("{label}: {path}"));
            }
        }
        self.0.truncate(RECENT_LIMIT);
    }

    pub fn entries(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drivereloaded_sync_core::SyncPath;
    use drivereloaded_sync_core::guard::MassDeletion;

    fn path(p: &str) -> SyncPath {
        SyncPath::new(p).unwrap()
    }

    #[test]
    fn describes_each_status() {
        let mut report = SyncReport::default();
        report.failed.push((path("a"), "x".into()));
        assert_eq!(
            status_line(&Status::Incomplete(report)),
            "1 Datei nicht abgeglichen, neuer Versuch folgt"
        );
        let too_large = SyncReport {
            too_large: vec![path("a"), path("b")],
            ..SyncReport::default()
        };
        assert_eq!(
            status_line(&Status::Incomplete(too_large)),
            "2 Dateien zu gross für den Server"
        );
        let case = SyncReport {
            case_conflicts: vec![path("a")],
            ..SyncReport::default()
        };
        assert_eq!(
            status_line(&Status::Incomplete(case)),
            "1 Datei nicht abgelegt, Name gibt es schon in anderer Gross-/Kleinschreibung"
        );
        let full = SyncReport {
            storage_full: true,
            ..SyncReport::default()
        };
        assert_eq!(
            status_line(&Status::Incomplete(full)),
            "Speicher auf dem Server voll, Hochladen pausiert"
        );
        let offline = |secs| Status::Offline {
            retry_in: Duration::from_secs(secs),
        };
        assert!(status_line(&offline(5)).ends_with("in 5 s"));
        assert!(status_line(&offline(61)).ends_with("in 2 min"));
        let mass = MassDeletion {
            deletions: 30,
            known_files: 40,
        };
        assert_eq!(
            status_line(&Status::NeedsConfirmation(mass)),
            "30 Löschungen zurückgehalten (von 40 Dateien)"
        );
    }

    fn pixel(rgba: &[u8], x: u32, y: u32) -> &[u8] {
        let at = ((y * ICON_SIZE + x) * 4) as usize;
        &rgba[at..at + 4]
    }

    #[test]
    fn badge_only_when_something_to_report() {
        let plain = icon_rgba(Badge::of(&Status::UpToDate(SyncReport::default())));
        assert_eq!(plain.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        // Ohne Plakette liegt dort nur der Ring.
        assert_eq!(pixel(&plain, 25, 25), [GLYPH[0], GLYPH[1], GLYPH[2], 255]);
        assert_eq!(pixel(&plain, 16, 4)[3], 255, "Ring sichtbar");

        let error = icon_rgba(Badge::of(&Status::Failed("x".into())));
        assert_eq!(pixel(&error, 25, 25), [0xdc, 0x26, 0x26, 255]);
    }

    #[test]
    fn keeps_newest_changes_first_and_bounded() {
        let mut recent = RecentChanges::default();
        recent.record(&SyncReport {
            uploaded: (0..4).map(|i| path(&format!("alt{i}"))).collect(),
            ..SyncReport::default()
        });
        recent.record(&SyncReport {
            downloaded: vec![path("neu/a.txt"), path("neu/b.txt")],
            ..SyncReport::default()
        });

        let entries: Vec<_> = recent.entries().collect();
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0], "Heruntergeladen: neu/b.txt");
        assert_eq!(entries[1], "Heruntergeladen: neu/a.txt");
        assert_eq!(entries[4], "Hochgeladen: alt1");
    }
}
