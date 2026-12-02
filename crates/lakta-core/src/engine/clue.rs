//! The app clue: which app and window title were in front when a screenshot
//! was taken. The tracker feeds `WindowEvent`s in; the engine asks which
//! window was in front at a past moment.

use std::collections::VecDeque;

use crate::normalize::normalize;

/// How far back the history reaches, in milliseconds.
pub(super) const HISTORY_MS: i64 = 10 * 60 * 1000;
/// The most windows kept, however fast they change.
const HISTORY_MAX: usize = 300;

/// The foreground window changed, or its title did (a browser tab switch
/// only changes the title).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowEvent {
    /// When it happened, in Unix milliseconds on the wall clock.
    pub at: i64,
    /// The exe's file name, such as `chrome.exe`.
    pub exe: String,
    /// The app's friendly name, such as `Google Chrome`.
    pub app: String,
    /// The window title.
    pub title: String,
    /// The window class, which tells the shell's windows from real ones.
    pub class: String,
    /// The window's process id, which a game session lives and dies with.
    pub pid: u32,
    /// The window covers its whole monitor, or Windows says a fullscreen
    /// game or "busy" app is running. Worked out by the tracker.
    pub fullscreen: bool,
}

/// What was in front: stored with a screenshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Clue {
    pub app: String,
    pub exe: String,
    /// `None` for a private window, or one with no title.
    pub title: Option<String>,
}

/// Windows that never count as "the app the screenshot is of": the tools
/// that take it, and the shell around it. Add a row to ignore another one.
/// Exe names are compared without regard to case.
const IGNORED_EXES: [&str; 12] = [
    "SnippingTool.exe",
    "ScreenClippingHost.exe",
    "ScreenSketch.exe",
    "GameBar.exe",
    "GameBarFTServer.exe",
    "ShellExperienceHost.exe",
    "StartMenuExperienceHost.exe",
    "SearchHost.exe",
    "SearchApp.exe",
    "LockApp.exe",
    "TextInputHost.exe",
    "lakta-app.exe",
];

/// Explorer draws the desktop and taskbar too, so it is ignored only for
/// those window classes: a folder window is a real app.
const SHELL_CLASSES: [&str; 6] = [
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Progman",
    "WorkerW",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

/// Title fragments of private browsing windows, whose titles are never
/// stored. Best-effort: a browser or language missing here leaks its title.
/// To cover another one, add its wording; matching ignores case and Arabic
/// spelling variants (it goes through `normalize`).
const PRIVATE_MARKERS: [&str; 8] = [
    "Incognito",
    "InPrivate",
    "Private Browsing",
    "Private browsing",
    "Private Window",
    "التصفح المتخفي",
    "التصفح الخاص",
    "نافذة خاصة",
];

/// The snipping tools. When one comes to the front a snip is starting
/// (Win+Shift+S shows its overlay first), so the screenshot is of the window
/// that was in front just before.
const SNIP_TOOLS: [&str; 3] = [
    "SnippingTool.exe",
    "ScreenClippingHost.exe",
    "ScreenSketch.exe",
];

/// How long a snip may take, from the overlay coming up to the file being
/// saved: time to draw the rectangle, or a delayed snip.
const SNIP_MS: i64 = 60_000;

fn is_snip_tool(event: &WindowEvent) -> bool {
    SNIP_TOOLS
        .iter()
        .any(|exe| exe.eq_ignore_ascii_case(&event.exe))
}

/// Whether screenshots of this exe are never "of an app": Lakta itself, the
/// shell and the screenshot tools.
pub(super) fn is_ignored_exe(exe: &str) -> bool {
    exe.eq_ignore_ascii_case("explorer.exe")
        || IGNORED_EXES
            .iter()
            .any(|ignored| ignored.eq_ignore_ascii_case(exe))
}

pub(super) fn is_ignored(event: &WindowEvent) -> bool {
    if IGNORED_EXES
        .iter()
        .any(|exe| exe.eq_ignore_ascii_case(&event.exe))
    {
        return true;
    }
    event.exe.eq_ignore_ascii_case("explorer.exe")
        && SHELL_CLASSES
            .iter()
            .any(|class| class.eq_ignore_ascii_case(&event.class))
}

fn is_private(title: &str) -> bool {
    let title = normalize(title);
    PRIVATE_MARKERS
        .iter()
        .any(|marker| title.contains(&normalize(marker)))
}

/// The recent windows that came to the front, oldest first.
#[derive(Default)]
pub(super) struct History {
    events: VecDeque<WindowEvent>,
    /// When a snipping tool came to the front, oldest first.
    snips: VecDeque<i64>,
}

impl History {
    /// Records `event`. Windows on the ignore list are not kept, because no
    /// clue is ever taken from them; a snipping tool only leaves the time.
    pub fn push(&mut self, event: WindowEvent) {
        if is_snip_tool(&event) {
            self.snips.push_back(event.at);
            while self
                .snips
                .front()
                .is_some_and(|&snip| snip < event.at - SNIP_MS)
            {
                self.snips.pop_front();
            }
        }
        if is_ignored(&event) {
            return;
        }
        let cutoff = event.at - HISTORY_MS;
        self.events.push_back(event);
        // Keep one window from before the cutoff: it is still in front for
        // whoever has been looking at it for longer than the history reaches.
        while self.events.len() > HISTORY_MAX
            || self.events.get(1).is_some_and(|second| second.at <= cutoff)
        {
            self.events.pop_front();
        }
    }

    /// The clue for a screenshot saved at `at`: the last window that came to
    /// the front at or before it, with its title as it was then. If a snip
    /// started shortly before, it's the window in front when the snip began
    /// instead: Snipping Tool saves the file a little after the snip, and a
    /// quick Alt+Tab in between would otherwise win.
    pub fn clue_at(&self, at: i64) -> Option<Clue> {
        let snip = self
            .snips
            .iter()
            .rev()
            .find(|&&snip| snip <= at && at - snip <= SNIP_MS);
        let at = snip.map_or(at, |&snip| snip - 1);
        let event = self.events.iter().rev().find(|event| event.at <= at)?;
        let title = (!event.title.trim().is_empty() && !is_private(&event.title))
            .then(|| event.title.clone());
        Some(Clue {
            app: event.app.clone(),
            exe: event.exe.clone(),
            title,
        })
    }
}

/// The text searched under "app": the friendly name and the exe's stem, so
/// `valorant` finds `VALORANT-Win64-Shipping.exe` and `chrome` finds Google
/// Chrome.
pub(super) fn searchable_app(app: &str, exe: &str) -> String {
    let stem = exe.rsplit_once('.').map_or(exe, |(stem, _)| stem);
    let (app, stem) = (normalize(app), normalize(stem));
    if app == stem || stem.is_empty() {
        app
    } else {
        format!("{app} {stem}")
    }
}
