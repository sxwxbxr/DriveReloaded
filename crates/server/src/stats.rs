//! Anfragen und Fehler je Bereich für /admin/errors, in Stunden-Töpfen der letzten 7 Tage.
//! Als Fehler zählt, was am Server scheitert (5xx); falsche Eingaben der Clients (4xx) sind keine Fehlerquote.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use serde::Serialize;

use drivereloaded_core::accounts::{Auth, Via};

use crate::Shared;

const KEEP_HOURS: i64 = 7 * 24;
const RECENT_MAX: usize = 50;

#[derive(Default)]
// shortcut: nur im Speicher, ein Neustart beginnt bei null; in die Datenbank, sobald der Verlauf über Neustarts zählen soll
pub struct Stats(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    /// (Stunde seit 1970, Bereich) → (Anfragen, Fehler)
    hours: HashMap<(i64, &'static str), (u64, u64)>,
    recent: VecDeque<Recent>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Recent {
    pub at: i64,
    pub area: &'static str,
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Area {
    pub area: &'static str,
    pub requests: u64,
    pub errors: u64,
}

fn area(method: &Method, path: &str, auth: Option<&Auth>) -> &'static str {
    match (method, path) {
        (&Method::PUT, "/api/files") => "upload",
        (&Method::GET, "/api/files/content") => "download",
        _ => match auth.map(|a| &a.via) {
            Some(Via::Token { kind, .. }) if kind == "mcp" => "mcp",
            Some(Via::Token { .. }) => "sync",
            _ => "web",
        },
    }
}

impl Stats {
    fn record(&self, now: i64, area: &'static str, failed: Option<String>) {
        let Ok(mut s) = self.0.lock() else { return };
        let hour = now / 3600;
        s.hours.retain(|(h, _), _| hour - h < KEEP_HOURS);
        let e = s.hours.entry((hour, area)).or_default();
        e.0 += 1;
        if let Some(message) = failed {
            e.1 += 1;
            if s.recent.len() == RECENT_MAX {
                s.recent.pop_back();
            }
            s.recent.push_front(Recent {
                at: now,
                area,
                code: "internal",
                message,
            });
        }
    }

    /// Summen je Bereich der letzten `hours` Stunden und die letzten Fehler darin, neueste zuerst.
    pub fn report(&self, now: i64, hours: i64) -> (Vec<Area>, Vec<Recent>) {
        let Ok(s) = self.0.lock() else {
            return (Vec::new(), Vec::new());
        };
        let from = now / 3600 - hours + 1;
        let mut sums: HashMap<&'static str, (u64, u64)> = HashMap::new();
        for ((h, area), (req, err)) in &s.hours {
            if *h >= from {
                let e = sums.entry(area).or_default();
                e.0 += req;
                e.1 += err;
            }
        }
        let mut areas: Vec<Area> = sums
            .into_iter()
            .map(|(area, (requests, errors))| Area {
                area,
                requests,
                errors,
            })
            .collect();
        areas.sort_by_key(|a| a.area);
        let recent = s
            .recent
            .iter()
            .filter(|r| r.at >= from * 3600)
            .cloned()
            .collect();
        (areas, recent)
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub async fn record(State(s): Shared, req: Request, next: Next) -> Response {
    let area = area(
        req.method(),
        req.uri().path(),
        req.extensions().get::<Auth>(),
    );
    // Nur Methode und Pfad, nie die Query: dort stehen Dateinamen.
    let what = format!("{} {}", req.method(), req.uri().path());
    let res = next.run(req).await;
    let failed = res
        .status()
        .is_server_error()
        .then(|| format!("{what} → {}", res.status().as_u16()));
    s.stats.record(now(), area, failed);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_by_area_and_window_and_forgets_after_a_week() {
        let s = Stats::default();
        let day = 24 * 3600;
        let now = 1000 * day;
        s.record(now - 3 * day, "sync", Some("PUT /api/files → 500".into()));
        s.record(now - 60, "web", None);
        s.record(now, "web", Some("GET /api/files → 500".into()));

        let (areas, recent) = s.report(now, 24);
        assert_eq!(
            areas,
            vec![Area {
                area: "web",
                requests: 2,
                errors: 1
            }]
        );
        assert_eq!(recent.len(), 1);
        let (areas, recent) = s.report(now, 7 * 24);
        assert_eq!(areas.len(), 2);
        assert_eq!(recent[0].message, "GET /api/files → 500", "neueste zuerst");

        s.record(now + 8 * day, "web", None);
        assert_eq!(
            s.report(now + 8 * day, 7 * 24).0,
            vec![Area {
                area: "web",
                requests: 1,
                errors: 0
            }]
        );
    }

    #[test]
    fn area_follows_route_then_credential() {
        assert_eq!(area(&Method::PUT, "/api/files", None), "upload");
        assert_eq!(area(&Method::GET, "/api/files/content", None), "download");
        assert_eq!(area(&Method::GET, "/api/files", None), "web");
    }
}
