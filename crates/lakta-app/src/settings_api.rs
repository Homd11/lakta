//! The Settings window's commands (`ui/api.js`): each returns the whole
//! `Settings` afterwards. What changes is applied at once, except the few
//! settings that say they need a restart.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use lakta_core::engine::SeenApp;
use lakta_core::lang::chosen_ocr_languages;
use lakta_windows::{autostart, ocr, picker};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::indexer::Control;
use crate::settings::{GameChoice, Settings, parse_hotkey};
use crate::state::{AppState, lock};
use crate::{settings_window, shortcut, window};

/// How many apps the Games list shows besides those with a choice.
const GAMES_SHOWN: usize = 40;
/// How long clearing the index may take before the window is told it failed.
const CLEAR_WAIT: Duration = Duration::from_secs(60);

/// A folder in the lists, and whether it exists right now.
#[derive(Debug, Serialize, PartialEq)]
pub struct FolderDto {
    path: String,
    found: bool,
}

/// An installed OCR language.
#[derive(Debug, Serialize, PartialEq)]
pub struct OcrDto {
    tag: String,
    name: String,
    on: bool,
}

/// An app in the Games list.
#[derive(Debug, Serialize, PartialEq)]
pub struct GameDto {
    exe: String,
    app: String,
    choice: &'static str,
}

/// The reply of every Settings command, as `api.js` documents it.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDto {
    hotkey: String,
    hotkey_works: bool,
    keep_window_ready: bool,
    game_hint: bool,
    start_with_windows: bool,
    language: String,
    folders: Vec<FolderDto>,
    skipped: Vec<FolderDto>,
    folders_from_env: bool,
    ocr: Vec<OcrDto>,
    games: Vec<GameDto>,
    screenshots: usize,
    restart_needed: bool,
}

/// Everything the reply is made of.
pub struct Facts<'a> {
    pub settings: &'a Settings,
    pub default_folders: &'a [PathBuf],
    pub folders_from_env: bool,
    pub hotkey_works: bool,
    pub start_with_windows: bool,
    /// Installed OCR languages: tag and display name.
    pub installed: &'a [(String, String)],
    /// The user's Windows languages, for the default OCR choice.
    pub preferred: &'a [String],
    pub seen: Vec<SeenApp>,
    pub screenshots: usize,
    pub started_language_setting: &'a str,
}

/// The reply for `facts`; `found` says whether a folder exists.
pub fn build(facts: &Facts<'_>, found: impl Fn(&Path) -> bool) -> SettingsDto {
    let settings = facts.settings;
    let folder = |path: PathBuf| FolderDto {
        found: found(&path),
        path: path.display().to_string(),
    };
    // `LAKTA_FOLDERS` replaces the saved folders for this run, so they are
    // shown as it sets them, and nothing is skipped.
    let (folders, skipped) = if facts.folders_from_env {
        (facts.default_folders.to_vec(), Vec::new())
    } else {
        (
            settings.watched(facts.default_folders),
            settings.skipped_folders.iter().map(PathBuf::from).collect(),
        )
    };
    let tags: Vec<String> = facts.installed.iter().map(|(tag, _)| tag.clone()).collect();
    let on = chosen_ocr_languages(settings.ocr_languages.as_deref(), &tags, facts.preferred);

    SettingsDto {
        hotkey: settings.hotkey().label(),
        hotkey_works: facts.hotkey_works,
        keep_window_ready: settings.keep_window_ready,
        game_hint: settings.game_hint,
        start_with_windows: facts.start_with_windows,
        language: settings.language.clone(),
        folders: folders.into_iter().map(folder).collect(),
        skipped: skipped.into_iter().map(folder).collect(),
        folders_from_env: facts.folders_from_env,
        ocr: facts
            .installed
            .iter()
            .map(|(tag, name)| OcrDto {
                tag: tag.clone(),
                name: name.clone(),
                on: on.contains(tag),
            })
            .collect(),
        games: games(settings, &facts.seen),
        screenshots: facts.screenshots,
        restart_needed: settings.language != facts.started_language_setting,
    }
}

/// The apps seen (newest first), then any app that has a choice but was not
/// seen (by exe name, so the order is stable).
fn games(settings: &Settings, seen: &[SeenApp]) -> Vec<GameDto> {
    let mut games: Vec<GameDto> = seen
        .iter()
        .map(|app| GameDto {
            choice: settings.game_choice(&app.exe).name(),
            exe: app.exe.clone(),
            app: app.app.clone(),
        })
        .collect();
    let mut chosen: Vec<&String> = settings
        .game_overrides
        .keys()
        .filter(|exe| !seen.iter().any(|app| app.exe.eq_ignore_ascii_case(exe)))
        .collect();
    chosen.sort_by_key(|exe| exe.to_lowercase());
    games.extend(chosen.into_iter().map(|exe| GameDto {
        choice: settings.game_choice(exe).name(),
        exe: exe.clone(),
        app: exe.clone(),
    }));
    games
}

/// One change the window asked for through `set_setting`.
#[derive(Debug, PartialEq)]
pub enum Change {
    KeepWindowReady(bool),
    GameHint(bool),
    StartWithWindows(bool),
    Language(String),
    OcrLanguages(Vec<String>),
    GameChoice { exe: String, choice: GameChoice },
}

/// What `set_setting(name, value)` asks for; anything else is `"invalid"`.
pub fn parse_change(name: &str, value: &serde_json::Value) -> Result<Change, String> {
    let invalid = || "invalid".to_owned();
    match name {
        "keepWindowReady" => value.as_bool().map(Change::KeepWindowReady),
        "gameHint" => value.as_bool().map(Change::GameHint),
        "startWithWindows" => value.as_bool().map(Change::StartWithWindows),
        "language" => value
            .as_str()
            .filter(|language| matches!(*language, "auto" | "en" | "ar"))
            .map(|language| Change::Language(language.to_owned())),
        "ocrLanguages" => value.as_array().and_then(|tags| {
            tags.iter()
                .map(|tag| tag.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .map(Change::OcrLanguages)
        }),
        "gameChoice" => {
            let exe = value.get("exe").and_then(|exe| exe.as_str());
            let choice = value
                .get("choice")
                .and_then(|choice| choice.as_str())
                .and_then(GameChoice::parse);
            exe.filter(|exe| !exe.is_empty())
                .zip(choice)
                .map(|(exe, choice)| Change::GameChoice {
                    exe: exe.to_owned(),
                    choice,
                })
        }
        _ => None,
    }
    .ok_or_else(invalid)
}

/// The requested OCR languages that are installed, spelled as Windows spells
/// them; `None` when none is, since Lakta could read nothing then.
pub fn valid_languages(requested: &[String], installed: &[String]) -> Option<Vec<String>> {
    let valid: Vec<String> = requested
        .iter()
        .filter_map(|wanted| {
            installed
                .iter()
                .find(|tag| tag.eq_ignore_ascii_case(wanted))
        })
        .fold(Vec::new(), |mut list, tag| {
            if !list.contains(tag) {
                list.push(tag.clone());
            }
            list
        });
    (!valid.is_empty()).then_some(valid)
}

/// Deletes the cached thumbnails. Their names hold screenshot ids, which
/// start again from 1 after the index is cleared. Returns how many went.
pub fn remove_thumbnails(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jpg"))
        .filter(|entry| std::fs::remove_file(entry.path()).is_ok())
        .count()
}

/// Runs `work` on a thread that may block: the folder picker and the Windows
/// Runtime calls must not stall the command runtime.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

/// Reads everything the reply is made of.
fn gather(app: &AppHandle) -> Result<SettingsDto, String> {
    let state = app.state::<AppState>();
    let settings = lock(&state.settings).clone();
    let installed: Vec<(String, String)> = ocr::installed_languages()
        .unwrap_or_default()
        .into_iter()
        .map(|tag| {
            let name = ocr::language_name(&tag).unwrap_or_else(|_| tag.clone());
            (tag, name)
        })
        .collect();
    let preferred = ocr::preferred_languages().unwrap_or_default();
    let (seen, screenshots) = {
        let searcher = lock(&state.searcher);
        (
            searcher
                .apps_seen(GAMES_SHOWN)
                .map_err(|error| error.to_string())?,
            searcher
                .counts()
                .map_err(|error| error.to_string())?
                .searchable,
        )
    };
    let facts = Facts {
        settings: &settings,
        default_folders: &state.default_folders,
        folders_from_env: state.folders_from_env,
        hotkey_works: lock(&state.shortcut).label.is_some(),
        start_with_windows: autostart::is_enabled().unwrap_or(false),
        installed: &installed,
        preferred: &preferred,
        seen,
        screenshots,
        started_language_setting: &state.started_language_setting,
    };
    Ok(build(&facts, Path::is_dir))
}

/// Changes the saved settings with `change` and saves them.
fn update(state: &AppState, change: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
    let mut settings = lock(&state.settings);
    change(&mut settings);
    settings
        .save(&state.settings_path())
        .map_err(|error| error.to_string())?;
    Ok(settings.clone())
}

/// Tells the indexer which folders to read and which to leave out.
fn send_scope(state: &AppState, settings: &Settings) {
    state.indexer.send(Control::Scope {
        watched: settings.watched(&state.default_folders),
        skipped: settings.skipped_folders.iter().map(PathBuf::from).collect(),
    });
}

#[tauri::command]
pub async fn get_settings(app: AppHandle) -> Result<SettingsDto, String> {
    blocking(move || gather(&app)).await
}

#[tauri::command]
pub async fn set_setting(
    app: AppHandle,
    name: String,
    value: serde_json::Value,
) -> Result<SettingsDto, String> {
    let change = parse_change(&name, &value)?;
    blocking(move || {
        apply(&app, change)?;
        gather(&app)
    })
    .await
}

fn apply(app: &AppHandle, change: Change) -> Result<(), String> {
    let state = app.state::<AppState>();
    match change {
        Change::KeepWindowReady(on) => {
            update(&state, |settings| settings.keep_window_ready = on)?;
            if !on {
                // Turned off while the window sits hidden: free it now.
                window::drop_if_hidden(app);
            }
        }
        Change::GameHint(on) => {
            update(&state, |settings| settings.game_hint = on)?;
        }
        Change::StartWithWindows(on) => {
            let exe = std::env::current_exe().map_err(|error| error.to_string())?;
            autostart::set(on, &exe).map_err(|error| error.to_string())?;
        }
        Change::Language(language) => {
            update(&state, |settings| settings.language = language)?;
        }
        Change::OcrLanguages(requested) => {
            let installed = ocr::installed_languages().map_err(|error| error.to_string())?;
            let valid = valid_languages(&requested, &installed).ok_or("invalid")?;
            update(&state, |settings| {
                settings.ocr_languages = Some(valid.clone());
            })?;
            // The indexer swaps its workers between jobs.
            state.indexer.send(Control::Languages(valid));
        }
        Change::GameChoice { exe, choice } => {
            let settings = update(&state, |settings| settings.set_game_choice(&exe, choice))?;
            state.indexer.send(Control::Games(settings.game_overrides));
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn set_hotkey(app: AppHandle, label: String) -> Result<SettingsDto, String> {
    blocking(move || {
        let hotkey = parse_hotkey(&label).ok_or("invalid")?;
        // The old shortcut stays registered if the new one is taken.
        if !shortcut::set(&app, hotkey) {
            return Err("taken".to_owned());
        }
        gather(&app)
    })
    .await
}

/// Refuses the folder commands while `LAKTA_FOLDERS` sets the folders.
fn folders_editable(state: &AppState) -> Result<(), String> {
    if state.folders_from_env {
        Err("env".to_owned())
    } else {
        Ok(())
    }
}

/// The folder picker, owned by the Settings window.
fn pick(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let owner = app
        .get_webview_window(settings_window::LABEL)
        .and_then(|window| window.hwnd().ok())
        .map_or(0, |hwnd| hwnd.0 as isize);
    picker::pick_folder(owner).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn add_folder(app: AppHandle) -> Result<SettingsDto, String> {
    blocking(move || {
        folders_editable(&app.state::<AppState>())?;
        if let Some(path) = pick(&app)? {
            let state = app.state::<AppState>();
            let mut added = false;
            let settings = update(&state, |settings| {
                added = settings.add_watched(&state.default_folders, &path);
            })?;
            if added {
                send_scope(&state, &settings);
            }
        }
        gather(&app)
    })
    .await
}

#[tauri::command]
pub async fn remove_folder(app: AppHandle, path: String) -> Result<SettingsDto, String> {
    blocking(move || {
        let state = app.state::<AppState>();
        folders_editable(&state)?;
        let mut removed = false;
        let settings = update(&state, |settings| {
            removed = settings.remove_watched(&state.default_folders, Path::new(&path));
        })?;
        if removed {
            send_scope(&state, &settings);
        }
        gather(&app)
    })
    .await
}

#[tauri::command]
pub async fn skip_folder(app: AppHandle) -> Result<SettingsDto, String> {
    blocking(move || {
        folders_editable(&app.state::<AppState>())?;
        if let Some(path) = pick(&app)? {
            let state = app.state::<AppState>();
            let mut added = false;
            let settings = update(&state, |settings| added = settings.add_skipped(&path))?;
            if added {
                send_scope(&state, &settings);
            }
        }
        gather(&app)
    })
    .await
}

#[tauri::command]
pub async fn unskip_folder(app: AppHandle, path: String) -> Result<SettingsDto, String> {
    blocking(move || {
        let state = app.state::<AppState>();
        folders_editable(&state)?;
        let mut removed = false;
        let settings = update(&state, |settings| {
            removed = settings.remove_skipped(Path::new(&path));
        })?;
        if removed {
            send_scope(&state, &settings);
        }
        gather(&app)
    })
    .await
}

#[tauri::command]
pub async fn clear_index(app: AppHandle) -> Result<SettingsDto, String> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (done, answered) = channel();
        // The indexer removes the thumbnails too, once the index is cleared:
        // the request stays queued even if this stops waiting.
        state.indexer.send(Control::Clear(done, state.thumbs_dir()));
        answered
            .recv_timeout(CLEAR_WAIT)
            .map_err(clear_wait_error)?;
        gather(&app)
    })
    .await
}

/// What the window hears when the indexer hasn't answered: still at it
/// (`"clearing"`; it clears when it gets there), or gone.
fn clear_wait_error(error: RecvTimeoutError) -> String {
    match error {
        RecvTimeoutError::Timeout => "clearing".to_owned(),
        RecvTimeoutError::Disconnected => "the index could not be cleared".to_owned(),
    }
}

#[tauri::command]
pub async fn remove_from_search(state: tauri::State<'_, AppState>, id: i64) -> Result<(), String> {
    let removed = lock(&state.tagger)
        .remove_from_search(id)
        .map_err(|error| error.to_string())?;
    match removed {
        Some(_) => {
            // The id only, never the file's name.
            eprintln!("screenshot {id} removed from search");
            Ok(())
        }
        None => Err("missing".to_owned()),
    }
}

#[tauri::command]
pub async fn restart_app(app: AppHandle) -> Result<(), String> {
    app.restart()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn seen(exe: &str, app: &str) -> SeenApp {
        SeenApp {
            exe: exe.to_owned(),
            app: app.to_owned(),
        }
    }

    fn pair(tag: &str, name: &str) -> (String, String) {
        (tag.to_owned(), name.to_owned())
    }

    fn defaults() -> Vec<PathBuf> {
        vec![PathBuf::from(r"C:\Pictures\Screenshots")]
    }

    /// The reply for `settings` on a PC with English and Arabic OCR.
    fn reply(settings: &Settings, from_env: bool, seen: Vec<SeenApp>) -> SettingsDto {
        let defaults = defaults();
        let installed = [pair("en-US", "English"), pair("ar-SA", "Arabic")];
        let facts = Facts {
            settings,
            default_folders: &defaults,
            folders_from_env: from_env,
            hotkey_works: true,
            start_with_windows: false,
            installed: &installed,
            preferred: &["en-GB".to_owned()],
            seen,
            screenshots: 42,
            started_language_setting: "auto",
        };
        build(&facts, |path| path.starts_with(r"C:\"))
    }

    #[test]
    fn the_reply_has_the_shape_the_window_expects() {
        let settings = Settings::default();

        let json = serde_json::to_value(reply(&settings, false, Vec::new())).unwrap();

        assert_eq!(json["hotkey"], "Win+Shift+F");
        assert_eq!(json["hotkeyWorks"], true);
        assert_eq!(json["keepWindowReady"], true);
        assert_eq!(json["gameHint"], true);
        assert_eq!(json["startWithWindows"], false);
        assert_eq!(json["language"], "auto");
        assert_eq!(
            json["folders"],
            json!([{ "path": r"C:\Pictures\Screenshots", "found": true }])
        );
        assert_eq!(json["skipped"], json!([]));
        assert_eq!(json["foldersFromEnv"], false);
        assert_eq!(json["screenshots"], 42);
        assert_eq!(json["restartNeeded"], false);
        assert_eq!(json["games"], json!([]));
    }

    #[test]
    fn the_default_ocr_languages_are_on_and_the_others_off() {
        let json = serde_json::to_value(reply(&Settings::default(), false, Vec::new())).unwrap();

        assert_eq!(
            json["ocr"],
            json!([
                { "tag": "en-US", "name": "English", "on": true },
                { "tag": "ar-SA", "name": "Arabic", "on": false }
            ])
        );
    }

    #[test]
    fn a_saved_choice_of_ocr_languages_is_what_is_on() {
        let settings = Settings {
            ocr_languages: Some(vec!["ar-SA".to_owned()]),
            ..Settings::default()
        };

        let dto = reply(&settings, false, Vec::new());

        let on: Vec<bool> = dto.ocr.iter().map(|language| language.on).collect();
        assert_eq!(on, vec![false, true]);
    }

    #[test]
    fn folders_that_do_not_exist_are_flagged_and_skipped_ones_are_listed() {
        let mut settings = Settings::default();
        settings.add_watched(&defaults(), Path::new(r"E:\Old shots"));
        settings.add_skipped(Path::new(r"C:\Pictures\Screenshots\Work"));

        let dto = reply(&settings, false, Vec::new());

        let found: Vec<(&str, bool)> = dto
            .folders
            .iter()
            .map(|folder| (folder.path.as_str(), folder.found))
            .collect();
        assert_eq!(
            found,
            vec![(r"C:\Pictures\Screenshots", true), (r"E:\Old shots", false)]
        );
        assert_eq!(dto.skipped[0].path, r"C:\Pictures\Screenshots\Work");
    }

    #[test]
    fn folders_from_the_environment_are_shown_as_set_and_nothing_is_skipped() {
        let mut settings = Settings::default();
        settings.add_watched(&defaults(), Path::new(r"D:\Saved"));
        settings.add_skipped(Path::new(r"D:\Saved\Work"));

        let dto = reply(&settings, true, Vec::new());

        assert!(dto.folders_from_env);
        let shown: Vec<&str> = dto.folders.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(shown, vec![r"C:\Pictures\Screenshots"]);
        assert!(dto.skipped.is_empty());
    }

    #[test]
    fn the_games_are_the_apps_seen_with_their_choice_then_choices_for_unseen_apps() {
        let mut settings = Settings::default();
        settings.set_game_choice("arena.EXE", GameChoice::Game);
        settings.set_game_choice("zeta.exe", GameChoice::NotGame);
        settings.set_game_choice("alpha.exe", GameChoice::Game);

        let dto = reply(
            &settings,
            false,
            vec![seen("Arena.exe", "Arena"), seen("obs64.exe", "OBS Studio")],
        );

        let games: Vec<(&str, &str, &str)> = dto
            .games
            .iter()
            .map(|game| (game.exe.as_str(), game.app.as_str(), game.choice))
            .collect();
        assert_eq!(
            games,
            vec![
                ("Arena.exe", "Arena", "game"),
                ("obs64.exe", "OBS Studio", "auto"),
                ("alpha.exe", "alpha.exe", "game"),
                ("zeta.exe", "zeta.exe", "notGame"),
            ]
        );
    }

    #[test]
    fn a_language_changed_since_startup_needs_a_restart() {
        let settings = Settings {
            language: "ar".to_owned(),
            ..Settings::default()
        };

        assert!(reply(&settings, false, Vec::new()).restart_needed);
    }

    #[test]
    fn each_setting_the_window_sends_is_understood() {
        assert_eq!(
            parse_change("keepWindowReady", &json!(false)),
            Ok(Change::KeepWindowReady(false))
        );
        assert_eq!(
            parse_change("gameHint", &json!(true)),
            Ok(Change::GameHint(true))
        );
        assert_eq!(
            parse_change("startWithWindows", &json!(true)),
            Ok(Change::StartWithWindows(true))
        );
        assert_eq!(
            parse_change("language", &json!("ar")),
            Ok(Change::Language("ar".to_owned()))
        );
        assert_eq!(
            parse_change("ocrLanguages", &json!(["ar-SA", "en-US"])),
            Ok(Change::OcrLanguages(vec![
                "ar-SA".to_owned(),
                "en-US".to_owned()
            ]))
        );
        assert_eq!(
            parse_change(
                "gameChoice",
                &json!({ "exe": "Arena.exe", "choice": "notGame" })
            ),
            Ok(Change::GameChoice {
                exe: "Arena.exe".to_owned(),
                choice: GameChoice::NotGame
            })
        );
    }

    #[test]
    fn anything_else_is_invalid() {
        for (name, value) in [
            ("keepWindowReady", json!("yes")),
            ("language", json!("klingon")),
            ("ocrLanguages", json!([1, 2])),
            ("ocrLanguages", json!("en-US")),
            ("gameChoice", json!({ "exe": "", "choice": "game" })),
            ("gameChoice", json!({ "exe": "a.exe", "choice": "maybe" })),
            ("gameChoice", json!({ "choice": "game" })),
            ("hotkey", json!("Win+F")),
        ] {
            assert_eq!(
                parse_change(name, &value),
                Err("invalid".to_owned()),
                "{name} {value}"
            );
        }
    }

    #[test]
    fn only_installed_languages_are_accepted_in_the_spelling_windows_uses() {
        let installed = ["en-US".to_owned(), "ar-SA".to_owned()];
        let ask = |tags: &[&str]| {
            valid_languages(
                &tags.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>(),
                &installed,
            )
        };

        assert_eq!(
            ask(&["AR-sa", "fr-FR", "ar-SA"]),
            Some(vec!["ar-SA".to_owned()])
        );
        assert_eq!(ask(&["fr-FR"]), None);
        assert_eq!(ask(&[]), None);
    }

    #[test]
    fn a_clear_that_takes_long_is_reported_as_still_going() {
        assert_eq!(clear_wait_error(RecvTimeoutError::Timeout), "clearing");
        assert_eq!(
            clear_wait_error(RecvTimeoutError::Disconnected),
            "the index could not be cleared"
        );
    }

    #[test]
    fn clearing_removes_the_cached_thumbnails_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("lakta-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1-100.jpg"), b"x").unwrap();
        std::fs::write(dir.join("2-100.jpg"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();

        assert_eq!(remove_thumbnails(&dir), 2);

        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
        // A folder that isn't there is nothing to clear.
        assert_eq!(remove_thumbnails(&dir), 0);
    }
}
