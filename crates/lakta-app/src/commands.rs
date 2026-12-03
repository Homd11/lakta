//! The commands `ui/api.js` calls, and the JSON they return.

use std::path::{Path, PathBuf};

use lakta_core::engine::{GameSession, Hit, MarkedText, Review, Screenshot};
use lakta_core::files::is_cloud_only;
use lakta_windows::{clipboard, files, shell};
use serde::Serialize;
use tauri::State;

use crate::indexer::Control;
use crate::notices;
use crate::progress::StatusDto;
use crate::review;
use crate::state::{AppState, lock};
use crate::window;

/// How many screenshots the empty box shows.
const RECENT: usize = 60;

/// One result, as `api.js` documents it.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HitDto {
    pub id: i64,
    pub path: String,
    pub name: String,
    /// The parent folder's full path.
    pub folder: String,
    pub width: u32,
    pub height: u32,
    pub captured_at: i64,
    pub thumb: String,
    pub image: String,
    pub snippet: Option<String>,
    pub highlights: Vec<(usize, usize)>,
    pub marks: Option<Vec<[f32; 4]>>,
    /// The app in front when it was taken, and that window's title.
    pub app: Option<String>,
    pub title: Option<String>,
    pub title_highlights: Vec<(usize, usize)>,
    /// Its tags, as first typed.
    pub tags: Vec<String>,
}

/// The size sent for a screenshot not read yet (taken in a game), which has
/// none: the window lays tiles out by width over height.
const UNREAD_SIZE: (u32, u32) = (1920, 1080);

/// A hit in the window's shape. `modified` (Unix milliseconds) goes into the
/// picture URLs so a changed file isn't shown from the cache.
pub fn hit_dto(hit: Hit, modified: i64) -> HitDto {
    let (width, height) = if hit.width == 0 || hit.height == 0 {
        UNREAD_SIZE
    } else {
        (hit.width, hit.height)
    };
    let name = hit
        .path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let folder = hit
        .path
        .parent()
        .map_or_else(String::new, |folder| folder.display().to_string());
    HitDto {
        thumb: format!("http://lakta.localhost/thumb/{}?v={modified}", hit.id),
        image: format!("http://lakta.localhost/image/{}?v={modified}", hit.id),
        id: hit.id,
        path: hit.path.display().to_string(),
        name,
        folder,
        width,
        height,
        captured_at: hit.captured_at,
        snippet: hit.snippet,
        highlights: hit.highlights,
        marks: hit.marks,
        app: hit.app,
        title: hit.title,
        title_highlights: hit.title_highlights,
        tags: hit.tags,
    }
}

/// One entry of the reply to `addTag()` and `removeTag()`.
#[derive(Debug, Serialize)]
pub struct TagsDto {
    id: i64,
    tags: Vec<String>,
}

fn tag_reply(changed: Vec<(i64, Vec<String>)>) -> Vec<TagsDto> {
    changed
        .into_iter()
        .map(|(id, tags)| TagsDto { id, tags })
        .collect()
}

/// A short message for the window. Never includes the tag text.
fn tag_error(error: lakta_core::engine::EngineError) -> String {
    error.to_string()
}

#[tauri::command]
pub async fn add_tag(
    state: State<'_, AppState>,
    ids: Vec<i64>,
    tag: String,
) -> Result<Vec<TagsDto>, String> {
    let changed = lock(&state.tagger).add(&ids, &tag).map_err(tag_error)?;
    Ok(tag_reply(changed))
}

#[tauri::command]
pub async fn remove_tag(
    state: State<'_, AppState>,
    ids: Vec<i64>,
    tag: String,
) -> Result<Vec<TagsDto>, String> {
    let changed = lock(&state.tagger).remove(&ids, &tag).map_err(tag_error)?;
    Ok(tag_reply(changed))
}

#[tauri::command]
pub async fn tag_suggestions(state: State<'_, AppState>, id: i64) -> Result<Vec<String>, String> {
    lock(&state.tagger).suggestions(id).map_err(tag_error)
}

/// The session part of a review, as `api.js` documents it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDto {
    id: i64,
    app: String,
    exe: String,
    started_at: i64,
    ended_at: Option<i64>,
}

/// The reply to `reviewSession()`.
#[derive(Debug, Serialize)]
pub struct ReviewDto {
    session: SessionDto,
    shots: Vec<HitDto>,
    suggestions: Vec<String>,
}

/// A review in the window's shape. `modified` gives a screenshot's file
/// time (Unix milliseconds) for its picture URLs.
pub fn review_dto(review: Review, modified: impl Fn(i64) -> i64) -> ReviewDto {
    let GameSession {
        id,
        app,
        exe,
        started_at,
        ended_at,
    } = review.session;
    ReviewDto {
        session: SessionDto {
            id,
            app,
            exe,
            started_at,
            ended_at,
        },
        shots: review
            .shots
            .into_iter()
            .map(|hit| {
                let version = modified(hit.id);
                hit_dto(hit, version)
            })
            .collect(),
        suggestions: review.suggestions,
    }
}

#[tauri::command]
pub async fn review_session(
    state: State<'_, AppState>,
    id: Option<i64>,
) -> Result<Option<ReviewDto>, String> {
    let Some(review) = lock(&state.tagger).review_session(id).map_err(tag_error)? else {
        return Ok(None);
    };
    let searcher = lock(&state.searcher);
    Ok(Some(review_dto(review, |shot| {
        searcher
            .screenshot(shot)
            .ok()
            .flatten()
            .map_or(0, |screenshot| screenshot.modified)
    })))
}

#[tauri::command]
pub async fn finish_review(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: Option<i64>,
    saved: bool,
) -> Result<(), String> {
    // Reviewed whether saved or skipped: the user has been through it.
    if let Some(id) = id {
        lock(&state.tagger).mark_reviewed(id).map_err(tag_error)?;
    }
    // Ids and the choice only, never what was tagged.
    eprintln!("review finished (saved: {saved})");
    review::close(&app);
    Ok(())
}

/// The reply to `init()`.
#[derive(Debug, Serialize)]
pub struct InitDto {
    language: String,
    keys: Vec<&'static str>,
    notices: Vec<&'static str>,
    folders: Vec<String>,
    /// True only when the Acrylic backdrop took for the window that asked:
    /// the page then paints translucent backgrounds.
    backdrop: bool,
}

/// One entry of the reply to `marks()`.
#[derive(Debug, Serialize)]
pub struct MarksDto {
    id: i64,
    marks: Vec<[f32; 4]>,
}

#[tauri::command]
pub async fn init(
    state: State<'_, AppState>,
    window: tauri::WebviewWindow,
) -> Result<InitDto, String> {
    let (dismissed, hotkey_failed) = (
        lock(&state.settings).dismissed_notices.clone(),
        lock(&state.shortcut).label.is_none(),
    );
    let fake = std::env::var("LAKTA_FAKE_WINDOWS_BUILD").ok();
    let build = notices::effective_build(state.windows_build, fake.as_deref());
    Ok(InitDto {
        language: state.language.clone(),
        keys: vec!["copy", "copyText", "open", "reveal", "close"],
        notices: notices::select(
            build,
            &dismissed,
            state.no_ocr,
            hotkey_failed,
            state.settings_broken,
        ),
        folders: if state.folders_from_env {
            state.default_folders.clone()
        } else {
            lock(&state.settings).watched(&state.default_folders)
        }
        .iter()
        .map(|folder| folder.display().to_string())
        .collect(),
        backdrop: lock(&state.backdrop).contains(window.label()),
    })
}

#[tauri::command]
pub async fn status(state: State<'_, AppState>) -> Result<StatusDto, String> {
    Ok(lock(&state.status).clone())
}

#[tauri::command]
pub async fn recent(state: State<'_, AppState>) -> Result<Vec<HitDto>, String> {
    let searcher = lock(&state.searcher);
    let hits = searcher.recent(RECENT).map_err(|error| error.to_string())?;
    to_dtos(&searcher, hits)
}

#[tauri::command]
pub async fn search(state: State<'_, AppState>, query: String) -> Result<Vec<HitDto>, String> {
    let searcher = lock(&state.searcher);
    let hits = searcher.search(&query).map_err(|error| error.to_string())?;
    to_dtos(&searcher, hits)
}

fn to_dtos(searcher: &lakta_core::engine::Searcher, hits: Vec<Hit>) -> Result<Vec<HitDto>, String> {
    hits.into_iter()
        .map(|hit| {
            let modified = searcher
                .screenshot(hit.id)
                .map_err(|error| error.to_string())?
                .map_or(0, |screenshot| screenshot.modified);
            Ok(hit_dto(hit, modified))
        })
        .collect()
}

/// The reply to `text()`: a screenshot's whole OCR text and where the query
/// matches in it, as character ranges.
#[derive(Debug, Serialize)]
pub struct TextDto {
    text: String,
    highlights: Vec<(usize, usize)>,
}

#[tauri::command]
pub async fn text(
    state: State<'_, AppState>,
    id: i64,
    query: String,
) -> Result<Option<TextDto>, String> {
    let found = lock(&state.searcher)
        .text(id, &query)
        .map_err(|error| error.to_string())?;
    Ok(found.map(|marked| TextDto {
        text: marked.text,
        highlights: marked.highlights,
    }))
}

#[tauri::command]
pub async fn marks(
    state: State<'_, AppState>,
    query: String,
    ids: Vec<i64>,
) -> Result<Vec<MarksDto>, String> {
    let found = lock(&state.searcher)
        .marks(&query, &ids)
        .map_err(|error| error.to_string())?;
    Ok(found
        .into_iter()
        .map(|(id, marks)| MarksDto { id, marks })
        .collect())
}

#[tauri::command]
pub async fn resume_indexing(state: State<'_, AppState>) -> Result<(), String> {
    state.indexer.send(Control::Resume);
    Ok(())
}

#[tauri::command]
pub async fn dismiss_notice(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut settings = lock(&state.settings);
    settings.dismiss(&id);
    settings
        .save(&state.settings_path())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn open_language_settings() -> Result<(), String> {
    // `explorer` opens a settings URI without a console window or a shell.
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:regionlanguage")
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The file of an indexed screenshot. An id the index doesn't know is
/// `"missing"`; the window never names a path.
fn indexed_file(found: Result<Option<Screenshot>, impl ToString>) -> Result<PathBuf, String> {
    match found {
        Ok(Some(shot)) => Ok(shot.path),
        Ok(None) => Err("missing".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// A screenshot's whole OCR text, from the index. One the index `known`s but
/// hasn't read yet (taken in a game) is `"notRead"`, not missing.
fn ocr_text(
    found: Result<Option<MarkedText>, impl ToString>,
    known: impl FnOnce() -> bool,
) -> Result<String, String> {
    match found {
        Ok(Some(marked)) => Ok(marked.text),
        Ok(None) if known() => Err("notRead".to_owned()),
        Ok(None) => Err("missing".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// The error string the window understands.
fn code(error: &lakta_windows::Error) -> String {
    match error {
        lakta_windows::Error::Missing(_) => "missing".to_owned(),
        lakta_windows::Error::ClipboardBusy => "busy".to_owned(),
        other => other.to_string(),
    }
}

/// Looks the screenshot up by id, then runs `act` on its file on a blocking
/// thread (clipboard retries and image decoding must not stall the runtime).
async fn on_file(
    state: &State<'_, AppState>,
    id: i64,
    act: fn(&Path) -> lakta_windows::Result<()>,
) -> Result<(), String> {
    let path = indexed_file(lock(&state.searcher).screenshot(id))?;
    tauri::async_runtime::spawn_blocking(move || act(&path).map_err(|error| code(&error)))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn copy_image(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    on_file(&state, id, |path| {
        // Reading a cloud-only file would download it.
        if files::attributes(path).is_ok_and(is_cloud_only) {
            return Err(lakta_windows::Error::Shell(
                "the file is only in the cloud".to_owned(),
            ));
        }
        clipboard::set_image(path)
    })
    .await
}

#[tauri::command]
pub async fn copy_text(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    let text = {
        let searcher = lock(&state.searcher);
        ocr_text(searcher.text(id, ""), || {
            searcher.screenshot(id).is_ok_and(|shot| shot.is_some())
        })?
    };
    tauri::async_runtime::spawn_blocking(move || {
        clipboard::set_text(&text).map_err(|error| code(&error))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn open_file(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    on_file(&state, id, shell::open).await
}

#[tauri::command]
pub async fn reveal_file(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    on_file(&state, id, shell::reveal).await
}

#[tauri::command]
pub async fn quick_tag(
    state: State<'_, AppState>,
) -> Result<Option<crate::quicktag::QuickTagDto>, String> {
    crate::quicktag::current(&state)
}

#[tauri::command]
pub async fn close_quick_tag(app: tauri::AppHandle) -> Result<(), String> {
    crate::quicktag::close(&app);
    Ok(())
}

#[tauri::command]
pub async fn search_instead(app: tauri::AppHandle) -> Result<(), String> {
    crate::quicktag::search_instead(&app);
    Ok(())
}

#[tauri::command]
pub async fn hide_window(app: tauri::AppHandle) -> Result<(), String> {
    window::hide(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn hit(path: &str) -> Hit {
        Hit {
            id: 42,
            path: PathBuf::from(path),
            width: 1920,
            height: 1080,
            marks: Some(vec![[0.1, 0.2, 0.3, 0.05]]),
            snippet: Some("Electricity invoice".to_owned()),
            highlights: vec![(12, 19)],
            captured_at: 1_764_000_000,
            app: None,
            title: None,
            title_highlights: Vec::new(),
            tags: vec!["Ace".to_owned()],
        }
    }

    #[test]
    fn init_reports_whether_the_backdrop_took() {
        let dto = InitDto {
            language: "en-US".to_owned(),
            keys: Vec::new(),
            notices: Vec::new(),
            folders: Vec::new(),
            backdrop: true,
        };

        assert_eq!(serde_json::to_value(dto).unwrap()["backdrop"], true);
    }

    #[test]
    fn a_hit_carries_its_tags_as_first_typed() {
        let json = serde_json::to_value(hit_dto(hit(r"C:\Shots\a.png"), 7)).unwrap();

        assert_eq!(json["tags"], serde_json::json!(["Ace"]));
    }

    #[test]
    fn a_tag_reply_is_id_and_tags_per_screenshot() {
        let reply = tag_reply(vec![
            (3, vec!["Ace".to_owned(), "Win".to_owned()]),
            (4, vec![]),
        ]);

        assert_eq!(
            serde_json::to_value(reply).unwrap(),
            serde_json::json!([{ "id": 3, "tags": ["Ace", "Win"] }, { "id": 4, "tags": [] }])
        );
    }

    #[test]
    fn tag_errors_are_short_plain_messages() {
        assert_eq!(
            tag_error(lakta_core::engine::EngineError::BadTag),
            "a tag must be 1 to 40 characters"
        );
    }

    #[test]
    fn a_review_has_the_shape_the_review_window_expects() {
        let review = Review {
            session: GameSession {
                id: 5,
                app: "Arena".to_owned(),
                exe: "arena.exe".to_owned(),
                started_at: 100,
                ended_at: None,
            },
            shots: vec![hit(r"C:\Shots\a.png")],
            suggestions: vec!["Ace".to_owned()],
        };

        let json = serde_json::to_value(review_dto(review, |_| 9)).unwrap();

        assert_eq!(
            json["session"],
            serde_json::json!({
                "id": 5, "app": "Arena", "exe": "arena.exe", "startedAt": 100, "endedAt": null
            })
        );
        assert_eq!(json["suggestions"], serde_json::json!(["Ace"]));
        assert_eq!(json["shots"][0]["id"], 42);
        assert_eq!(json["shots"][0]["tags"], serde_json::json!(["Ace"]));
        assert_eq!(
            json["shots"][0]["thumb"],
            "http://lakta.localhost/thumb/42?v=9"
        );
    }

    fn shot(path: &str) -> Screenshot {
        Screenshot {
            path: PathBuf::from(path),
            width: 10,
            height: 10,
            modified: 1,
        }
    }

    #[test]
    fn an_indexed_id_gives_its_file() {
        let found: Result<_, String> = Ok(Some(shot(r"C:\Shots\a.png")));

        assert_eq!(indexed_file(found), Ok(PathBuf::from(r"C:\Shots\a.png")));
    }

    #[test]
    fn an_unknown_id_is_missing() {
        let found: Result<Option<Screenshot>, String> = Ok(None);

        assert_eq!(indexed_file(found), Err("missing".to_owned()));
    }

    #[test]
    fn an_index_failure_is_a_plain_message() {
        let found: Result<Option<Screenshot>, String> = Err("disk I/O error".to_owned());

        assert_eq!(indexed_file(found), Err("disk I/O error".to_owned()));
    }

    #[test]
    fn a_file_that_is_gone_is_missing_and_a_busy_clipboard_is_busy() {
        let gone = lakta_windows::Error::Missing(PathBuf::from(r"C:\Shots\a.png"));

        assert_eq!(code(&gone), "missing");
        assert_eq!(code(&lakta_windows::Error::ClipboardBusy), "busy");
        let other = lakta_windows::Error::Shell("no viewer".to_owned());
        assert_eq!(code(&other), "shell error: no viewer");
    }

    #[test]
    fn the_text_to_copy_is_the_whole_ocr_text() {
        let found: Result<_, String> = Ok(Some(MarkedText {
            text: "Invoice 4512".to_owned(),
            highlights: Vec::new(),
        }));

        assert_eq!(ocr_text(found, || false), Ok("Invoice 4512".to_owned()));
        let none: Result<Option<MarkedText>, String> = Ok(None);
        assert_eq!(ocr_text(none, || false), Err("missing".to_owned()));
    }

    #[test]
    fn a_screenshot_whose_text_is_not_read_yet_says_so() {
        // Taken in a game: it is in the index, its text comes after the game.
        let none: Result<Option<MarkedText>, String> = Ok(None);

        assert_eq!(ocr_text(none, || true), Err("notRead".to_owned()));
    }

    #[test]
    fn a_hit_not_read_yet_is_sent_with_a_usable_size() {
        // A screenshot taken in a game has no size until it is read; the
        // window divides by it.
        let mut pending = hit(r"C:\Shots\a.png");
        (pending.width, pending.height) = (0, 0);

        let dto = hit_dto(pending, 7);

        assert_eq!((dto.width, dto.height), (1920, 1080));
    }

    #[test]
    fn a_hit_has_the_shape_the_window_expects() {
        let dto = hit_dto(hit(r"C:\Shots\Screenshot 1.png"), 1_700_000_123_456);

        assert_eq!(dto.name, "Screenshot 1.png");
        assert_eq!(dto.folder, r"C:\Shots");
        assert_eq!(dto.path, r"C:\Shots\Screenshot 1.png");
        assert_eq!(dto.thumb, "http://lakta.localhost/thumb/42?v=1700000123456");
        assert_eq!(dto.image, "http://lakta.localhost/image/42?v=1700000123456");
    }

    #[test]
    fn a_hit_is_sent_in_camel_case() {
        let json = serde_json::to_value(hit_dto(hit(r"C:\Shots\a.png"), 7)).unwrap();

        assert_eq!(json["capturedAt"], 1_764_000_000);
        assert_eq!(json["highlights"], serde_json::json!([[12, 19]]));
        assert_eq!(json["snippet"], "Electricity invoice");
        assert!(json.get("captured_at").is_none());
        for key in [
            "id", "path", "name", "folder", "width", "height", "thumb", "image", "marks",
        ] {
            assert!(json.get(key).is_some(), "missing {key}");
        }
    }

    #[test]
    fn the_app_clue_is_sent_or_null() {
        let mut clued = hit(r"C:\Shots\a.png");
        clued.app = Some("Google Chrome".to_owned());
        clued.title = Some("Aces - YouTube".to_owned());
        clued.title_highlights = vec![(0, 4)];

        let json = serde_json::to_value(hit_dto(clued, 7)).unwrap();
        assert_eq!(json["app"], "Google Chrome");
        assert_eq!(json["title"], "Aces - YouTube");
        assert_eq!(json["titleHighlights"], serde_json::json!([[0, 4]]));

        let bare = serde_json::to_value(hit_dto(hit(r"C:\Shots\b.png"), 7)).unwrap();
        assert!(bare["app"].is_null());
        assert!(bare["title"].is_null());
        assert_eq!(bare["titleHighlights"], serde_json::json!([]));
    }

    #[test]
    fn marks_not_sent_yet_stay_null() {
        let mut unmarked = hit(r"C:\Shots\a.png");
        unmarked.marks = None;
        unmarked.snippet = None;

        let json = serde_json::to_value(hit_dto(unmarked, 7)).unwrap();

        assert!(json["marks"].is_null());
        assert!(json["snippet"].is_null());
    }
}
