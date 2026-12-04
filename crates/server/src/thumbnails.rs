//! Vorschaubilder für Kacheln und Fotoansicht: verkleinert, als JPEG, im Cache unter `data_dir/thumbs/`.

use std::io;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use serde::Deserialize;
use tokio::sync::Semaphore;

use drivereloaded_core::fs;

use crate::drive::Drive;
use crate::{ApiResult, AppState, Shared};

/// Kachel und Fotoansicht; andere Grössen würden den Cache aufblähen.
const SIZES: [u32; 2] = [256, 1024];
/// Grössere Bilder (etwa Panoramen) bekommen kein Vorschaubild; Dekodieren bräuchte zu viel Speicher.
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const DECODABLE: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];
/// Gegen Dekompressionsbomben: eine kleine Datei kann ein riesiges Bild beschreiben.
const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;
const MAX_SIDE: u32 = 16384;
/// Höchstens zwei gleichzeitig, damit eine volle Fotoansicht den Pi nicht auslastet.
static RENDERING: Semaphore = Semaphore::const_new(2);

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/files/thumbnail", get(thumbnail))
}

#[derive(Deserialize)]
struct ThumbQuery {
    #[serde(default)]
    path: String,
    #[serde(default = "default_size")]
    size: u32,
}

fn default_size() -> u32 {
    SIZES[0]
}

async fn thumbnail(
    State(s): Shared,
    drive: Drive,
    Query(q): Query<ThumbQuery>,
) -> ApiResult<Response> {
    if !SIZES.contains(&q.size) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "size ist 256 oder 1024").into());
    }
    let t = drive.at(&q.path)?;
    let entry = t.store.entry(&t.rel)?;
    let decodable = entry
        .mime
        .as_deref()
        .is_some_and(|m| DECODABLE.contains(&m));
    if entry.is_dir || !decodable || entry.size > MAX_SOURCE_BYTES {
        return Err(no_preview().into());
    }
    let abs = fs::resolve(&t.store.files, &t.rel)?;
    // rev im Schlüssel: geänderte Bilder bekommen ein neues Vorschaubild.
    // Alte Einträge (geänderte oder gelöschte Fotos) räumt `prune` beim Leeren des Papierkorbs ab.
    let key = blake3::hash(format!("{}\0{}\0{}", abs.display(), entry.rev, q.size).as_bytes());
    let cached = cache_dir(&s.data_dir).join(format!("{}.jpg", key.to_hex()));
    let jpeg = match tokio::fs::read(&cached).await {
        Ok(bytes) => bytes,
        Err(_) => {
            let _permit = RENDERING.acquire().await.map_err(io::Error::other)?;
            let size = q.size;
            let jpeg = tokio::task::spawn_blocking(move || render(&abs, size))
                .await
                .map_err(io::Error::other)??;
            if let Err(e) = store_cached(&cached, &jpeg).await {
                tracing::warn!("Vorschaubild nicht gespeichert: {e}");
            }
            jpeg
        }
    };
    let mut res = ([(header::CONTENT_TYPE, "image/jpeg")], jpeg).into_response();
    let headers = res.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(etag) = HeaderValue::from_str(&format!("\"{}-{}\"", entry.rev, q.size)) {
        headers.insert(header::ETAG, etag);
    }
    Ok(res)
}

fn cache_dir(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("thumbs")
}

/// Löscht Vorschaubilder, die vor `before` erzeugt wurden; noch gebrauchte entstehen beim nächsten Abruf neu.
// shortcut: läuft nur mit „Papierkorb leeren“ der Admin-Seite, Vorschaubilder endgültig gelöschter Fotos bleiben bis dahin liegen; regelmässig laufen lassen, sobald es einen Zeitplan gibt
pub fn prune(data_dir: &Path, before: std::time::SystemTime) -> io::Result<usize> {
    let entries = match std::fs::read_dir(cache_dir(data_dir)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        // Je Datei weitermachen: eine `.tmp` kann gerade umbenannt werden.
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t < before);
        if !old {
            continue;
        }
        match std::fs::remove_file(entry.path()) {
            Ok(()) => removed += 1,
            Err(e) => tracing::warn!(
                "Vorschaubild {} nicht gelöscht: {e}",
                entry.path().display()
            ),
        }
    }
    Ok(removed)
}

/// Kein Vorschaubild ist kein Serverfehler: der Client zeigt dann das Symbol.
fn no_preview() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "kein Vorschaubild")
}

/// Dekodiert, dreht nach EXIF-Ausrichtung, verkleinert ins Quadrat `size` (nie grösser) und kodiert als JPEG.
fn render(abs: &Path, size: u32) -> io::Result<Vec<u8>> {
    let unreadable = |e: image::ImageError| {
        tracing::info!("Vorschaubild für {} nicht möglich: {e}", abs.display());
        no_preview()
    };
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    let mut reader = ImageReader::open(abs)?.with_guessed_format()?;
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    // `max_alloc` ist bei manchen Dekodern (etwa PNG) nur ein Hinweis, daher selbst prüfen.
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        tracing::info!("Vorschaubild für {} zu gross dekodiert", abs.display());
        return Err(no_preview());
    }
    let orientation = decoder.orientation().map_err(unreadable)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    image.apply_orientation(orientation);
    // `thumbnail` würde kleine Bilder vergrössern.
    let thumb = if image.width() <= size && image.height() <= size {
        image.into_rgb8()
    } else {
        image.thumbnail(size, size).into_rgb8()
    };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 80)
        .encode_image(&thumb)
        .map_err(io::Error::other)?;
    Ok(out)
}

/// Über Temp-Datei und Umbenennen, damit ein abgebrochener Schreibvorgang nie als Bild gilt.
async fn store_cached(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("Cache ohne Ordner"))?;
    tokio::fs::create_dir_all(dir).await?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    tokio::fs::write(&tmp, bytes).await?;
    tokio::fs::rename(&tmp, path).await
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use image::{ImageFormat, RgbImage};
    use tower::ServiceExt;

    use crate::tests::{login, state};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]))
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    /// Gültiges RGB-PNG aus lauter Nullen: wenige KB auf der Platte, `width * height * 3` Bytes dekodiert.
    fn zeros_png(width: u32, height: u32) -> Vec<u8> {
        use flate2::write::ZlibEncoder;
        use std::io::Write;
        let mut zlib = ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        let row = vec![0u8; 1 + width as usize * 3];
        for _ in 0..height {
            zlib.write_all(&row).unwrap();
        }
        let idat = zlib.finish().unwrap();
        let mut ihdr = Vec::new();
        ihdr.extend(width.to_be_bytes());
        ihdr.extend(height.to_be_bytes());
        ihdr.extend([8, 2, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, data) in [(&b"IHDR"[..], &ihdr[..]), (b"IDAT", &idat), (b"IEND", &[])] {
            out.extend((data.len() as u32).to_be_bytes());
            let mut crc = flate2::Crc::new();
            crc.update(kind);
            crc.update(data);
            out.extend(kind);
            out.extend(data);
            out.extend(crc.sum().to_be_bytes());
        }
        out
    }

    #[test]
    fn refuses_images_that_decode_too_large() {
        let dir = std::env::temp_dir().join(format!("dr-bomb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Unter den Standardgrenzen von image (512 MB, Seiten unbegrenzt) würden beide dekodiert.
        for (name, width, height) in [("breit.png", 20_000, 1), ("gross.png", 10_000, 10_000)] {
            let file = dir.join(name);
            std::fs::write(&file, zeros_png(width, height)).unwrap();
            assert!(
                std::fs::metadata(&file).unwrap().len() < 1 << 20,
                "{name} klein komprimiert"
            );
            let err = super::render(&file, 256).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::NotFound, "{name}");
        }
        let fine = dir.join("passt.png");
        std::fs::write(&fine, zeros_png(2000, 1000)).unwrap();
        assert!(
            super::render(&fine, 256).is_ok(),
            "der Generator macht gültige PNGs"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prune_removes_only_old_thumbnails() {
        let dir = std::env::temp_dir().join(format!("dr-prune-{}", std::process::id()));
        let thumbs = super::cache_dir(&dir);
        std::fs::create_dir_all(&thumbs).unwrap();
        let old = std::fs::File::create(thumbs.join("alt.jpg")).unwrap();
        let month_ago =
            std::time::SystemTime::now() - std::time::Duration::from_secs(31 * 24 * 3600);
        old.set_modified(month_ago).unwrap();
        std::fs::write(thumbs.join("neu.jpg"), b"x").unwrap();
        let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 24 * 3600);
        assert_eq!(super::prune(&dir, cutoff).unwrap(), 1);
        assert!(thumbs.join("neu.jpg").exists());
        assert!(!thumbs.join("alt.jpg").exists());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            super::prune(&dir, cutoff).unwrap(),
            0,
            "ohne Cache kein Fehler"
        );
    }

    #[tokio::test]
    async fn scales_images_caches_them_and_refuses_the_rest() {
        let s = state("thumbs");
        let (cookie, store) = login(&s, "seya");
        store.create_folder("Ferien").unwrap();
        store
            .write("Ferien/foto.png", &png(800, 400), None)
            .unwrap();
        store.write("notiz.txt", b"hallo", None).unwrap();
        store.write("kaputt.png", b"kein Bild", None).unwrap();
        let get = |uri: &str| {
            let req = Request::get(uri)
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap();
            crate::router(s.clone()).oneshot(req)
        };

        let res = get("/api/files/thumbnail?path=Ferien/foto.png")
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "image/jpeg");
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        let thumb = image::load_from_memory(&bytes).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (256, 128));
        assert_eq!(
            std::fs::read_dir(s.data_dir.join("thumbs"))
                .unwrap()
                .count(),
            1
        );

        let big = get("/api/files/thumbnail?path=Ferien/foto.png&size=1024")
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(big.into_body(), 1 << 20)
            .await
            .unwrap();
        assert_eq!(
            image::load_from_memory(&bytes).unwrap().width(),
            800,
            "nie vergrössern"
        );

        for (uri, status) in [
            ("/api/files/thumbnail?path=notiz.txt", StatusCode::NOT_FOUND),
            (
                "/api/files/thumbnail?path=kaputt.png",
                StatusCode::NOT_FOUND,
            ),
            ("/api/files/thumbnail?path=Ferien", StatusCode::NOT_FOUND),
            (
                "/api/files/thumbnail?path=Ferien/foto.png&size=300",
                StatusCode::BAD_REQUEST,
            ),
        ] {
            assert_eq!(get(uri).await.unwrap().status(), status, "{uri}");
        }
    }
}
