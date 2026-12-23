//! Editor-owned, module-shared theme and display I/O. No audio thread accesses this service.
use super::display::DisplayFile;
use super::palette::{Palette, Rgb, Role, ThemeFile};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};
use std::thread::{self, JoinHandle};

#[derive(Debug, Clone)]
pub enum Notice {
    DisplayLoaded(DisplayFile),
    DisplaySaved(DisplayFile),
    DisplayError(String),
    Loaded(ThemeFile),
    Saved(ThemeFile),
    Exported,
    ExportExists(PathBuf),
    Directory(u64, PathBuf, Vec<BrowserEntry>),
    Error(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserEntry {
    pub path: PathBuf,
    pub directory: bool,
}
type Subscriber = Box<dyn FnMut(Notice) -> bool + Send>;
enum Command {
    SetDisplay(u64, DisplayFile),
    DisplayChanged,
    Subscribe(u64, Subscriber),
    Unsubscribe(u64),
    Patch(u64, Role, Rgb),
    Replace(u64, ThemeFile),
    Import(u64, PathBuf),
    Export(u64, PathBuf, ThemeFile, bool),
    Browse(u64, u64, PathBuf),
    Changed,
    WatchError(String),
    Stop,
}

pub struct ThemeService {
    sender: mpsc::Sender<Command>,
    worker: Mutex<Option<JoinHandle<()>>>,
}
pub struct Subscription {
    pub service: Arc<ThemeService>,
    pub id: u64,
}
impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self.service.sender.send(Command::Unsubscribe(self.id));
    }
}
impl Drop for ThemeService {
    fn drop(&mut self) {
        let _ = self.sender.send(Command::Stop);
        if let Some(worker) = self.worker.lock().unwrap().take() {
            let _ = worker.join();
        }
    }
}

impl ThemeService {
    pub fn set_display(&self, id: u64, display: DisplayFile) {
        let _ = self.sender.send(Command::SetDisplay(id, display));
    }
    pub fn subscribe(callback: impl FnMut(Notice) -> bool + Send + 'static) -> Subscription {
        static SHARED: OnceLock<Mutex<Weak<ThemeService>>> = OnceLock::new();
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut shared = SHARED
            .get_or_init(|| Mutex::new(Weak::new()))
            .lock()
            .unwrap();
        let service = shared.upgrade().unwrap_or_else(|| {
            let (sender, receiver) = mpsc::channel();
            let watcher_sender = sender.clone();
            let worker = thread::Builder::new()
                .name("sc-theme-io".into())
                .spawn(move || run(receiver, watcher_sender, theme_path()))
                .expect("Could not start theme I/O worker");
            let service = Arc::new(Self {
                sender,
                worker: Mutex::new(Some(worker)),
            });
            *shared = Arc::downgrade(&service);
            service
        });
        let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = service
            .sender
            .send(Command::Subscribe(id, Box::new(callback)));
        Subscription { service, id }
    }
    pub fn patch(&self, id: u64, role: Role, color: Rgb) {
        let _ = self.sender.send(Command::Patch(id, role, color));
    }
    pub fn replace(&self, id: u64, theme: ThemeFile) {
        let _ = self.sender.send(Command::Replace(id, theme));
    }
    pub fn import(&self, id: u64, path: PathBuf) {
        let _ = self.sender.send(Command::Import(id, path));
    }
    pub fn export(&self, id: u64, path: PathBuf, theme: ThemeFile, replace: bool) {
        let _ = self.sender.send(Command::Export(id, path, theme, replace));
    }
    pub fn browse(&self, id: u64, revision: u64, path: PathBuf) {
        let _ = self.sender.send(Command::Browse(id, revision, path));
    }
}

fn directory_entries(path: &Path) -> Result<(PathBuf, Vec<BrowserEntry>), String> {
    let directory = if path.is_dir() {
        path
    } else {
        path.parent().ok_or("Choose an existing folder.")?
    };
    let directory = directory.to_path_buf();
    let mut entries = Vec::new();
    for entry in fs::read_dir(&directory)
        .map_err(|e| e.to_string())?
        .take(4096)
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let is_directory = path.is_dir();
        if is_directory
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            entries.push(BrowserEntry {
                path,
                directory: is_directory,
            });
        }
    }
    entries.sort_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.path.file_name().cmp(&b.path.file_name()))
    });
    entries.truncate(256);
    Ok((directory, entries))
}

pub fn theme_path() -> Result<PathBuf, String> {
    #[cfg(feature = "screenshot")]
    if let Some(root) = std::env::var_os("SPECTRATA_CAPTURE_PROFILE").map(PathBuf::from) {
        return Ok(root.join("theme.json"));
    }
    directories::BaseDirs::new()
        .map(|dirs| {
            dirs.config_dir()
                .join("Polarity")
                .join(crate::PRODUCT_NAME)
                .join("theme.json")
        })
        .ok_or_else(|| "Could not locate your user configuration folder.".into())
}
fn read(path: &Path) -> Result<ThemeFile, String> {
    // Bound accidental imports of unrelated large files.
    let file =
        fs::File::open(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if file.metadata().map_err(|e| e.to_string())?.len() > 64 * 1024 {
        return Err("Theme file exceeds 64 KiB.".into());
    }
    use std::io::Read;
    let mut json = String::new();
    file.take(64 * 1024 + 1)
        .read_to_string(&mut json)
        .map_err(|e| e.to_string())?;
    if json.len() > 64 * 1024 {
        return Err("Theme file exceeds 64 KiB.".into());
    }
    ThemeFile::parse(&json)
}
fn atomic_write(path: &Path, theme: &ThemeFile) -> Result<(), String> {
    write_file(path, theme, true)
}
fn write_file(path: &Path, theme: &impl serde::Serialize, replace: bool) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut temp, theme).map_err(|e| e.to_string())?;
    temp.write_all(b"\n")
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    (if replace {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    })
    .map_err(|e| format!("Could not save {}: {e}", path.display()))?;
    Ok(())
}
fn commit(
    path: &Path,
    replacement: Option<ThemeFile>,
    patch: Option<(Role, Rgb)>,
    fallback: &ThemeFile,
) -> Result<ThemeFile, String> {
    use fs2::FileExt;
    let parent = path.parent().ok_or("Theme path has no parent")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(parent.join("theme.lock"))
        .map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        match lock.try_lock_exclusive() {
            Ok(()) => break,
            Err(e)
                if (e.kind() == std::io::ErrorKind::WouldBlock
                    || e.raw_os_error() == fs2::lock_contended_error().raw_os_error())
                    && start.elapsed().as_secs_f32() < 1.0 =>
            {
                thread::sleep(std::time::Duration::from_millis(10))
            }
            Err(e) => return Err(format!("Could not lock theme file: {e}")),
        }
    }
    let existing = match read(path) {
        Ok(theme) => theme,
        Err(_) if path.exists() => {
            // An explicit edit/reset may replace a damaged active file, but keep
            // its original bytes for recovery. Startup never writes defaults.
            let backup = tempfile::Builder::new()
                .prefix("theme-invalid-")
                .suffix(".json")
                .tempfile_in(parent)
                .map_err(|e| e.to_string())?;
            fs::copy(path, backup.path())
                .map_err(|e| format!("Could not preserve damaged theme: {e}"))?;
            backup.keep().map_err(|e| e.to_string())?;
            fallback.clone()
        }
        Err(_) => fallback.clone(),
    };
    let mut theme = replacement.unwrap_or(existing);
    if let Some((role, color)) = patch {
        *role.color_mut(&mut theme.colors) = color;
    }
    atomic_write(path, &theme)?;
    Ok(theme)
}

fn run(
    receiver: mpsc::Receiver<Command>,
    sender: mpsc::Sender<Command>,
    path: Result<PathBuf, String>,
) {
    let mut current = ThemeFile::new(Palette::default());
    let display_path = path.as_ref().map(|p| p.with_file_name("display.json"));
    let mut display = DisplayFile::default();
    let mut display_warning = None;
    let mut warning = None;
    // Keep the OS watcher alive only while this module has live editor subscriptions.
    let _watcher: Option<RecommendedWatcher> = match &path {
        Ok(path) => {
            let setup = (|| -> Result<RecommendedWatcher, String> {
                fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                let watched_path = path.clone();
                let mut watcher =
                    notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                        match event {
                            Ok(event)
                                if !matches!(event.kind, notify::EventKind::Access(_))
                                    && event.paths.iter().any(|p| {
                                        p.file_name() == Some(std::ffi::OsStr::new("display.json"))
                                    }) =>
                            {
                                let _ = sender.send(Command::DisplayChanged);
                            }
                            Ok(event)
                                if !matches!(event.kind, notify::EventKind::Access(_))
                                    && event
                                        .paths
                                        .iter()
                                        .any(|p| p.file_name() == watched_path.file_name()) =>
                            {
                                let _ = sender.send(Command::Changed);
                            }
                            Err(e) => {
                                let _ = sender.send(Command::WatchError(e.to_string()));
                            }
                            _ => {}
                        }
                    })
                    .map_err(|e| e.to_string())?;
                watcher
                    .watch(path.parent().unwrap(), RecursiveMode::NonRecursive)
                    .map_err(|e| e.to_string())?;
                Ok(watcher)
            })();
            match read(path) {
                Ok(theme) => current = theme,
                Err(e) if path.exists() => warning = Some(e),
                _ => {}
            }
            match setup {
                Ok(watcher) => Some(watcher),
                Err(e) => {
                    warning = Some(format!("Theme synchronization unavailable: {e}"));
                    None
                }
            }
        }
        Err(e) => {
            warning = Some(e.clone());
            None
        }
    };
    // Read after installing the watcher so concurrent process writes cannot be missed.
    match &display_path {
        Ok(p) => match DisplayFile::read(p) {
            Ok(value) => display = value,
            Err(e) if p.exists() => display_warning = Some(e),
            _ => {}
        },
        Err(e) => display_warning = Some((*e).clone()),
    }
    let mut subscribers: HashMap<u64, Subscriber> = HashMap::new();
    while let Ok(command) = receiver.recv() {
        let mut reply = None;
        let mut result = None;
        match command {
            Command::Stop => break,
            Command::Subscribe(id, mut callback) => {
                callback(Notice::Loaded(current.clone()));
                callback(Notice::DisplayLoaded(display));
                if let Some(e) = &display_warning {
                    callback(Notice::DisplayError(e.clone()));
                }
                if let Some(e) = &warning {
                    callback(Notice::Error(e.clone()));
                }
                subscribers.insert(id, callback);
            }
            Command::Unsubscribe(id) => {
                subscribers.remove(&id);
            }
            Command::SetDisplay(id, value) => {
                let result = display_path
                    .as_ref()
                    .map_err(|e| (*e).clone())
                    .and_then(|p| {
                        if value.schema_version != 1
                            || !super::display::GAIN_RANGES.contains(&value.gain_range_db)
                        {
                            return Err("Unsupported gain range.".into());
                        }
                        fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
                        write_file(p, &value, true)
                    });
                match result {
                    Ok(()) => {
                        display = value;
                        display_warning = None;
                        subscribers.retain(|subscriber, cb| {
                            cb(if *subscriber == id {
                                Notice::DisplaySaved(display)
                            } else {
                                Notice::DisplayLoaded(display)
                            })
                        });
                    }
                    Err(e) => {
                        if let Some(cb) = subscribers.get_mut(&id) {
                            cb(Notice::DisplayError(e));
                        }
                    }
                }
            }
            Command::DisplayChanged => {
                if let Ok(p) = &display_path {
                    let result = if p.exists() {
                        DisplayFile::read(p)
                    } else {
                        Ok(DisplayFile::default())
                    };
                    match result {
                        Ok(value) => {
                            display_warning = None;
                            if display != value {
                                display = value;
                                subscribers.retain(|_, cb| cb(Notice::DisplayLoaded(display)));
                            }
                        }
                        Err(e) => {
                            display_warning = Some(e.clone());
                            subscribers.retain(|_, cb| cb(Notice::DisplayError(e.clone())));
                        }
                    }
                }
            }
            Command::WatchError(e) => {
                warning = Some(e.clone());
                subscribers.retain(|_, cb| {
                    cb(Notice::Error(format!("Theme synchronization failed: {e}")))
                });
            }
            Command::Changed => {
                if let Ok(path) = &path {
                    match read(path) {
                        Ok(theme) if theme != current => {
                            current = theme;
                            warning = None;
                            subscribers.retain(|_, cb| cb(Notice::Loaded(current.clone())));
                        }
                        Err(e) if path.exists() => {
                            subscribers.retain(|_, cb| cb(Notice::Error(e.clone())));
                        }
                        _ => {}
                    }
                }
            }
            Command::Patch(id, role, color) => {
                reply = Some(id);
                result = Some(
                    path.as_ref()
                        .map_err(Clone::clone)
                        .and_then(|p| commit(p, None, Some((role, color)), &current)),
                );
            }
            Command::Replace(id, theme) => {
                reply = Some(id);
                result = Some(
                    path.as_ref()
                        .map_err(Clone::clone)
                        .and_then(|p| commit(p, Some(theme), None, &current)),
                );
            }
            Command::Import(id, source) => {
                reply = Some(id);
                result = Some(read(&source).and_then(|theme| {
                    path.as_ref()
                        .map_err(Clone::clone)
                        .and_then(|p| commit(p, Some(theme), None, &current))
                }));
            }
            Command::Browse(id, revision, requested) => {
                let notice = match directory_entries(&requested) {
                    Ok((path, entries)) => Notice::Directory(revision, path, entries),
                    Err(error) => Notice::Error(error),
                };
                if let Some(cb) = subscribers.get_mut(&id) {
                    cb(notice);
                }
            }
            Command::Export(id, target, theme, replace) => {
                let notice = match write_file(&target, &theme, replace) {
                    Ok(()) => Notice::Exported,
                    Err(_) if !replace && target.exists() => Notice::ExportExists(target),
                    Err(e) => Notice::Error(e),
                };
                if let Some(cb) = subscribers.get_mut(&id) {
                    cb(notice);
                }
            }
        }
        if let (Some(id), Some(result)) = (reply, result) {
            match result {
                Ok(theme) => {
                    current = theme;
                    warning = None;
                    subscribers.retain(|subscriber, cb| {
                        cb(if *subscriber == id {
                            Notice::Saved(current.clone())
                        } else {
                            Notice::Loaded(current.clone())
                        })
                    });
                }
                Err(e) => {
                    if let Some(cb) = subscribers.get_mut(&id) {
                        cb(Notice::Error(e));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const WAIT: std::time::Duration = std::time::Duration::from_secs(5);

    fn test_worker(
        path: PathBuf,
    ) -> (
        mpsc::Sender<Command>,
        JoinHandle<()>,
        mpsc::Receiver<Notice>,
    ) {
        let (tx, rx) = mpsc::channel();
        let worker_tx = tx.clone();
        let worker = thread::spawn(move || run(rx, worker_tx, Ok(path)));
        let (updates, out) = mpsc::channel();
        tx.send(Command::Subscribe(
            1,
            Box::new(move |n| updates.send(n).is_ok()),
        ))
        .unwrap();
        assert!(matches!(out.recv_timeout(WAIT).unwrap(), Notice::Loaded(_)));
        (tx, worker, out)
    }

    #[test]
    fn display_persists_syncs_across_processes_and_is_independent_of_themes() {
        let dir = tempfile::tempdir().unwrap();
        let theme_path = dir.path().join("theme.json");
        let display_path = dir.path().join("display.json");
        let (tx, worker, out) = test_worker(theme_path.clone());
        assert!(
            matches!(out.recv_timeout(WAIT).unwrap(), Notice::DisplayLoaded(d) if d == DisplayFile::default())
        );
        assert!(!display_path.exists());
        let (updates, other) = mpsc::channel();
        tx.send(Command::Subscribe(
            2,
            Box::new(move |n| updates.send(n).is_ok()),
        ))
        .unwrap();
        assert!(matches!(
            other.recv_timeout(WAIT).unwrap(),
            Notice::Loaded(_)
        ));
        assert!(matches!(
            other.recv_timeout(WAIT).unwrap(),
            Notice::DisplayLoaded(_)
        ));
        let selected = DisplayFile {
            gain_range_db: 6,
            ..DisplayFile::default()
        };
        tx.send(Command::SetDisplay(1, selected)).unwrap();
        assert!(
            matches!(out.recv_timeout(WAIT).unwrap(), Notice::DisplaySaved(d) if d == selected)
        );
        assert!(
            matches!(other.recv_timeout(WAIT).unwrap(), Notice::DisplayLoaded(d) if d == selected)
        );
        assert_eq!(DisplayFile::read(&display_path).unwrap(), selected);
        let theme = ThemeFile::new(Palette::default());
        let imported = dir.path().join("import.json");
        write_file(&imported, &theme, true).unwrap();
        for command in [
            Command::Replace(1, theme.clone()),
            Command::Import(1, imported),
            Command::Export(1, dir.path().join("export.json"), theme, false),
        ] {
            tx.send(command).unwrap();
            assert!(matches!(
                out.recv_timeout(WAIT).unwrap(),
                Notice::Saved(_) | Notice::Exported
            ));
            assert_eq!(DisplayFile::read(&display_path).unwrap(), selected);
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "editor::theme_service::tests::external_display_writer_helper",
            ])
            .env("SC_DISPLAY_TEST_PATH", &display_path)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(
            matches!(out.recv_timeout(WAIT).unwrap(), Notice::DisplayLoaded(d) if d.gain_range_db == 30)
        );
        // The second instance also receives theme notifications; drain those first.
        loop {
            if let Notice::DisplayLoaded(d) = other.recv_timeout(WAIT).unwrap() {
                assert_eq!(d.gain_range_db, 30);
                break;
            }
        }
        tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
        let (tx, worker, out) = test_worker(theme_path);
        assert!(
            matches!(out.recv_timeout(WAIT).unwrap(), Notice::DisplayLoaded(d) if d.gain_range_db == 30)
        );
        tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn external_display_writer_helper() {
        if let Some(path) = std::env::var_os("SC_DISPLAY_TEST_PATH") {
            write_file(
                Path::new(&path),
                &DisplayFile {
                    gain_range_db: 30,
                    ..DisplayFile::default()
                },
                true,
            )
            .unwrap();
        }
    }

    #[test]
    fn invalid_display_startup_and_failed_writes_report_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("display.json");
        fs::write(&path, "broken display bytes").unwrap();
        let (tx, worker, out) = test_worker(dir.path().join("theme.json"));
        assert!(
            matches!(out.recv_timeout(WAIT).unwrap(), Notice::DisplayLoaded(d) if d == DisplayFile::default())
        );
        assert!(matches!(
            out.recv_timeout(WAIT).unwrap(),
            Notice::DisplayError(_)
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "broken display bytes");
        tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
        // A directory at the destination reliably exercises write failure on every platform.
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("display.json")).unwrap();
        let (tx, worker, out) = test_worker(dir.path().join("theme.json"));
        assert!(matches!(
            out.recv_timeout(WAIT).unwrap(),
            Notice::DisplayLoaded(_)
        ));
        assert!(matches!(
            out.recv_timeout(WAIT).unwrap(),
            Notice::DisplayError(_)
        ));
        tx.send(Command::SetDisplay(1, DisplayFile::default()))
            .unwrap();
        assert!(matches!(
            out.recv_timeout(WAIT).unwrap(),
            Notice::DisplayError(_)
        ));
        tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }
    #[test]
    fn atomic_updates_merge_with_latest_file_and_preserve_invalid_imports() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        let initial = ThemeFile::new(Palette::default());
        atomic_write(&path, &initial).unwrap();
        commit(&path, None, Some((Role::Primary, Rgb(1, 2, 3))), &initial).unwrap();
        let merged = commit(&path, None, Some((Role::Secondary, Rgb(4, 5, 6))), &initial).unwrap();
        assert_eq!(merged.colors.primary, Rgb(1, 2, 3));
        assert_eq!(merged.colors.secondary, Rgb(4, 5, 6));
        assert_eq!(read(&path).unwrap(), merged);
        fs::write(dir.path().join("invalid.json"), "{}").unwrap();
        assert!(read(&dir.path().join("invalid.json")).is_err());
        assert_eq!(read(&path).unwrap(), merged);
        assert!(atomic_write(&dir.path().join("missing").join("theme.json"), &initial).is_err());
    }
    #[test]
    fn watcher_delivers_external_changes_and_worker_stops() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        let (tx, rx) = mpsc::channel();
        let worker_tx = tx.clone();
        let worker_path = path.clone();
        let worker = thread::spawn(move || run(rx, worker_tx, Ok(worker_path)));
        let (updates, out) = mpsc::channel();
        tx.send(Command::Subscribe(
            1,
            Box::new(move |n| updates.send(n).is_ok()),
        ))
        .unwrap();
        assert!(matches!(
            out.recv_timeout(std::time::Duration::from_secs(5)).unwrap(),
            Notice::Loaded(_)
        ));
        assert!(matches!(
            out.recv_timeout(std::time::Duration::from_secs(5)).unwrap(),
            Notice::DisplayLoaded(_)
        ));
        let (updates2, out2) = mpsc::channel();
        tx.send(Command::Subscribe(
            2,
            Box::new(move |n| updates2.send(n).is_ok()),
        ))
        .unwrap();
        assert!(matches!(
            out2.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            Notice::Loaded(_)
        ));
        assert!(matches!(
            out2.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            Notice::DisplayLoaded(_)
        ));
        let mut theme = ThemeFile::new(Palette::default());
        theme.colors.text = Rgb(10, 20, 30);
        // A separate OS process exercises the same route as a sandboxed host.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "editor::theme_service::tests::external_writer_helper",
                "--nocapture",
            ])
            .env("SC_THEME_TEST_PATH", &path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let notice = out.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(matches!(notice,Notice::Loaded(t) if t==theme));
        assert!(
            matches!(out2.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), Notice::Loaded(t) if t==theme)
        );
        tx.send(Command::Patch(1, Role::Primary, Rgb(1, 2, 3)))
            .unwrap();
        assert!(
            matches!(out.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), Notice::Saved(t) if t.colors.primary==Rgb(1,2,3))
        );
        assert!(
            matches!(out2.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), Notice::Loaded(t) if t.colors.primary==Rgb(1,2,3))
        );
        tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }
    #[test]
    fn external_writer_helper() {
        if let Some(path) = std::env::var_os("SC_THEME_TEST_PATH") {
            let mut theme = ThemeFile::new(Palette::default());
            theme.colors.text = Rgb(10, 20, 30);
            atomic_write(Path::new(&path), &theme).unwrap();
        }
    }
    #[test]
    fn damaged_active_file_is_preserved_on_explicit_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        fs::write(&path, "broken theme bytes").unwrap();
        let defaults = ThemeFile::new(Palette::default());
        commit(&path, Some(defaults.clone()), None, &defaults).unwrap();
        let backup = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("theme-invalid-")
            })
            .unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), "broken theme bytes");
        assert_eq!(read(&path).unwrap(), defaults);
    }
    #[test]
    fn concurrent_role_writes_do_not_lose_other_roles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.json");
        let defaults = ThemeFile::new(Palette::default());
        atomic_write(&path, &defaults).unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let writers: Vec<_> = [
            (Role::Primary, Rgb(1, 2, 3)),
            (Role::Secondary, Rgb(4, 5, 6)),
        ]
        .into_iter()
        .map(|(role, color)| {
            let path = path.clone();
            let barrier = barrier.clone();
            let defaults = defaults.clone();
            thread::spawn(move || {
                barrier.wait();
                commit(&path, None, Some((role, color)), &defaults).unwrap();
            })
        })
        .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let result = read(&path).unwrap();
        assert_eq!(result.colors.primary, Rgb(1, 2, 3));
        assert_eq!(result.colors.secondary, Rgb(4, 5, 6));
    }
    #[test]
    fn file_browser_lists_folders_and_json_and_export_requires_explicit_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("themes")).unwrap();
        fs::write(dir.path().join("unrelated.txt"), "untouched").unwrap();
        let path = dir.path().join("custom.json");
        let theme = ThemeFile::new(Palette::default());
        write_file(&path, &theme, false).unwrap();
        let mut changed = theme.clone();
        changed.colors.primary = Rgb(1, 2, 3);
        assert!(write_file(&path, &changed, false).is_err());
        assert_eq!(read(&path).unwrap(), theme);
        let (_, entries) = directory_entries(&path).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries[0].directory);
        assert_eq!(entries[1].path, path);
        write_file(&path, &changed, true).unwrap();
        assert_eq!(read(&path).unwrap(), changed);
        assert!(directory_entries(&dir.path().join("missing").join("file.json")).is_err());
    }
}
