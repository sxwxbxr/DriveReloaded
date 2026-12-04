//! Die MCP-Werkzeuge. Jedes Werkzeug prüft zuerst den Pfad über die [`Policy`],
//! ruft dann genau eine Fähigkeit von [`DriveApi`] auf und filtert das Ergebnis.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD_PAD_INDIFFERENT;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{Json, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::api::{ContentHit, DriveApi, Entry, TrashEntry, Version};
use crate::policy::{Denied, DrivePath, Policy, Scope};
use crate::text::{self, TextPage};

/// Werkzeuge, die nur ein Zugang mit Scope `write` angeboten bekommt.
pub const WRITE_TOOLS: [&str; 6] = [
    "write_text_file",
    "write_file",
    "create_folder",
    "move_item",
    "move_to_trash",
    "restore_from_trash",
];

/// Grenzen aus dem API-Vertrag für `/search` und `/recent`.
const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

const INSTRUCTIONS: &str = "Zugriff auf die Dateien eines Nutzers in DriveReloaded. \
Pfade sind relativ zur Ablage, mit / getrennt; leer oder / ist die Wurzel. \
Lange Textdateien abschnittsweise mit read_text_file und offset = next_offset lesen. \
Löschen verschiebt immer in den Papierkorb und lässt sich mit restore_from_trash rückgängig machen. \
Überschreiben behält die alte Fassung als Version.";

/// Fehlertext, den der KI-Client als Werkzeugfehler (isError) sieht.
type ToolResult<T> = Result<Json<T>, String>;

fn fail(error: impl ToString) -> String {
    error.to_string()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PathArgs {
    /// Pfad relativ zur Ablage, z. B. `Rechnungen/2024`. Leer für die Wurzel.
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// Teil des Namens (Gross/Klein egal).
    pub query: String,
    /// Höchstzahl Treffer, Standard 50, höchstens 200.
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LimitArgs {
    /// Höchstzahl Einträge, Standard 50, höchstens 200.
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadArgs {
    /// Pfad der Datei.
    pub path: String,
    /// Zeichenposition, ab der gelesen wird; für lange Dateien `next_offset` der vorigen Antwort.
    #[serde(default)]
    pub offset: usize,
    /// Höchstzahl Zeichen, Standard und Obergrenze 50000.
    pub max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteArgs {
    /// Pfad der Datei. Der Ordner muss existieren.
    pub path: String,
    /// Inhalt als Text (UTF-8).
    pub content: String,
    /// Zum Überschreiben die `rev` aus file_info. Ohne `if_match` wird nur eine neue Datei angelegt.
    pub if_match: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteFileArgs {
    /// Pfad der Datei. Der Ordner muss existieren.
    pub path: String,
    /// Inhalt als Base64 (Standard-Alphabet, mit oder ohne `=` am Ende).
    pub content_base64: String,
    /// Zum Überschreiben die `rev` aus file_info. Ohne `if_match` wird nur eine neue Datei angelegt.
    pub if_match: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MoveArgs {
    /// Bisheriger Pfad.
    pub from: String,
    /// Neuer Pfad (anderer Ordner und/oder neuer Name). Darf nicht belegt sein.
    pub to: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RestoreArgs {
    /// `id` aus list_trash.
    pub id: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Done {
    /// Pfad nach dem Vorgang.
    pub path: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Entries {
    pub entries: Vec<Entry>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ContentHits {
    pub hits: Vec<ContentHit>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TrashEntries {
    pub entries: Vec<TrashEntry>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Versions {
    pub versions: Vec<Version>,
}

#[derive(Clone)]
pub struct DriveTools<A: DriveApi> {
    api: Arc<A>,
    policy: Arc<Policy>,
    tool_router: ToolRouter<Self>,
}

impl<A: DriveApi> DriveTools<A> {
    pub fn new(api: A, policy: Policy) -> Self {
        let mut tool_router = Self::tool_router();
        if policy.scope() == Scope::Read {
            for name in WRITE_TOOLS {
                tool_router.remove_route(name);
            }
        }
        Self {
            api: Arc::new(api),
            policy: Arc::new(policy),
            tool_router,
        }
    }

    /// Gemeinsamer Weg aller Schreibwerkzeuge: Pfad prüfen, dann PUT (Überschreiben nur mit `if_match`).
    async fn store(
        &self,
        path: &str,
        content: Vec<u8>,
        if_match: Option<&str>,
    ) -> ToolResult<Done> {
        let path = self.policy.writable(path).map_err(fail)?;
        self.api
            .write(path.as_str(), content, if_match)
            .await
            .map_err(fail)?;
        Ok(Json(Done {
            path: path.as_str().to_owned(),
        }))
    }

    /// Lässt nur Einträge durch, die der Client sehen darf, und ergänzt fehlende Pfade.
    /// Filtert nach dem `limit` des Servers: Liefert dieser trotz `kind: mcp` Tresor-Einträge,
    /// kommen weniger Treffer als angefragt. Bewusst so, der Server filtert laut Vertrag selbst.
    fn visible(&self, folder: Option<&DrivePath>, entries: Vec<Entry>) -> Vec<Entry> {
        entries
            .into_iter()
            .filter_map(|mut entry| {
                let path = match (&entry.path, folder) {
                    (Some(path), _) => self.policy.readable(path).ok()?,
                    (None, Some(folder)) => folder.join(&entry.name),
                    (None, None) => return None,
                };
                if entry.vault || !self.policy.is_visible(&path) {
                    return None;
                }
                entry.path = Some(path.as_str().to_owned());
                Some(entry)
            })
            .collect()
    }
}

fn limit(requested: Option<usize>) -> usize {
    requested.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
}

#[tool_router]
impl<A: DriveApi> DriveTools<A> {
    #[tool(
        description = "Listet Dateien und Ordner eines Ordners, Ordner zuerst.",
        annotations(read_only_hint = true)
    )]
    async fn list_folder(&self, Parameters(args): Parameters<PathArgs>) -> ToolResult<Entries> {
        let folder = self.policy.readable(&args.path).map_err(fail)?;
        let entries = self.api.list(folder.as_str()).await.map_err(fail)?;
        Ok(Json(Entries {
            entries: self.visible(Some(&folder), entries),
        }))
    }

    #[tool(
        description = "Sucht Dateien und Ordner in der ganzen Ablage nach Namen, beste Treffer zuerst.",
        annotations(read_only_hint = true)
    )]
    async fn search_files(&self, Parameters(args): Parameters<SearchArgs>) -> ToolResult<Entries> {
        let query = args.query.trim();
        if query.is_empty() {
            return Err("leerer Suchbegriff".into());
        }
        let entries = self
            .api
            .search(query, limit(args.limit))
            .await
            .map_err(fail)?;
        Ok(Json(Entries {
            entries: self.visible(None, entries),
        }))
    }

    #[tool(
        description = "Zuletzt geänderte Dateien über alle Ordner, neueste zuerst.",
        annotations(read_only_hint = true)
    )]
    async fn recent_files(&self, Parameters(args): Parameters<LimitArgs>) -> ToolResult<Entries> {
        let entries = self.api.recent(limit(args.limit)).await.map_err(fail)?;
        Ok(Json(Entries {
            entries: self.visible(None, entries),
        }))
    }

    #[tool(
        description = "Grösse, Änderungsdatum, Dateityp einer Datei oder eines Ordners.",
        annotations(read_only_hint = true)
    )]
    async fn file_info(&self, Parameters(args): Parameters<PathArgs>) -> ToolResult<Entry> {
        let path = self.policy.readable(&args.path).map_err(fail)?;
        let entry = self.api.meta(path.as_str()).await.map_err(fail)?;
        let parent = path.parent();
        self.visible(parent.as_ref(), vec![entry])
            .pop()
            .map(Json)
            .ok_or_else(|| fail(Denied::Vault))
    }

    #[tool(
        description = "Liest den Text einer Datei abschnittsweise: Textdateien, PDF, Word, Excel, PowerPoint, OpenDocument. Lange Dateien mit offset = next_offset weiterlesen.",
        annotations(read_only_hint = true)
    )]
    async fn read_text_file(&self, Parameters(args): Parameters<ReadArgs>) -> ToolResult<TextPage> {
        let path = self.policy.readable(&args.path).map_err(fail)?;
        let entry = self.api.meta(path.as_str()).await.map_err(fail)?;
        if entry.is_dir {
            return Err(fail(text::TextError::Folder));
        }
        let max_chars = args
            .max_chars
            .unwrap_or(text::MAX_CHARS)
            .clamp(1, text::MAX_CHARS);
        if entry.size <= text::MAX_FILE_BYTES {
            let bytes = self.api.read(path.as_str()).await.map_err(fail)?;
            match text::page(&bytes, args.offset, max_chars) {
                Err(text::TextError::Binary) => {}
                page => return page.map(Json).map_err(fail),
            }
        }
        // PDF, Office oder sehr grosse Datei: den Text zieht der Server heraus.
        let extracted = self.api.text(path.as_str()).await.map_err(fail)?;
        let mut page =
            text::page(extracted.text.as_bytes(), args.offset, max_chars).map_err(fail)?;
        page.truncated = extracted.truncated;
        Ok(Json(page))
    }

    #[tool(
        description = "Sucht im Inhalt der Dateien (Textdateien, PDF, Office), jedes Wort muss vorkommen. Liefert Datei und Ausschnitt mit Treffern in « ». Neue Dateien sind nach wenigen Sekunden auffindbar.",
        annotations(read_only_hint = true)
    )]
    async fn search_content(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> ToolResult<ContentHits> {
        let query = args.query.trim();
        if query.is_empty() {
            return Err("leerer Suchbegriff".into());
        }
        let hits = self
            .api
            .search_content(query, limit(args.limit))
            .await
            .map_err(fail)?;
        let hits = hits
            .into_iter()
            .filter_map(|hit| {
                let entry = self.visible(None, vec![hit.entry]).pop()?;
                Some(ContentHit { entry, ..hit })
            })
            .collect();
        Ok(Json(ContentHits { hits }))
    }

    #[tool(
        description = "Frühere Fassungen einer Datei, neueste zuerst.",
        annotations(read_only_hint = true)
    )]
    async fn list_versions(&self, Parameters(args): Parameters<PathArgs>) -> ToolResult<Versions> {
        let path = self.policy.readable(&args.path).map_err(fail)?;
        let versions = self.api.versions(path.as_str()).await.map_err(fail)?;
        Ok(Json(Versions { versions }))
    }

    #[tool(
        description = "Inhalt des Papierkorbs, neueste zuerst.",
        annotations(read_only_hint = true)
    )]
    async fn list_trash(&self) -> ToolResult<TrashEntries> {
        let mut entries = self.api.list_trash().await.map_err(fail)?;
        entries.retain(|e| self.policy.readable(&e.path).is_ok());
        Ok(Json(TrashEntries { entries }))
    }

    #[tool(
        description = "Legt eine Textdatei an. Zum Überschreiben if_match = rev aus file_info angeben; die alte Fassung bleibt als Version.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn write_text_file(&self, Parameters(args): Parameters<WriteArgs>) -> ToolResult<Done> {
        self.store(
            &args.path,
            args.content.into_bytes(),
            args.if_match.as_deref(),
        )
        .await
    }

    #[tool(
        description = "Legt eine beliebige Datei an (PDF, Bild, Office …), Inhalt als Base64. Zum Überschreiben if_match = rev aus file_info; die alte Fassung bleibt als Version.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn write_file(&self, Parameters(args): Parameters<WriteFileArgs>) -> ToolResult<Done> {
        let content = STANDARD_PAD_INDIFFERENT
            .decode(args.content_base64.trim())
            .map_err(|e| format!("content_base64 ist kein gültiges Base64: {e}"))?;
        self.store(&args.path, content, args.if_match.as_deref())
            .await
    }

    #[tool(
        description = "Legt einen Ordner an. Der Elternordner muss existieren.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_folder(&self, Parameters(args): Parameters<PathArgs>) -> ToolResult<Done> {
        let path = self.policy.writable(&args.path).map_err(fail)?;
        self.api.create_folder(path.as_str()).await.map_err(fail)?;
        Ok(Json(Done {
            path: path.as_str().to_owned(),
        }))
    }

    #[tool(
        description = "Verschiebt oder benennt eine Datei oder einen Ordner um.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn move_item(&self, Parameters(args): Parameters<MoveArgs>) -> ToolResult<Done> {
        let from = self.policy.writable(&args.from).map_err(fail)?;
        let to = self.policy.writable(&args.to).map_err(fail)?;
        self.api
            .move_entry(from.as_str(), to.as_str())
            .await
            .map_err(fail)?;
        Ok(Json(Done {
            path: to.as_str().to_owned(),
        }))
    }

    #[tool(
        description = "Verschiebt eine Datei oder einen Ordner in den Papierkorb. Kein endgültiges Löschen.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn move_to_trash(
        &self,
        Parameters(args): Parameters<PathArgs>,
    ) -> ToolResult<TrashEntry> {
        let path = self.policy.writable(&args.path).map_err(fail)?;
        self.api.trash(path.as_str()).await.map(Json).map_err(fail)
    }

    #[tool(
        description = "Holt einen Eintrag aus dem Papierkorb zurück. Ist der Name belegt, vergibt der Server einen neuen.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn restore_from_trash(
        &self,
        Parameters(args): Parameters<RestoreArgs>,
    ) -> ToolResult<Done> {
        if self.policy.scope() == Scope::Read {
            return Err(fail(Denied::ReadOnly));
        }
        let trash = self.api.list_trash().await.map_err(fail)?;
        let entry = trash
            .iter()
            .find(|e| e.id == args.id)
            .ok_or_else(|| format!("kein Papierkorb-Eintrag mit id {}", args.id))?;
        self.policy.writable(&entry.path).map_err(fail)?;
        let path = self.api.restore(args.id).await.map_err(fail)?;
        Ok(Json(Done { path }))
    }
}

#[tool_handler(router = self.tool_router)]
impl<A: DriveApi> ServerHandler for DriveTools<A> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "drivereloaded",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::Scope;
    use crate::testing::MemoryDrive;

    fn tools_with(scope: Scope) -> DriveTools<MemoryDrive> {
        let drive = MemoryDrive::with_files([
            ("Notizen/einkauf.txt", "Milch\nBrot"),
            ("Notizen/Privat/pin.txt", "0000"),
            ("Tresor/pin.txt", "1234"),
            ("bild.png", "\u{0}PNG"),
        ]);
        drive.add_trash(1, "alt.txt");
        drive.add_trash(2, "Tresor/alt.txt");
        DriveTools::new(drive, Policy::new(scope, ["Tresor".to_owned()]))
    }

    fn tools() -> DriveTools<MemoryDrive> {
        tools_with(Scope::Read)
    }

    fn path(p: &str) -> Parameters<PathArgs> {
        Parameters(PathArgs { path: p.into() })
    }

    fn read(p: &str) -> Parameters<ReadArgs> {
        Parameters(ReadArgs {
            path: p.into(),
            offset: 0,
            max_chars: None,
        })
    }

    fn paths(entries: &Entries) -> Vec<&str> {
        entries
            .entries
            .iter()
            .filter_map(|e| e.path.as_deref())
            .collect()
    }

    fn tool_names(tools: &DriveTools<MemoryDrive>) -> Vec<String> {
        tools
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.into_owned())
            .collect()
    }

    #[test]
    fn read_scope_offers_only_read_only_tools() {
        let tools = tools().tool_router.list_all();
        assert_eq!(tools.len(), 8);
        assert!(
            tools
                .iter()
                .all(|t| t.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true))
        );
    }

    #[test]
    fn write_scope_adds_write_tools() {
        let names = tool_names(&tools_with(Scope::ReadWrite));
        assert_eq!(names.len(), 8 + WRITE_TOOLS.len());
        assert!(WRITE_TOOLS.iter().all(|w| names.iter().any(|n| n == w)));
    }

    #[tokio::test]
    async fn listing_hides_vault_and_fills_paths() {
        let Json(listing) = tools().list_folder(path("/")).await.unwrap();
        assert_eq!(paths(&listing), ["Notizen", "bild.png"]);
        let Json(listing) = tools().list_folder(path("Notizen")).await.unwrap();
        assert_eq!(paths(&listing), ["Notizen/Privat", "Notizen/einkauf.txt"]);
    }

    #[tokio::test]
    async fn search_and_recent_skip_vault() {
        let t = tools();
        let Json(hits) = t
            .search_files(Parameters(SearchArgs {
                query: "PIN".into(),
                limit: None,
            }))
            .await
            .unwrap();
        assert_eq!(paths(&hits), ["Notizen/Privat/pin.txt"]);
        let Json(recent) = t
            .recent_files(Parameters(LimitArgs { limit: None }))
            .await
            .unwrap();
        assert!(paths(&recent).iter().all(|p| !p.starts_with("Tresor")));
        assert!(
            t.search_files(Parameters(SearchArgs {
                query: "  ".into(),
                limit: None
            }))
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn vault_cannot_be_read() {
        let t = tools();
        assert!(
            t.read_text_file(read("Tresor/pin.txt"))
                .await
                .err()
                .unwrap()
                .contains("gesperrt")
        );
        assert!(
            t.file_info(path("tresor"))
                .await
                .err()
                .unwrap()
                .contains("gesperrt")
        );
        assert!(
            t.list_versions(path("Tresor/pin.txt"))
                .await
                .err()
                .unwrap()
                .contains("gesperrt")
        );
    }

    #[tokio::test]
    async fn large_files_come_from_the_server_and_folders_are_refused() {
        let big = "x".repeat(text::MAX_FILE_BYTES as usize + 1);
        let drive = MemoryDrive::with_files([("Videos/gross.txt", big.as_str())]);
        let t = DriveTools::new(drive, Policy::new(Scope::Read, []));
        let page = t.read_text_file(read("Videos/gross.txt")).await.unwrap().0;
        assert_eq!(page.total_chars, big.len());
        let error = t.read_text_file(read("Videos")).await.err().unwrap();
        assert!(error.contains("Ordner"), "{error}");
    }

    #[tokio::test]
    async fn reads_pdf_and_office_through_server_extraction() {
        let drive = MemoryDrive::with_files([
            ("Rechnungen/2024.pdf", "%PDF\u{0}binär"),
            ("Tresor/geheim.pdf", "%PDF\u{0}binär"),
        ]);
        drive.set_extracted("Rechnungen/2024.pdf", "Rechnung Nr. 42 über 99 Franken");
        drive.set_extracted("Tresor/geheim.pdf", "Rechnung geheim");
        let t = DriveTools::new(drive, Policy::new(Scope::Read, ["Tresor".to_owned()]));

        let page = t
            .read_text_file(read("Rechnungen/2024.pdf"))
            .await
            .unwrap()
            .0;
        assert_eq!(page.text, "Rechnung Nr. 42 über 99 Franken");

        let hits = t
            .search_content(Parameters(SearchArgs {
                query: "rechnung".into(),
                limit: None,
            }))
            .await
            .unwrap()
            .0
            .hits;
        let found: Vec<_> = hits.iter().map(|h| h.entry.path.as_deref()).collect();
        assert_eq!(
            found,
            [Some("Rechnungen/2024.pdf")],
            "Tresor bleibt verborgen"
        );
        assert!(hits[0].snippet.contains("«"));
    }

    #[tokio::test]
    async fn reads_text_and_refuses_binary() {
        let t = tools();
        assert_eq!(
            t.read_text_file(read("Notizen/einkauf.txt"))
                .await
                .unwrap()
                .0
                .text,
            "Milch\nBrot"
        );
        assert!(
            t.read_text_file(read("bild.png"))
                .await
                .err()
                .unwrap()
                .contains("keine Textdatei")
        );
    }

    #[tokio::test]
    async fn file_info_reports_entry_or_not_found() {
        let t = tools();
        let Json(info) = t.file_info(path("Notizen/einkauf.txt")).await.unwrap();
        assert_eq!((info.is_dir, info.size), (false, 10));
        assert!(
            t.file_info(path("Notizen/fehlt.txt"))
                .await
                .err()
                .unwrap()
                .contains("nicht gefunden")
        );
    }

    #[tokio::test]
    async fn trash_hides_vault_entries() {
        let Json(trash) = tools().list_trash().await.unwrap();
        let ids: Vec<_> = trash.entries.iter().map(|e| e.id).collect();
        assert_eq!(ids, [1]);
    }

    #[test]
    fn limit_is_clamped_to_contract() {
        assert_eq!(limit(None), 50);
        assert_eq!(limit(Some(0)), 1);
        assert_eq!(limit(Some(5000)), 200);
    }

    fn write(p: &str, content: &str, if_match: Option<&str>) -> Parameters<WriteArgs> {
        Parameters(WriteArgs {
            path: p.into(),
            content: content.into(),
            if_match: if_match.map(Into::into),
        })
    }

    fn move_args(from: &str, to: &str) -> Parameters<MoveArgs> {
        Parameters(MoveArgs {
            from: from.into(),
            to: to.into(),
        })
    }

    #[tokio::test]
    async fn write_creates_and_overwrites_only_with_matching_rev() {
        let t = tools_with(Scope::ReadWrite);
        t.write_text_file(write("Notizen/neu.txt", "a", None))
            .await
            .unwrap();
        assert_eq!(t.api.content("Notizen/neu.txt").as_deref(), Some("a"));

        assert!(
            t.write_text_file(write("Notizen/neu.txt", "b", None))
                .await
                .err()
                .unwrap()
                .contains("existiert schon")
        );
        let rev = t
            .file_info(path("Notizen/neu.txt"))
            .await
            .unwrap()
            .0
            .rev
            .unwrap();
        t.write_text_file(write("Notizen/neu.txt", "b", Some(&rev)))
            .await
            .unwrap();
        assert_eq!(t.api.content("Notizen/neu.txt").as_deref(), Some("b"));
        assert!(
            t.write_text_file(write("Notizen/neu.txt", "c", Some(&rev)))
                .await
                .err()
                .unwrap()
                .contains("inzwischen geändert")
        );
    }

    #[tokio::test]
    async fn write_file_stores_any_bytes_and_rejects_bad_base64() {
        let t = tools_with(Scope::ReadWrite);
        let args = |b64: &str| {
            Parameters(WriteFileArgs {
                path: "Notizen/bericht.pdf".into(),
                content_base64: b64.into(),
                if_match: None,
            })
        };
        // %PDF, Nullbyte und 0xFF: kein gültiges UTF-8, muss unverändert ankommen.
        t.write_file(args("JVBERgD/")).await.unwrap();
        assert_eq!(
            t.api.read("Notizen/bericht.pdf").await.unwrap(),
            b"%PDF\0\xff"
        );
        assert!(
            t.write_file(args("kein base64!"))
                .await
                .err()
                .unwrap()
                .contains("Base64")
        );
        assert!(
            t.write_file(Parameters(WriteFileArgs {
                path: "Tresor/x.bin".into(),
                content_base64: "AA==".into(),
                if_match: None,
            }))
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn create_move_trash_restore_round_trip() {
        let t = tools_with(Scope::ReadWrite);
        t.create_folder(path("Archiv")).await.unwrap();
        assert!(t.api.is_folder("Archiv"));

        let Json(moved) = t
            .move_item(move_args("Notizen/einkauf.txt", "Archiv/einkauf.txt"))
            .await
            .unwrap();
        assert_eq!(moved.path, "Archiv/einkauf.txt");

        let Json(trashed) = t.move_to_trash(path("Archiv/einkauf.txt")).await.unwrap();
        assert_eq!(t.api.content("Archiv/einkauf.txt"), None);

        let Json(restored) = t
            .restore_from_trash(Parameters(RestoreArgs { id: trashed.id }))
            .await
            .unwrap();
        assert_eq!(restored.path, "Archiv/einkauf.txt");
        assert_eq!(
            t.api.content("Archiv/einkauf.txt").as_deref(),
            Some("Milch\nBrot")
        );
    }

    #[tokio::test]
    async fn writes_never_touch_vault_or_root() {
        let t = tools_with(Scope::ReadWrite);
        assert!(
            t.write_text_file(write("Tresor/x.txt", "x", None))
                .await
                .err()
                .unwrap()
                .contains("gesperrt")
        );
        assert!(
            t.move_item(move_args("Notizen/einkauf.txt", "Tresor/e.txt"))
                .await
                .err()
                .unwrap()
                .contains("gesperrt")
        );
        assert!(
            t.move_item(move_args("Tresor/pin.txt", "pin.txt"))
                .await
                .err()
                .unwrap()
                .contains("gesperrt")
        );
        assert!(
            t.restore_from_trash(Parameters(RestoreArgs { id: 2 }))
                .await
                .err()
                .unwrap()
                .contains("gesperrt")
        );
        assert!(
            t.move_to_trash(path("/"))
                .await
                .err()
                .unwrap()
                .contains("Wurzel")
        );
        assert_eq!(t.api.content("Tresor/pin.txt").as_deref(), Some("1234"));
    }

    #[tokio::test]
    async fn read_scope_refuses_writes_even_if_called_directly() {
        let t = tools();
        assert!(
            t.move_to_trash(path("Notizen/einkauf.txt"))
                .await
                .err()
                .unwrap()
                .contains("nur lesen")
        );
        assert!(
            t.restore_from_trash(Parameters(RestoreArgs { id: 1 }))
                .await
                .err()
                .unwrap()
                .contains("nur lesen")
        );
        assert_eq!(
            t.api.content("Notizen/einkauf.txt").as_deref(),
            Some("Milch\nBrot")
        );
    }
}
