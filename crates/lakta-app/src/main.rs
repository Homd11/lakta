//! The Lakta tray app: a tray icon, a global shortcut, and a search window
//! over the index that a background thread keeps current.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod config;
mod indexer;
mod notices;
mod placement;
mod progress;
mod protocol;
mod quicktag;
mod review;
mod route;
mod settings;
mod shortcut;
mod state;
mod strings;
mod tray;
mod window;

use std::sync::Mutex;

use lakta_core::engine::{Searcher, Tagger};
use lakta_windows::system::{self, WindowsClock};
use lakta_windows::{hint, hotkey, ocr};
use tauri::{Emitter, Manager, RunEvent};

use crate::progress::StatusDto;
use crate::settings::Settings;
use crate::state::{AppState, Shortcut, lock};
use crate::strings::Strings;

fn main() {
    let pictures = protocol::Pool::new();
    let app = tauri::Builder::default()
        // A second launch shows the first instance's window and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            window::show_soon(app);
        }))
        .register_asynchronous_uri_scheme_protocol("lakta", move |context, request, responder| {
            let app = context.app_handle().clone();
            let path = request.uri().path().to_owned();
            pictures.run(move || responder.respond(protocol::serve(&app, &path)));
        })
        .invoke_handler(tauri::generate_handler![
            commands::init,
            commands::status,
            commands::recent,
            commands::search,
            commands::marks,
            commands::text,
            commands::resume_indexing,
            commands::dismiss_notice,
            commands::open_language_settings,
            commands::hide_window,
            commands::copy_image,
            commands::copy_text,
            commands::open_file,
            commands::reveal_file,
            commands::add_tag,
            commands::remove_tag,
            commands::tag_suggestions,
            commands::review_session,
            commands::finish_review,
            commands::quick_tag,
            commands::close_quick_tag,
            commands::search_instead,
        ])
        .setup(|app| setup(app).map_err(Into::into))
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(error) => {
            eprintln!("Lakta could not start: {error}");
            std::process::exit(1);
        }
    };
    app.run(|_app, event| {
        // Closing the search window must not end the app: it lives in the tray.
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = event
        {
            api.prevent_exit();
        }
    });
}

fn setup(app: &mut tauri::App) -> Result<(), String> {
    let handle = app.handle().clone();
    let data_dir = config::data_dir()?;
    std::fs::create_dir_all(&data_dir)
        .map_err(|error| format!("{}: {error}", data_dir.display()))?;
    let settings = Settings::load(&data_dir.join("settings.json"));
    let folders = config::watched_folders();

    // The indexing thread creates the database, so the searchers (which only
    // read) are opened after it reports ready.
    let publisher = handle.clone();
    let opener = handle.clone();
    let spotter = handle.clone();
    let overrides = settings.game_overrides.clone();
    let started = indexer::start(
        data_dir.join("lakta.db"),
        folders.clone(),
        overrides,
        move |status| {
            if let Some(state) = publisher.try_state::<AppState>() {
                *lock(&state.status) = status.clone();
            }
            tray::update(&publisher, &status);
            let _ = publisher.emit_to("main", "status", &status);
        },
        move |id| review::open_soon(&opener, Some(id), false),
        move |id| quicktag::taken_in_game(&spotter, id),
    )?;
    let open =
        || Searcher::open(&data_dir.join("lakta.db"), WindowsClock).map_err(|e| e.to_string());

    // Windows Runtime calls initialise COM on the calling thread as
    // multithreaded, which would make the main thread's window creation
    // (OLE, single-threaded) panic. So ask from a thread of its own.
    let language = std::thread::spawn(ocr::preferred_languages)
        .join()
        .ok()
        .and_then(Result::ok)
        .and_then(|tags| tags.into_iter().next())
        .unwrap_or_else(|| "en-US".to_owned());
    app.manage(AppState {
        searcher: Mutex::new(open()?),
        picture_searcher: Mutex::new(open()?),
        tagger: Mutex::new(Tagger::open(&data_dir.join("lakta.db")).map_err(|e| e.to_string())?),
        strings: Strings::for_language(&language),
        language,
        status: Mutex::new(StatusDto::idle()),
        indexer: started.handle,
        folders,
        no_ocr: started.no_ocr,
        windows_build: system::windows_build().unwrap_or(u32::MAX),
        shortcut: Mutex::new(Shortcut::default()),
        shown_at: Mutex::new(None),
        last_shot: Mutex::new(None),
        quick_shot: Mutex::new(None),
        quick_return: Mutex::new(0),
        hint: hint::Hint::new(),
        settings: Mutex::new(settings),
        data_dir,
    });

    let wanted = lock(&handle.state::<AppState>().settings).hotkey();
    let registered = shortcut::register(&handle, wanted);
    tray::build(&handle, &handle.state::<AppState>()).map_err(|error| error.to_string())?;
    if !registered {
        eprintln!(
            "The shortcut {} is taken by another app.",
            hotkey::Hotkey::label(&wanted)
        );
        // Pressing a shortcut that does nothing tells the user nothing, so
        // open the window once: its notice says what happened and points to
        // the tray menu, where another shortcut can be picked.
        window::show_soon(&handle);
    }

    let pruner = handle.clone();
    std::thread::spawn(move || protocol::prune_orphans(&pruner));
    Ok(())
}
