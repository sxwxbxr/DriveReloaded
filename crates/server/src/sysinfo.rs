//! Zustand von Pi und Platte für /admin/status. Liest /proc, /sys und Werkzeuge des Systems;
//! was fehlt (anderes System, Werkzeug nicht da), wird `None` statt eines erfundenen Werts.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

/// Belegte und gesamte Bytes des Dateisystems unter `dir` (über `df`, kein unsafe nötig).
pub fn disk_usage(dir: &Path) -> Option<(u64, u64)> {
    let out = Command::new("df")
        .args(["-B1", "--output=size,used"])
        .arg(dir)
        .output()
        .ok()?;
    parse_df(&String::from_utf8_lossy(&out.stdout))
}

/// Für den Dienstnutzer freie Bytes unter `dir` (ohne die root vorbehaltenen Blöcke).
pub fn disk_avail(dir: &Path) -> Option<u64> {
    let out = Command::new("df")
        .args(["-B1", "--output=avail"])
        .arg(dir)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .nth(1)?
        .trim()
        .parse()
        .ok()
}

fn parse_df(s: &str) -> Option<(u64, u64)> {
    let mut nums = s.lines().nth(1)?.split_whitespace().map(str::parse::<u64>);
    Some((nums.next()?.ok()?, nums.next()?.ok()?))
}

/// (benutzt, gesamt) in Bytes aus /proc/meminfo.
fn parse_meminfo(s: &str) -> Option<(u64, u64)> {
    let kb = |key: &str| {
        s.lines()
            .find(|l| l.starts_with(key))?
            .split_whitespace()
            .nth(1)?
            .parse::<u64>()
            .ok()
    };
    let total = kb("MemTotal:")?;
    let available = kb("MemAvailable:")?;
    Some(((total - available.min(total)) * 1024, total * 1024))
}

/// (beschäftigt, gesamt) Ticks aus der ersten Zeile von /proc/stat.
fn parse_cpu_ticks(s: &str) -> Option<(u64, u64)> {
    let ticks: Vec<u64> = s
        .lines()
        .next()?
        .strip_prefix("cpu ")?
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    let idle = ticks.get(3)? + ticks.get(4).unwrap_or(&0);
    let total: u64 = ticks.iter().sum();
    Some((total - idle, total))
}

async fn cpu_percent() -> Option<f64> {
    let read = || {
        std::fs::read_to_string("/proc/stat")
            .ok()
            .as_deref()
            .and_then(parse_cpu_ticks)
    };
    let (busy1, total1) = read()?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let (busy2, total2) = read()?;
    let total = total2.checked_sub(total1).filter(|t| *t > 0)?;
    Some(100.0 * busy2.saturating_sub(busy1) as f64 / total as f64)
}

/// Pi-Firmware: Bit 16 = Unterspannung seit dem Start.
fn parse_throttled(s: &str) -> Option<bool> {
    let v = u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()?;
    Some(v & (1 << 16) != 0)
}

pub async fn system() -> Value {
    let (ram_used, ram_total) = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .as_deref()
        .and_then(parse_meminfo)
        .unwrap_or((0, 0));
    let temperature_c = std::fs::read_to_string("/sys/class/thermal/thermal_zone0/temp")
        .ok()
        .and_then(|t| t.trim().parse::<f64>().ok())
        .map(|milli| milli / 1000.0);
    let undervoltage =
        std::fs::read_to_string("/sys/devices/platform/soc/soc:firmware/get_throttled")
            .ok()
            .as_deref()
            .and_then(parse_throttled)
            .unwrap_or(false);
    json!({
        "cpu_percent": cpu_percent().await.unwrap_or(0.0),
        "ram_used_bytes": ram_used,
        "ram_total_bytes": ram_total,
        "temperature_c": temperature_c,
        "undervoltage": undervoltage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_and_tool_output() {
        let df = "     1B-blocks         Used\n10000000000000 5400000000000\n";
        assert_eq!(parse_df(df), Some((10_000_000_000_000, 5_400_000_000_000)));
        assert_eq!(parse_df("kaputt"), None);

        let mem = "MemTotal:        8000000 kB\nMemFree:  100 kB\nMemAvailable:    6000000 kB\n";
        assert_eq!(
            parse_meminfo(mem),
            Some((2_000_000 * 1024, 8_000_000 * 1024))
        );

        let stat = "cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3\n";
        assert_eq!(parse_cpu_ticks(stat), Some((200, 1000)));

        assert_eq!(parse_throttled("throttled=0x50005"), None);
        assert_eq!(parse_throttled("0x50005\n"), Some(true));
        assert_eq!(parse_throttled("0x0"), Some(false));
    }
}

/// SMART-Werte aus der Datei `DR_SMART_JSON`, die ein root-Timer mit `smartctl -H -A -j` schreibt
/// (der Dienst selbst darf die Platte nicht roh lesen). Ohne `DR_SMART_JSON` ist SMART nicht
/// eingerichtet: `smart_ok: null`. Fehlt die Datei oder ist sie älter als zwei Tage,
/// heisst das `smart_ok: false`: lieber ein falscher Alarm als ein falsches „ok“.
pub fn smart(file: Option<&Path>) -> Value {
    if file.is_none() {
        return json!({ "smart_ok": null });
    }
    const MAX_AGE: Duration = Duration::from_secs(2 * 24 * 3600);
    let fresh = file
        .and_then(|f| std::fs::metadata(f).ok()?.modified().ok()?.elapsed().ok())
        .is_some_and(|age| age < MAX_AGE);
    let parsed = file
        .filter(|_| fresh)
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    parse_smart(parsed.as_ref())
}

fn parse_smart(v: Option<&Value>) -> Value {
    let Some(v) = v.filter(|v| v["smart_status"]["passed"].is_boolean()) else {
        return json!({ "smart_ok": false, "last_test": "SMART nicht lesbar oder veraltet" });
    };
    let attr = |id: u64| {
        v["ata_smart_attributes"]["table"]
            .as_array()?
            .iter()
            .find(|a| a["id"] == id)?["raw"]["value"]
            .as_i64()
    };
    json!({
        "smart_ok": v["smart_status"]["passed"],
        "temperature_c": v["temperature"]["current"].as_i64(),
        "power_on_hours": v["power_on_time"]["hours"].as_i64(),
        "reallocated_sectors": attr(5),
        "pending_sectors": attr(197),
        "last_test": last_test(v),
    })
}

/// Stand der Sicherung aus der Datei `DR_BACKUP_JSON`, die deploy/drivereloaded-backup.sh (root) nach
/// jedem Lauf schreibt. Ohne `DR_BACKUP_JSON` ist keine Sicherung eingerichtet (`not_configured`),
/// ohne Datei lief noch keine (`never`). Unlesbares zählt als `failed`: lieber ein falscher Alarm.
/// Ebenso `failed`, wenn die letzte erfolgreiche Sicherung über zwei Tage her ist (oder es keine gibt
/// und der letzte Lauf nicht ok war): so fällt auch ein stehengebliebener Timer auf.
pub fn backup(file: Option<&Path>) -> Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    backup_at(file, now)
}

fn backup_at(file: Option<&Path>, now: i64) -> Value {
    const MAX_AGE: i64 = 2 * 24 * 3600;
    let Some(file) = file else {
        return backup_status("not_configured", &Value::Null);
    };
    match std::fs::read(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => backup_status("never", &Value::Null),
        Err(_) => backup_failed("Statusdatei der Sicherung nicht lesbar"),
        Ok(b) => match serde_json::from_slice::<Value>(&b) {
            Ok(mut v) if matches!(v["result"].as_str(), Some("ok" | "failed" | "skipped")) => {
                let stale = match v["last_ok_at"].as_i64() {
                    Some(t) => now - t > MAX_AGE,
                    None => v["result"] != "ok",
                };
                if stale && v["result"] != "failed" {
                    v["result"] = "failed".into();
                    v["message"] = "Seit über 2 Tagen keine erfolgreiche Sicherung".into();
                }
                backup_status(v["result"].as_str().unwrap_or_default(), &v)
            }
            _ => backup_failed("Statusdatei der Sicherung unlesbar"),
        },
    }
}

fn backup_failed(message: &str) -> Value {
    backup_status("failed", &json!({ "message": message }))
}

/// Nur bekannte Felder mit passendem Typ weitergeben; die Datei schreibt ein Skript.
fn backup_status(result: &str, v: &Value) -> Value {
    json!({
        "result": result,
        "last_run_at": v["last_run_at"].as_i64(),
        "last_ok_at": v["last_ok_at"].as_i64(),
        "duration_secs": v["duration_secs"].as_i64(),
        "target": v["target"].as_str(),
        "message": v["message"].as_str(),
    })
}

/// Jüngster Selbsttest aus `smartctl -l selftest`, z. B. „Kurztest ok, bei 12000 h“.
fn last_test(v: &Value) -> Option<String> {
    let t = &v["ata_smart_self_test_log"]["standard"]["table"][0];
    let kind = match t["type"]["value"].as_i64()? {
        1 => "Kurztest",
        2 => "Langtest",
        _ => "Selbsttest",
    };
    let result = if t["status"]["passed"].as_bool()? {
        "ok"
    } else {
        "fehlgeschlagen"
    };
    Some(format!(
        "{kind} {result}, bei {} h",
        t["lifetime_hours"].as_i64()?
    ))
}

#[cfg(test)]
mod smart_tests {
    use super::*;

    #[test]
    fn smart_json_is_read_and_missing_means_not_ok() {
        let v = json!({
            "smart_status": { "passed": true },
            "temperature": { "current": 38 },
            "power_on_time": { "hours": 12000 },
            "ata_smart_attributes": { "table": [
                { "id": 5, "raw": { "value": 0 } },
                { "id": 197, "raw": { "value": 2 } }
            ]}
        });
        let s = parse_smart(Some(&v));
        assert_eq!(s["smart_ok"], true);
        assert_eq!(
            (s["temperature_c"].as_i64(), s["pending_sectors"].as_i64()),
            (Some(38), Some(2))
        );
        assert_eq!(s["last_test"], Value::Null, "ohne Testprotokoll");
        let mut tested = v.clone();
        tested["ata_smart_self_test_log"] = json!({ "standard": { "table": [
            { "type": { "value": 1 }, "status": { "passed": false }, "lifetime_hours": 11990 },
            { "type": { "value": 2 }, "status": { "passed": true }, "lifetime_hours": 11000 }
        ]}});
        assert_eq!(
            parse_smart(Some(&tested))["last_test"],
            "Kurztest fehlgeschlagen, bei 11990 h"
        );
        assert_eq!(parse_smart(None)["smart_ok"], false);
        assert_eq!(smart(None)["smart_ok"], Value::Null, "nicht eingerichtet");
        let missing = std::env::temp_dir().join("dr-smart-fehlt.json");
        assert_eq!(smart(Some(&missing))["smart_ok"], false);
        let f = std::env::temp_dir().join(format!("dr-smart-{}.json", std::process::id()));
        std::fs::write(&f, v.to_string()).unwrap();
        assert_eq!(smart(Some(&f))["smart_ok"], true);
        assert_eq!(
            parse_smart(Some(&json!({"smartctl": {"exit_status": 2}})))["smart_ok"],
            false
        );
    }

    #[test]
    fn backup_status_from_file() {
        // Sicherung: nicht eingerichtet, noch nie, ok, kaputt
        assert_eq!(backup(None)["result"], "not_configured");
        let b = std::env::temp_dir().join(format!("dr-backup-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&b);
        assert_eq!(backup(Some(&b))["result"], "never");
        std::fs::write(&b, r#"{"result":"skipped","last_run_at":20,"last_ok_at":10,"target":"pc","message":"aus","x":1}"#).unwrap();
        assert_eq!(
            backup_at(Some(&b), 20),
            json!({"result":"skipped","last_run_at":20,"last_ok_at":10,"duration_secs":null,"target":"pc","message":"aus"})
        );
        // veraltet: über 2 Tage ohne Erfolg wird zum Alarm, auch ohne je einen Erfolg
        let late = backup_at(Some(&b), 10 + 2 * 24 * 3600 + 1);
        assert_eq!(
            (late["result"].as_str(), late["target"].as_str()),
            (Some("failed"), Some("pc"))
        );
        std::fs::write(&b, r#"{"result":"skipped","last_ok_at":null}"#).unwrap();
        assert_eq!(backup_at(Some(&b), 0)["result"], "failed");
        std::fs::write(&b, r#"{"result":"ok","last_ok_at":100}"#).unwrap();
        assert_eq!(backup_at(Some(&b), 200)["result"], "ok");
        std::fs::write(&b, r#"{"result":"weiss nicht"}"#).unwrap();
        assert_eq!(backup(Some(&b))["result"], "failed");
    }
}
