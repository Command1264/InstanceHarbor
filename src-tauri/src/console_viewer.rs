//! One independent console window per workspace. Hosts still own each run's I/O.
use super::*;
use std::collections::HashMap;
use std::os::windows::io::OwnedHandle;
use std::sync::{mpsc, Arc, Mutex};

const TAB_LIMIT: usize = 64;
static OPEN: Mutex<()> = Mutex::new(());
/// Sent by the Manager on tray Quit and `app-exit` (#114). Anything else on the pipe is a tab.
const QUIT_REQUEST: &str = r#"{"quit":true}"#;
/// How long `console-open` waits for a starting viewer's window. The GUI's request to the
/// Manager ends after 3 seconds (`host_pipe::local_request`), and the Host probe and the
/// title come first, so this stays well below that.
const OPEN_WAIT: Duration = Duration::from_secs(2);
/// A viewer whose window page has not asked for tabs by then ends itself, so the next
/// `console-open` starts a new one instead of reaching a viewer without a window.
const STARTUP_DEADLINE: Duration = Duration::from_secs(20);

fn endpoint(root: &Path) -> Result<String> {
    let scope = content_revision::revision(root.to_string_lossy().to_lowercase().as_bytes())?;
    Ok(format!(r"\\.\pipe\instanceharbor-viewer-{scope}"))
}

/// A viewer that cannot find the WebView2 Runtime ends with this code instead of showing the
/// GUI's dialog (#170), so `console-open` can say what to install. Reads "IHW2".
pub const VIEWER_WEBVIEW2_MISSING_EXIT: u32 = 0x4948_5732;

/// The session mutex a running viewer holds for its workspace.
fn lease_name(pipe: &str) -> Result<String> {
    Ok(format!(r"Local\{}", pipe.rsplit('\\').next().ok_or("InvalidConsolePipe")?))
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Tab {
    name: String,
    run: String,
    title: String,
    language: presentation::DisplayLanguage,
    #[serde(default)]
    version: u64,
}

#[derive(Default)]
struct Tabs {
    open: HashMap<String, Tab>,
    pending: Vec<Tab>,
    version: u64,
    closing: bool,
    /// The window's page has asked for tabs at least once, so the window exists and its
    /// page runs. Until then a tab only waits in `pending`.
    ready: bool,
}

impl Tabs {
    /// Queues the tab; `Ok(ready)` says whether the window's page is already taking tabs.
    fn open(&mut self, mut tab: Tab) -> Result<bool> {
        if self.closing {
            return Err("ConsoleViewerClosing".into());
        }
        if !instance_name(&tab.name) || !token(&tab.run) || tab.title.trim().is_empty()
            || tab.title.chars().count() > 1024 || tab.title.chars().any(char::is_control) {
            return Err("InvalidConsoleRequest".into());
        }
        if self.open.len() >= TAB_LIMIT && !self.open.contains_key(&tab.run) {
            return Err("ConsoleTabLimit".into());
        }
        self.version += 1;
        tab.version = self.version;
        self.open.insert(tab.run.clone(), tab.clone());
        self.pending.retain(|pending| pending.run != tab.run);
        self.pending.push(tab);
        Ok(self.ready)
    }

    /// The window's page polls this; its first poll shows that the window came up.
    fn take_pending(&mut self) -> Vec<Tab> {
        self.ready = true;
        std::mem::take(&mut self.pending)
    }

    // A later open request wins over a close sent by the renderer before it saw
    // that request. `(removed, viewer exits)`; once the last tab is gone, no tab opens.
    fn close(&mut self, run: &str, version: u64) -> (bool, bool) {
        if self.open.get(run).is_none_or(|tab| tab.version != version) {
            return (false, false);
        }
        self.open.remove(run);
        self.closing = self.open.is_empty();
        (true, self.closing)
    }

    /// Tray Quit: the viewer ends with its tabs. Their servers keep running in their Hosts.
    fn quit(&mut self) {
        self.closing = true;
        self.open.clear();
        self.pending.clear();
    }
}

/// One request on the viewer pipe. The pipe only accepts `ihctl.exe` of this installation.
fn respond(tabs: &Mutex<Tabs>, exit: &mpsc::Sender<()>, request: &str) -> String {
    let result = (|| {
        let mut tabs = tabs.lock().map_err(fail)?;
        if request == QUIT_REQUEST {
            tabs.quit();
            return exit.send(()).map_err(fail).map(|_| None);
        }
        tabs.open(serde_json::from_str(request).map_err(|_| "InvalidConsoleRequest")?).map(Some)
    })();
    match result {
        Ok(None) => json!({"ok":true}).to_string(),
        Ok(Some(ready)) => json!({"ok":true,"ready":ready}).to_string(),
        Err(error) => json!({"error":error}).to_string(),
    }
}

pub struct ConsoleViewer {
    root: PathBuf,
    tabs: Arc<Mutex<Tabs>>,
    quit: Mutex<Option<mpsc::Receiver<()>>>,
    _lease: OwnedHandle,
}

impl ConsoleViewer {
    pub fn start(workspace: &str) -> Result<Option<Self>> {
        let root = safe_directory(Path::new(workspace))?;
        let pipe = endpoint(&root)?;
        let Some(lease) = gui_singleton::acquire_named(&lease_name(&pipe)?).map_err(fail)? else {
            return Ok(None);
        };
        let expected = [std::env::current_exe()
            .map_err(fail)?
            .with_file_name("ihctl.exe")
            .canonicalize()
            .map_err(fail)?];
        let tabs = Arc::new(Mutex::new(Tabs::default()));
        let receiver = Arc::clone(&tabs);
        let (ready, started) = mpsc::sync_channel(1);
        let (quit, quit_requested) = mpsc::channel();
        thread::spawn(move || {
            let result = host_pipe::serve_local(
                &pipe,
                &expected,
                || ready.send(()).map_err(io::Error::other),
                |request| respond(&receiver, &quit, request),
            );
            if let Err(error) = result {
                eprintln!("Native console viewer pipe: {error}");
            }
        });
        started
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "ConsoleViewerUnavailable")?;
        Ok(Some(Self {
            root,
            tabs,
            quit: Mutex::new(Some(quit_requested)),
            _lease: lease,
        }))
    }

    /// Receives once when the Manager quits (tray Quit or `app-exit`); the viewer then exits.
    pub fn quit_requests(&self) -> Result<mpsc::Receiver<()>> {
        self.quit.lock().map_err(fail)?.take().ok_or_else(|| "ConsoleViewerQuitTaken".into())
    }

    pub fn pending(&self) -> Result<Vec<Tab>> {
        Ok(self.tabs.lock().map_err(fail)?.take_pending())
    }

    /// Waits up to the startup deadline for the window's page. `false` means the viewer
    /// has no working window and must end (it was never offered to the user).
    pub fn startup_deadline(&self) -> impl FnOnce() -> bool + Send + 'static {
        let tabs = Arc::clone(&self.tabs);
        move || {
            let until = Instant::now() + STARTUP_DEADLINE;
            while Instant::now() < until {
                if tabs.lock().is_ok_and(|tabs| tabs.ready) {
                    return true;
                }
                thread::sleep(Duration::from_millis(100));
            }
            tabs.lock().is_ok_and(|tabs| tabs.ready)
        }
    }

    pub fn title(&self, run: &str) -> Result<String> {
        self.tabs.lock().map_err(fail)?.open.get(run)
            .map(|tab| tab.title.clone()).ok_or_else(|| "ConsoleTabClosed".into())
    }

    pub fn request(&self, run: &str, request: native_console::Request) -> Result<Value> {
        if matches!(request, native_console::Request::Probe) {
            return Err("InvalidConsoleRequest".into());
        }
        let tab = self
            .tabs
            .lock()
            .map_err(fail)?
            .open
            .get(run)
            .cloned()
            .ok_or("ConsoleTabClosed")?;
        native_console::call(&self.root, &tab.name, run, request)
    }

    /// `(removed, viewer exits)`. The final close and acceptance of new opens share this lock.
    pub fn close(&self, run: &str, version: u64) -> Result<(bool, bool)> {
        Ok(self.tabs.lock().map_err(fail)?.close(run, version))
    }
}

/// Called by the Manager on tray Quit and `app-exit`: asks this workspace's console viewer
/// to exit. `Ok(false)` when no viewer runs. Only the viewer process ends; each server's
/// Host owns its console and keeps running. The console-window fallback tier belongs to the
/// Host and is never touched: closing it would end the server.
pub(super) fn quit(root: &Path) -> Result<bool> {
    let pipe = endpoint(root)?;
    let lease = lease_name(&pipe)?;
    if !gui_singleton::exists_named(&lease).map_err(fail)? {
        return Ok(false);
    }
    let gui = std::env::current_exe()
        .map_err(fail)?
        .with_file_name(crate::desktop_channel::GUI_EXECUTABLE)
        .canonicalize()
        .map_err(fail)?;
    // The pipe has one instance; it is briefly busy while it serves another request.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match host_pipe::local_request_executable(&pipe, &gui, QUIT_REQUEST) {
            Ok((_, reply)) => {
                let reply: Value = serde_json::from_str(&reply).map_err(fail)?;
                return if reply["ok"] == true {
                    Ok(true)
                } else {
                    Err(reply["error"].as_str().unwrap_or("ConsoleResultUnconfirmed").into())
                };
            }
            Err(error) if error == "ManagerPipeUnavailable" && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            // The viewer ended between the lease check and the request.
            Err(error) if error == "ManagerPipeUnavailable" => {
                return if gui_singleton::exists_named(&lease).map_err(fail)? {
                    Err("ConsoleViewerUnavailable".into())
                } else {
                    Ok(false)
                };
            }
            Err(error) => return Err(error),
        }
    }
}

/// Windows refused to start the viewer, typically antivirus or an AppLocker policy.
fn launch_failed(error: String) -> String {
    format!("ConsoleViewerLaunchFailed ({error})")
}

pub(super) fn open(root: &Path, name: &str, run: &str) -> Result<Value> {
    native_console::call(root, name, run, native_console::Request::Probe)?;
    let (title, language) = match presentation::console_appearance(root, name, run) {
        Ok(appearance) => appearance,
        Err(error) if error == "ConsoleRunChanged" => return Err(error),
        Err(error) => {
            eprintln!("Console title unavailable: {error}");
            (name.into(), presentation::DisplayLanguage::default())
        }
    };
    let gui = std::env::current_exe()
        .map_err(fail)?
        .with_file_name(crate::desktop_channel::GUI_EXECUTABLE)
        .canonicalize()
        .map_err(fail)?;
    let pipe = endpoint(root)?;
    let frame = serde_json::to_string(&Tab {
        name: name.into(),
        run: run.into(),
        title,
        language,
        version: 0,
    })
    .map_err(fail)?;
    let lease = lease_name(&pipe)?;
    let _opening = OPEN.lock().map_err(fail)?;
    let pid = connect(
        OPEN_WAIT,
        || host_pipe::local_request_executable(&pipe, &gui, &frame),
        || gui_singleton::exists_named(&lease).map_err(fail),
        || launch_detached_process(&gui, root, "native-console").map_err(launch_failed),
        process_exit_code,
    )?;
    Ok(json!({"run":run, "viewerPid":pid}))
}

/// One `console-open` against the viewer pipe; `Ok` is the viewer's process id. It starts at
/// most one viewer (#170): a viewer that ends at once is reported, not started again, and a
/// viewer that still holds the lease (closing, or its pipe busy with another request) is
/// awaited instead of joined by a second one.
fn connect<P>(
    wait: Duration,
    mut request: impl FnMut() -> Result<(u32, String)>,
    mut viewer_running: impl FnMut() -> Result<bool>,
    mut launch: impl FnMut() -> Result<P>,
    mut exit_code: impl FnMut(&P) -> Result<Option<u32>>,
) -> Result<u32> {
    let deadline = Instant::now() + wait;
    let mut launched = None;
    // A viewer answered but its window was not up yet; the tab waits there.
    let mut queued = false;
    loop {
        match request() {
            Ok((pid, reply)) => {
                let reply: Value = serde_json::from_str(&reply).map_err(fail)?;
                // `ready` is missing only from viewers older than this check.
                if reply["ok"] == true && reply["ready"] != false {
                    return Ok(pid);
                }
                if reply["ok"] == true {
                    queued = true;
                } else {
                    let error = reply["error"]
                        .as_str()
                        .unwrap_or("ConsoleResultUnconfirmed");
                    if error != "ConsoleViewerClosing" {
                        return Err(error.into());
                    }
                }
            }
            Err(error) if error == "ManagerPipeUnavailable" => match &launched {
                None => {
                    if !viewer_running()? {
                        launched = Some(launch()?);
                    }
                }
                // 0: another viewer took the lease first; its pipe answers soon.
                Some(process) => match exit_code(process)? {
                    Some(VIEWER_WEBVIEW2_MISSING_EXIT) => return Err("ConsoleViewerWebView2Missing".into()),
                    Some(code) if code != 0 => return Err("ConsoleViewerUnavailable".into()),
                    _ => {}
                },
            },
            Err(error) => return Err(error),
        }
        if Instant::now() >= deadline {
            // Not shown yet: the GUI says so instead of reporting an open window.
            return Err(if queued { "ConsoleViewerStarting" } else { "ConsoleViewerUnavailable" }.into());
        }
        thread::sleep(Duration::from_millis(35));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(run: &str) -> Tab {
        Tab {
            name: "alpha".into(),
            run: run.into(),
            title: "alpha".into(),
            language: presentation::DisplayLanguage::default(),
            version: 0,
        }
    }

    fn ready() -> Tabs {
        let mut tabs = Tabs::default();
        tabs.take_pending();
        tabs
    }

    fn opened(tabs: &mut Tabs, run: &str) -> u64 {
        tabs.open(tab(run)).unwrap();
        tabs.open[run].version
    }

    #[test]
    fn a_tab_is_not_reported_shown_until_the_window_page_takes_tabs() {
        // A viewer whose window never came up must not report the tab as shown (the bug:
        // console-open succeeded while the viewer had no window).
        let mut tabs = Tabs::default();
        assert_eq!(tabs.open(tab("run-1")), Ok(false), "queued, window not up yet");
        assert_eq!(tabs.take_pending().len(), 1, "the page's first poll takes the queued tab");
        assert_eq!(tabs.open(tab("run-2")), Ok(true));
    }

    #[test]
    fn a_viewer_that_windows_refuses_to_start_is_reported_with_its_own_code() {
        // Antivirus or AppLocker can refuse CreateProcess; the GUI translates the code and
        // the Windows detail stays for the report.
        assert_eq!(
            launch_failed("Access is denied. (os error 5)".into()),
            "ConsoleViewerLaunchFailed (Access is denied. (os error 5))"
        );
        let source = include_str!("console_viewer.rs");
        assert!(source.contains(r#"launch_detached_process(&gui, root, "native-console").map_err(launch_failed)"#));
    }

    /// One `console-open` against a pipe that never answers. Returns the result and how
    /// many viewers it started.
    fn unanswered(
        wait: Duration,
        mut running: impl FnMut() -> bool,
        mut exit_code: impl FnMut() -> Option<u32>,
    ) -> (Result<u32>, usize) {
        let launches = std::cell::Cell::new(0);
        let result = connect(
            wait,
            || Err("ManagerPipeUnavailable".into()),
            || Ok(running()),
            || {
                launches.set(launches.get() + 1);
                Ok(())
            },
            |_: &()| Ok(exit_code()),
        );
        (result, launches.get())
    }

    #[test]
    fn a_viewer_without_webview2_is_reported_and_started_only_once() {
        // #170: each click used to leave one or two viewers waiting on a WebView2 dialog.
        let (result, launches) = unanswered(OPEN_WAIT, || false, || Some(VIEWER_WEBVIEW2_MISSING_EXIT));
        assert_eq!(result.unwrap_err(), "ConsoleViewerWebView2Missing");
        assert_eq!(launches, 1);
    }

    #[test]
    fn a_console_open_starts_at_most_one_viewer() {
        // A viewer that neither answers nor ends within the wait is not started again.
        let (result, launches) = unanswered(OPEN_WAIT + Duration::from_millis(300), || false, || None);
        assert_eq!(result.unwrap_err(), "ConsoleViewerUnavailable");
        assert_eq!(launches, 1);
        // A viewer that ends at once with another failure is reported, not restarted.
        let started = Instant::now();
        let (result, launches) = unanswered(OPEN_WAIT, || false, || Some(1));
        assert_eq!(result.unwrap_err(), "ConsoleViewerUnavailable");
        assert_eq!(launches, 1);
        assert!(started.elapsed() < OPEN_WAIT, "reported without waiting for the deadline");
    }

    #[test]
    fn a_closing_viewer_that_still_holds_the_lease_is_awaited_before_starting_one() {
        let mut checks = 0;
        let (result, launches) = unanswered(Duration::from_millis(500), || {
            checks += 1;
            checks <= 3
        }, || None);
        assert_eq!(result.unwrap_err(), "ConsoleViewerUnavailable");
        assert_eq!(launches, 1, "started once the lease was released");
        let (_, launches) = unanswered(Duration::from_millis(300), || true, || None);
        assert_eq!(launches, 0, "a running viewer whose pipe is busy is not started again");
    }

    #[test]
    fn a_started_viewer_that_answers_reports_its_process() {
        let answered = std::cell::Cell::new(false);
        let result = connect(
            OPEN_WAIT,
            || if answered.get() {
                Ok((42, json!({"ok":true,"ready":true}).to_string()))
            } else {
                Err("ManagerPipeUnavailable".into())
            },
            || Ok(false),
            || {
                answered.set(true);
                Ok(())
            },
            |_: &()| Ok(None),
        );
        assert_eq!(result, Ok(42));
    }

    #[test]
    fn the_pipe_reply_says_whether_the_window_is_up() {
        let tabs = Mutex::new(Tabs::default());
        let (exit, _requested) = mpsc::channel();
        let open = serde_json::to_string(&tab("run-1")).unwrap();
        assert_eq!(respond(&tabs, &exit, &open), json!({"ok":true,"ready":false}).to_string());
        tabs.lock().unwrap().take_pending();
        assert_eq!(respond(&tabs, &exit, &open), json!({"ok":true,"ready":true}).to_string());
    }

    #[test]
    fn closing_the_last_tab_ends_the_viewer_and_refuses_later_opens() {
        let mut tabs = ready();
        let first = opened(&mut tabs, "run-1");
        let second = opened(&mut tabs, "run-2");
        assert_eq!(tabs.close("run-1", first), (true, false), "another tab is still open");
        assert_eq!(tabs.close("run-2", second), (true, true), "the last tab ends the viewer");
        // console_viewer::open launches a new viewer when it sees this error.
        assert_eq!(tabs.open(tab("run-3")).unwrap_err(), "ConsoleViewerClosing");
    }

    #[test]
    fn a_close_sent_before_the_tab_was_opened_again_keeps_it() {
        let mut tabs = ready();
        let old = opened(&mut tabs, "run-1");
        let reopened = opened(&mut tabs, "run-1");
        assert_eq!(tabs.close("run-1", old), (false, false));
        assert!(!tabs.closing);
        assert_eq!(tabs.close("run-unknown", 1), (false, false));
        assert_eq!(tabs.close("run-1", reopened), (true, true));
    }

    #[test]
    fn quit_request_ends_the_viewer_even_with_tabs_open() {
        let tabs = Mutex::new(ready());
        let (exit, requested) = mpsc::channel();
        let open = serde_json::to_string(&tab("run-1")).unwrap();
        assert_eq!(respond(&tabs, &exit, &open), json!({"ok":true,"ready":true}).to_string());
        assert!(requested.try_recv().is_err(), "opening a tab does not end the viewer");
        assert_eq!(respond(&tabs, &exit, QUIT_REQUEST), json!({"ok":true}).to_string());
        assert!(requested.try_recv().is_ok(), "the viewer was asked to exit");
        // A console-open racing the quit gets the error that makes it start a new viewer.
        assert_eq!(respond(&tabs, &exit, &open), json!({"error":"ConsoleViewerClosing"}).to_string());
        assert!(tabs.lock().unwrap().open.is_empty());
    }

    #[test]
    fn malformed_requests_are_rejected_without_ending_the_viewer() {
        let tabs = Mutex::new(Tabs::default());
        let (exit, requested) = mpsc::channel();
        for request in [r#"{"quit":false}"#, r#""quit""#, "{", r#"{"quit":true,"x":1}"#] {
            assert!(respond(&tabs, &exit, request).contains("error"), "{request}");
        }
        assert!(requested.try_recv().is_err());
        assert!(!tabs.lock().unwrap().closing);
    }
}
