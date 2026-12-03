//! SB Viewer: a minimal, read-only desktop viewer for SilverBullet spaces.
//!
//! It bundles the MIT-licensed SilverBullet server as a sidecar, runs it in
//! `silverbullet publish <folder>` mode (public, read-only, no accounts,
//! writes nothing to disk) on 127.0.0.1, and shows it in a native webview.

// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

const HOST: &str = "127.0.0.1";

/// The running server, if any. `generation` lets a stale child's exit event
/// recognise that it has been superseded by a newer one.
#[derive(Default)]
struct Server {
    child: Option<Child>,
    generation: u64,
    /// Origin (`http://127.0.0.1:<port>`) the webview may navigate within.
    origin: Option<String>,
}

type Shared = Arc<Mutex<Server>>;

fn main() {
    // WebKitGTK's DMA-BUF renderer shows a blank window on many GPU/driver
    // combinations ("Failed to create GBM buffer"). Opt out unless the user
    // chose otherwise.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }

    let server: Shared = Arc::default();
    tie_children_to_this_process(server.clone());

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(server.clone())
        .menu(build_menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => pick_folder(app),
            // Our own Quit: the predefined one is unsupported (disabled) on Linux.
            "quit" => app.exit(0),
            "reload" => {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.eval("location.reload()");
                }
            }
            "back" => eval_main(app, "history.back()"),
            "forward" => eval_main(app, "history.forward()"),
            _ => {}
        })
        .setup(move |app| {
            let window = create_window(app.handle(), server.clone())?;
            if std::env::var_os("SB_VIEWER_DEBUG").is_some() {
                enable_debugging(&window);
            }
            match initial_folder(app.handle()) {
                Some(folder) => open_space(app.handle(), folder),
                None => pick_folder(app.handle()),
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building SB Viewer");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            stop_server(app);
        }
    });
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let open = MenuItem::with_id(app, "open", "Open Space…", true, Some("CmdOrCtrl+O"))?;
    let reload = MenuItem::with_id(app, "reload", "Reload", true, Some("CmdOrCtrl+R"))?;
    let back = MenuItem::with_id(app, "back", "Back", true, Some("Alt+Left"))?;
    let forward = MenuItem::with_id(app, "forward", "Forward", true, Some("Alt+Right"))?;
    // On macOS, Quit lives in the app menu (below); elsewhere in File.
    let file = if cfg!(target_os = "macos") {
        Submenu::with_items(app, "File", true, &[&open])?
    } else {
        let quit = MenuItem::with_id(app, "quit", "Quit", true, Some("CmdOrCtrl+Q"))?;
        Submenu::with_items(app, "File", true, &[&open, &PredefinedMenuItem::separator(app)?, &quit])?
    };
    // Standard edit items so copy/select-all shortcuts work on macOS.
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[&PredefinedMenuItem::copy(app, None)?, &PredefinedMenuItem::select_all(app, None)?],
    )?;
    let view = Submenu::with_items(app, "View", true, &[&reload, &back, &forward])?;
    #[cfg(target_os = "macos")]
    {
        let app_menu = Submenu::with_items(
            app,
            "SB Viewer",
            true,
            &[&PredefinedMenuItem::about(app, None, None)?, &PredefinedMenuItem::quit(app, None)?],
        )?;
        return Menu::with_items(app, &[&app_menu, &file, &edit, &view]);
    }
    #[allow(unreachable_code)]
    Menu::with_items(app, &[&file, &edit, &view])
}

fn create_window(app: &AppHandle, server: Shared) -> tauri::Result<WebviewWindow> {
    let nav_server = server.clone();
    let nav_app = app.clone();
    let popup_app = app.clone();
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()));
    // An AppImage bundles its own WebKitGTK, and different AppImages (or
    // the .deb, which uses the system's) bundle different versions. An older
    // WebKit can't open IndexedDB files a newer one wrote ("Unable to
    // establish IDB database file"), and the SilverBullet client then fails
    // to boot. So an AppImage keeps its browser data in a folder per WebKit
    // version. (It only holds the client's cache and UI preferences.)
    #[cfg(target_os = "linux")]
    if std::env::var_os("APPIMAGE").is_some() {
        if let Ok(dir) = app.path().app_local_data_dir() {
            builder = builder.data_directory(dir.join(format!("appimage-webkit-{}", webkit_version())));
        }
    }
    builder
        .title("SB Viewer")
        .inner_size(1200.0, 850.0)
        .min_inner_size(400.0, 300.0)
        // Works around WebKit clamping the scroll position when CodeMirror
        // briefly lays out without a tall widget (see scroll_guard.js).
        .initialization_script(include_str!("scroll_guard.js"))
        // Keep navigation inside the local server; send everything else to
        // the system browser.
        .on_navigation(move |url| {
            if is_internal(url, &nav_server) {
                true
            } else {
                let _ = nav_app.opener().open_url(url.as_str(), None::<&str>);
                false
            }
        })
        // `target=_blank` links and window.open(): open externally.
        .on_new_window(move |url, _features| {
            let _ = popup_app.opener().open_url(url.as_str(), None::<&str>);
            tauri::webview::NewWindowResponse::Deny
        })
        .build()
}

/// The runtime WebKitGTK version, e.g. "2.50.4".
#[cfg(target_os = "linux")]
fn webkit_version() -> String {
    // SAFETY: plain getters without arguments or preconditions.
    unsafe {
        format!(
            "{}.{}.{}",
            webkit2gtk_sys::webkit_get_major_version(),
            webkit2gtk_sys::webkit_get_minor_version(),
            webkit2gtk_sys::webkit_get_micro_version()
        )
    }
}

/// `SB_VIEWER_DEBUG=1`: print the page's console messages to stderr/stdout
/// and allow "Inspect Element" (Linux; WebKitGTK).
fn enable_debugging(window: &WebviewWindow) {
    #[cfg(target_os = "linux")]
    let _ = window.with_webview(|wv| {
        use webkit2gtk::{SettingsExt, WebViewExt};
        if let Some(settings) = wv.inner().settings() {
            settings.set_enable_write_console_messages_to_stdout(true);
            settings.set_enable_developer_extras(true);
        }
    });
    #[cfg(not(target_os = "linux"))]
    let _ = window;
}

fn is_internal(url: &Url, server: &Shared) -> bool {
    match url.scheme() {
        // Bundled start page (tauri:// on macOS/Linux, http(s)://tauri.localhost on Windows).
        "tauri" | "about" | "data" | "blob" => return true,
        _ => {}
    }
    if url.host_str() == Some("tauri.localhost") {
        return true;
    }
    let origin = url.origin().ascii_serialization();
    server.lock().unwrap().origin.as_deref() == Some(origin.as_str())
}

fn eval_main(app: &AppHandle, js: &str) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval(js);
    }
}

/// Show a status message on the bundled start page.
fn show_status(app: &AppHandle, msg: &str) {
    let Some(w) = app.get_webview_window("main") else { return };
    let mut hash = String::new();
    for b in msg.bytes() {
        if b.is_ascii_alphanumeric() || b" .,-_:()".contains(&b) {
            hash.push(b as char);
        } else {
            hash.push_str(&format!("%{b:02X}"));
        }
    }
    let base = if cfg!(windows) { "http://tauri.localhost/index.html" } else { "tauri://localhost/index.html" };
    if let Ok(url) = Url::parse(&format!("{base}#{hash}")) {
        let _ = w.navigate(url);
    }
}

// ---------------------------------------------------------------- folders

/// A folder passed on the command line wins; otherwise reopen the last one.
fn initial_folder(app: &AppHandle) -> Option<PathBuf> {
    if let Some(arg) = std::env::args_os().skip(1).find(|a| !a.to_string_lossy().starts_with('-')) {
        return Some(PathBuf::from(arg));
    }
    let last = std::fs::read_to_string(last_folder_file(app)?).ok()?;
    let p = PathBuf::from(last.trim());
    p.is_dir().then_some(p)
}

fn last_folder_file(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_config_dir().ok()?.join("last-space.txt"))
}

fn remember_folder(app: &AppHandle, folder: &Path) {
    if let Some(f) = last_folder_file(app) {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(f, folder.to_string_lossy().as_bytes());
    }
}

fn pick_folder(app: &AppHandle) {
    let handle = app.clone();
    app.dialog()
        .file()
        .set_title("Open SilverBullet space folder")
        .pick_folder(move |picked| {
            if let Some(path) = picked.and_then(|p| p.into_path().ok()) {
                open_space(&handle, path);
            } else if handle.state::<Shared>().lock().unwrap().child.is_none() {
                show_status(&handle, "No space open.");
            }
        });
}

// ----------------------------------------------------------------- server

fn stop_server(app: &AppHandle) {
    let state = app.state::<Shared>();
    let mut s = state.lock().unwrap();
    s.generation += 1;
    s.origin = None;
    if let Some(mut child) = s.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Make sure the server never outlives the app, even when the app is killed
/// rather than quit (a normal quit is handled by `RunEvent::Exit`).
fn tie_children_to_this_process(server: Shared) {
    // Windows: put ourselves in a job object that kills every process in it
    // (including the server, which inherits the job) when our last handle
    // to it closes, i.e. when this process ends for any reason.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::*;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if !job.is_null() {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            AssignProcessToJobObject(job, GetCurrentProcess());
            // The handle is deliberately leaked: it closes when we exit.
        }
    }
    // Unix: stop the server on SIGTERM/SIGINT/SIGHUP. (Linux additionally
    // gets PR_SET_PDEATHSIG in `spawn_server`, which also covers SIGKILL.)
    #[cfg(unix)]
    {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        if let Ok(mut signals) = signal_hook::iterator::Signals::new([SIGTERM, SIGINT, SIGHUP]) {
            std::thread::spawn(move || {
                if let Some(sig) = signals.forever().next() {
                    if let Some(mut child) = server.lock().unwrap().child.take() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    std::process::exit(128 + sig);
                }
            });
        }
    }
    #[cfg(not(unix))]
    let _ = server;
}

/// The server binary: the one Tauri bundles next to our executable
/// (`externalBin`), else (portable build) the embedded one, unpacked.
fn server_binary(app: &AppHandle) -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if let Some(dir) = exe.parent() {
        let bin = dir.join(format!("silverbullet{}", std::env::consts::EXE_SUFFIX));
        if bin.is_file() {
            return Ok(bin);
        }
    }
    #[cfg(feature = "embed-server")]
    return unpack_embedded_server(app);
    #[cfg(not(feature = "embed-server"))]
    {
        let _ = app;
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, "silverbullet binary missing next to the app"))
    }
}

/// Write the embedded server to the cache folder once per server version.
#[cfg(feature = "embed-server")]
fn unpack_embedded_server(app: &AppHandle) -> std::io::Result<PathBuf> {
    static SERVER: &[u8] = include_bytes!(env!("SB_EMBED_SERVER_PATH"));
    let dir = app.path().app_cache_dir().map_err(std::io::Error::other)?;
    std::fs::create_dir_all(&dir)?;
    let bin = dir.join(format!(
        "silverbullet-{}{}",
        env!("SB_EMBED_SERVER_HASH"),
        std::env::consts::EXE_SUFFIX
    ));
    if std::fs::metadata(&bin).map(|m| m.len() == SERVER.len() as u64).unwrap_or(false) {
        return Ok(bin);
    }
    // Write to a temporary name, then rename, so a crash mid-write (or a
    // second instance) never leaves a truncated binary under the final name.
    let tmp = dir.join(format!("silverbullet-{}.part", std::process::id()));
    std::fs::write(&tmp, SERVER)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    if let Err(e) = std::fs::rename(&tmp, &bin) {
        let _ = std::fs::remove_file(&tmp);
        // Another instance may have won the race; fine if it's complete.
        if !bin.is_file() {
            return Err(e);
        }
    }
    // Remove binaries of older versions.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("silverbullet-") && e.path() != bin && !name.ends_with(".part") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(bin)
}

fn spawn_server(app: &AppHandle, folder: &Path, name: &str, port: u16) -> std::io::Result<Child> {
    let bin = server_binary(app)?;
    let mut cmd = Command::new(bin);
    cmd.args(["publish", "-L", HOST, "-p", &port.to_string()])
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("SB_NAME", name)
        .env("NO_COLOR", "1");
    // Start from a clean SB_* environment so the user's shell settings for a
    // regular server (SB_USER, SB_URL_PREFIX, SB_UNIX_SOCKET, ...) can't leak in.
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("SB_") && k != "SB_NAME" {
            cmd.env_remove(k);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(target_os = "linux")]
    unsafe {
        use std::os::unix::process::CommandExt;
        // Have the kernel kill the server if this app dies, however it dies.
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    cmd.spawn()
}

/// A port derived from the folder path, so a space keeps the same origin
/// across launches (the SilverBullet client caches its index per origin).
fn pick_port(folder: &Path) -> Option<u16> {
    let mut h = DefaultHasher::new();
    folder.hash(&mut h);
    let base = 20000 + (h.finish() % 20000) as u16;
    (0..50)
        .map(|i| base + i)
        .find(|p| TcpListener::bind((HOST, *p)).is_ok())
        .or_else(|| TcpListener::bind((HOST, 0)).ok()?.local_addr().ok().map(|a| a.port()))
}

fn relay(stream: impl std::io::Read, tail: &Mutex<Vec<String>>) {
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        eprintln!("[silverbullet] {line}");
        let mut t = tail.lock().unwrap();
        t.push(line);
        if t.len() > 3 {
            t.remove(0);
        }
    }
}

fn open_space(app: &AppHandle, folder: PathBuf) {
    stop_server(app);
    let folder = dunce::canonicalize(&folder).unwrap_or(folder);
    if !folder.is_dir() {
        show_status(app, &format!("Not a folder: {}", folder.display()));
        return;
    }
    let name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "SilverBullet".into());
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_title(&format!("{name} — SB Viewer"));
    }
    show_status(app, &format!("Opening {} …", folder.display()));

    let Some(port) = pick_port(&folder) else {
        show_status(app, "Could not find a free local port.");
        return;
    };

    let mut child = match spawn_server(app, &folder, &name, port) {
        Ok(c) => c,
        Err(e) => {
            show_status(app, &format!("Failed to start SilverBullet: {e}"));
            return;
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let origin = format!("http://{HOST}:{port}");
    let generation = {
        let state = app.state::<Shared>();
        let mut s = state.lock().unwrap();
        s.child = Some(child);
        s.origin = Some(origin.clone());
        s.generation
    };
    remember_folder(app, &folder);

    // Relay server output; when it ends, the server has exited.
    let tail = Arc::new(Mutex::new(Vec::<String>::new()));
    if let Some(err) = stderr {
        let tail = tail.clone();
        std::thread::spawn(move || relay(err, &tail));
    }
    let log_app = app.clone();
    std::thread::spawn(move || {
        if let Some(out) = stdout {
            relay(out, &tail);
        }
        let state = log_app.state::<Shared>();
        let status = {
            let mut s = state.lock().unwrap();
            if s.generation != generation {
                return; // superseded: stopped on purpose
            }
            s.origin = None;
            s.child.take().and_then(|mut c| c.wait().ok())
        };
        let code = status.and_then(|s| s.code()).map(|c| c.to_string()).unwrap_or_else(|| "?".into());
        let tail = tail.lock().unwrap().join(" | ");
        show_status(&log_app, &format!("SilverBullet server exited (code {code}). {tail}"));
    });

    // Wait until the server accepts connections, then show it.
    let nav_app = app.clone();
    std::thread::spawn(move || {
        let addr: SocketAddr = format!("{HOST}:{port}").parse().unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if nav_app.state::<Shared>().lock().unwrap().generation != generation {
                return; // superseded or exited
            }
            if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
                if let (Some(w), Ok(url)) = (nav_app.get_webview_window("main"), Url::parse(&format!("{origin}/"))) {
                    let _ = w.navigate(url);
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        show_status(&nav_app, "Timed out waiting for the SilverBullet server to start.");
    });
}
