#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod theme;
use base64::{engine::general_purpose::STANDARD, Engine};
use depot_workbench::{
    archive,
    catalog::{Action, Catalog, Query},
    engine::{self, Job, Options},
    queue::{Entry, Queue},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc, Mutex},
    time::Instant,
};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_notification::NotificationExt;
#[derive(Default)]
struct Model {
    catalog: Mutex<Catalog>,
    session: Mutex<Session>,
}
#[derive(Default)]
struct Session {
    queue: Option<Queue>,
    job: Option<Arc<Job>>,
    downloading: bool,
    updating: bool,
}
impl Session {
    fn queue(&mut self, app: &AppHandle) -> Reply<&mut Queue> {
        if self.queue.is_none() {
            self.queue =
                Some(Queue::open(&app.path().app_local_data_dir().map_err(err)?).map_err(err)?);
        }
        Ok(self.queue.as_mut().unwrap())
    }
}
type Reply<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[tauri::command]
fn init(app: AppHandle) -> Value {
    let path = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .and_then(|p| p.canonicalize().ok());
    json!({"version":env!("CARGO_PKG_VERSION"),"windows":cfg!(windows),"offlineUpdates":std::env::var_os("QUAY_NO_UPDATE_CHECK").is_some(),"name":app.package_info().name,"measure":std::env::args_os().any(|a|a=="--measure-ui"),"light":std::env::args_os().any(|a|a=="--light"),"path":path,"palette":theme::palette(),"linux":cfg!(target_os="linux")})
}
#[tauri::command]
fn palette() -> Value {
    theme::palette()
}
#[tauri::command]
async fn pick(folder: bool) -> Option<PathBuf> {
    let dialog = rfd::AsyncFileDialog::new();
    let file = if folder {
        dialog.pick_folder().await
    } else {
        dialog
            .add_filter("Manifest archives", &["zip", "lua", "manifest"])
            .pick_file()
            .await
    };
    file.map(|f| f.path().to_owned())
}
fn rule_cache(app: &AppHandle) -> Reply<PathBuf> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(err)?
        .join("depot-info"))
}
#[tauri::command]
async fn lookup_platforms(app: AppHandle, state: State<'_, Model>, id: u32) -> Reply<Value> {
    let rules = depot_workbench::platform::lookup(id, &rule_cache(&app)?)
        .await
        .map_err(err)?;
    let mut c = state.catalog.lock().unwrap();
    if c.archive.app != id {
        return Err("The open archive changed".into());
    }
    c.refresh_rules(&rules);
    Ok(json!({"systems":c.systems,"platform":c.platform}))
}
#[tauri::command]
async fn load(
    path: PathBuf,
    platform: String,
    queued: Option<u64>,
    state: State<'_, Model>,
    app: AppHandle,
) -> Reply<Value> {
    let t = Instant::now();
    let mut c = if let Some(id) = queued {
        let entry = state
            .session
            .lock()
            .unwrap()
            .queue(&app)?
            .entry(id)
            .map_err(err)?
            .clone();
        entry
            .reopen_with_cache(Some(&rule_cache(&app)?))
            .map_err(|e| format!("{e:#}"))?
    } else {
        Catalog::new(
            archive::read_with_cache(&path, Some(&rule_cache(&app)?))
                .map_err(|e| format!("{e:#}"))?,
            platform,
        )
    };
    let dest = path
        .parent()
        .unwrap_or(Path::new("."))
        .join(if c.archive.app == 0 {
            "Depot files".to_string()
        } else {
            c.archive.app.to_string()
        });
    let view = c.change(Query::default(), Action::default());
    let result = json!({"totalDepots":c.archive.depots.len(),"name":c.archive.name,"app":c.archive.app,"systems":c.systems,"warnings":c.archive.warnings,"dest":dest,"view":view,"ms":t.elapsed().as_secs_f64()*1000.});
    *state.catalog.lock().unwrap() = c;
    Ok(result)
}
#[tauri::command]
fn change(query: Query, action: Action, start: usize, len: usize, state: State<Model>) -> Value {
    let mut catalog = state.catalog.lock().unwrap();
    let filter_only = action.kind.is_empty() && query.platform == catalog.platform;
    let mut view = catalog.change(query, action);
    if filter_only && !view.is_null() {
        view["depots"] = Value::Null;
    }
    if view.is_null() {
        return view;
    }
    let first = start.min(
        view["matched"]
            .as_u64()
            .unwrap_or_default()
            .saturating_sub(len as u64) as usize,
    );
    view["first"] = json!(first);
    view["rows"] = Value::Array(catalog.page(first, len));
    view
}
#[tauri::command]
fn page(start: usize, len: usize, state: State<Model>) -> Vec<Value> {
    state.catalog.lock().unwrap().page(start, len)
}
// A desktop opener can stay alive for as long as the file manager or
// browser. Keep launch and filesystem calls off the window event loop.
async fn desktop_io<T: Send + 'static>(
    work: impl FnOnce() -> Reply<T> + Send + 'static,
) -> Reply<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(err)?
}
#[tauri::command]
async fn free(path: PathBuf) -> Reply<Value> {
    desktop_io(move || {
        let available = path.ancestors().find_map(|p| fs2::available_space(p).ok());
        Ok(json!({"available":available,"exists":path.is_dir()}))
    })
    .await
}
#[tauri::command]
async fn reveal(path: PathBuf) -> Reply<()> {
    desktop_io(move || {
        if !path.is_dir() {
            return Err("Folder does not exist yet".into());
        }
        if !path.is_absolute() {
            return Err("Expected an absolute folder path".into());
        }
        open::that_detached(path).map_err(err)
    })
    .await
}
#[tauri::command]
async fn steamdb(id: u32) -> Reply<()> {
    desktop_io(move || {
        open::that_detached(format!("https://steamdb.info/depot/{id}/")).map_err(err)
    })
    .await
}
#[tauri::command]
async fn art(id: u32, app: AppHandle) -> Reply<String> {
    let path = app
        .path()
        .app_cache_dir()
        .map_err(err)?
        .join(format!("{id}.jpg"));
    let bytes = if path.exists() {
        fs::read(path).map_err(err)?
    } else {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .build()
            .map_err(err)?;
        let r = client
            .get(format!(
                "https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/header.jpg"
            ))
            .send()
            .await
            .map_err(err)?
            .error_for_status()
            .map_err(err)?;
        let bytes = r.bytes().await.map_err(err)?.to_vec();
        if !bytes.starts_with(&[255, 216]) || bytes.len() > 4 << 20 {
            return Err("Invalid artwork".into());
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
        fs::write(path, &bytes).map_err(err)?;
        bytes
    };
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)))
}
#[tauri::command]
async fn enqueue(
    source: PathBuf,
    dest: PathBuf,
    cdn: String,
    https: bool,
    state: State<'_, Model>,
    app: AppHandle,
) -> Reply<Value> {
    let entry =
        Entry::capture(&state.catalog.lock().unwrap(), source, dest, cdn, https).map_err(err)?;
    let mut session = state.session.lock().unwrap();
    let queue = session.queue(&app)?;
    queue.add(entry).map_err(err)?;
    Ok(queue.view())
}
#[tauri::command]
fn queue_edit(action: String, value: u64, state: State<Model>, app: AppHandle) -> Reply<Value> {
    let mut session = state.session.lock().unwrap();
    let current = session.job.clone();
    let q = session.queue(&app)?;
    match action.as_str() {
        "list" => {}
        "rate" => {
            q.set_rate(value).map_err(err)?;
            if let Some(job) = current {
                job.set_rate(value);
            }
        }
        _ => q.edit(value, &action).map_err(err)?,
    }
    Ok(q.view())
}
#[tauri::command]
fn control(value: u8, state: State<Model>) -> Reply<()> {
    let mut session = state.session.lock().unwrap();
    let Some(job) = session.job.clone() else {
        // A queue can still be running while the UI opens the next archive.
        if value == 2 {
            if let Some(q) = session.queue.as_mut() {
                q.set_running(false).map_err(err)?;
            }
            return Ok(());
        }
        return Err("Transfer is no longer active".into());
    };
    let result = if session.downloading {
        session
            .queue
            .as_mut()
            .unwrap()
            .set_running(value == 0)
            .map_err(err)
    } else {
        Ok(())
    };
    job.control.store(value.min(2), Ordering::Relaxed);
    result
}
#[tauri::command]
fn progress(ids: Vec<usize>, state: State<Model>) -> Value {
    // Skip a poll while the queue journal is being synced.
    let Ok(session) = state.session.try_lock() else {
        return Value::Null;
    };
    let job = session.job.clone();
    drop(session);
    let Some(j) = job else {
        return Value::Null;
    };
    let Ok(s) = j.stats.try_lock() else {
        return Value::Null;
    };
    let files: std::collections::HashMap<_, _> = ids
        .into_iter()
        .filter_map(|i| s.files.get(&i).map(|&n| (i, n)))
        .collect();
    json!({"stats":*s,"files":files})
}
#[tauri::command]
async fn transfer(
    id: Option<u64>,
    dest: PathBuf,
    state: State<'_, Model>,
    app: AppHandle,
) -> Reply<Value> {
    let verify = id.is_none();
    let job = Arc::new(Job::default());
    let planned = {
        let mut session = state.session.lock().unwrap();
        if session.updating {
            return Err("An update is being installed".into());
        }
        if session.job.is_some() {
            return Err("Already running".into());
        }
        let entry = if let Some(id) = id {
            let q = session.queue(&app)?;
            job.set_rate(q.rate());
            Some(q.begin(id).map_err(err)?)
        } else {
            None
        };
        session.downloading = entry.is_some();
        session.job = Some(job.clone());
        entry
    };
    // Finish the journal entry on every failure, including changed or missing sources.
    let outcome: anyhow::Result<()> = async {
        let (items, dest, hosts, https) = if let Some(e) = planned {
            let items = e
                .reopen_with_cache(Some(&app.path().app_local_data_dir()?.join("depot-info")))?
                .selected();
            let hosts = if e.cdn.is_empty() {
                vec![]
            } else {
                vec![e.cdn]
            };
            (items, e.dest, hosts, e.https)
        } else {
            (
                state.catalog.lock().unwrap().selected(),
                dest,
                vec![],
                false,
            )
        };
        anyhow::ensure!(dest.is_absolute(), "Choose an absolute destination");
        let cache = app
            .path()
            .app_local_data_dir()?
            .join("verified")
            .join(hex::encode(depot_workbench::codec::sha(
                dest.to_string_lossy().as_bytes(),
            )));
        engine::run(
            items,
            Options {
                dest,
                hosts,
                https,
                verify,
                cache: Some(cache),
            },
            job.clone(),
        )
        .await
    }
    .await;
    {
        let mut session = state.session.lock().unwrap();
        session.job = None;
        session.downloading = false;
        if !verify {
            session.queue(&app)?.finish(outcome.is_ok()).map_err(err)?;
        }
    }
    let stats = job.stats.lock().unwrap();
    let status = match &outcome {
        Ok(()) if verify => format!("{} missing or changed", stats.mismatches),
        Ok(()) => "Download complete".into(),
        Err(e) => format!("{e:#}"),
    };
    // Window focus queries can wait on the main thread. Release progress
    // state before making window or notification calls.
    let response = json!({"status":status,"stats":*stats});
    drop(stats);
    if app
        .get_webview_window("main")
        .is_some_and(|w| !w.is_focused().unwrap_or(true))
    {
        let _ = app
            .notification()
            .builder()
            .title(&app.package_info().name)
            .body(&status)
            .show();
    }
    outcome.map_err(|e| format!("{e:#}"))?;
    Ok(response)
}
#[tauri::command]
async fn check_update() -> Reply<Option<String>> {
    depot_workbench::update::check()
        .await
        .map_err(|e| format!("{e:#}"))
}
#[tauri::command]
async fn install_update(version: String, state: State<'_, Model>, app: AppHandle) -> Reply<()> {
    {
        let mut session = state.session.lock().unwrap();
        if session.job.is_some() || session.updating {
            return Err("Wait for the current operation to finish".into());
        }
        session.queue(&app)?;
        session.updating = true;
    }
    let outcome = depot_workbench::update::install(version).await;
    state.session.lock().unwrap().updating = false;
    outcome.map_err(|e| format!("{e:#}"))?;
    #[cfg(windows)]
    app.exit(0);
    Ok(())
}
#[tauri::command]
fn present(window: tauri::WebviewWindow, background: String) -> Reply<()> {
    // The native surface may paint before WebKit submits its first frame.
    if let Ok(color) = background.parse() {
        if let Err(e) = window.set_background_color(Some(color)) {
            eprintln!("Could not set startup background: {e}");
        }
    }
    window.show().map_err(err)
}
#[tauri::command]
fn ready(start: State<Instant>, report: String) {
    println!(
        "interactive_ms={:.1} {report}",
        start.elapsed().as_secs_f64() * 1000.
    )
}
fn main() {
    let start = Instant::now();
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    tauri::Builder::default()
        .manage(start)
        .manage(Model::default())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            init,
            palette,
            pick,
            load,
            lookup_platforms,
            change,
            page,
            free,
            reveal,
            steamdb,
            art,
            control,
            progress,
            transfer,
            enqueue,
            queue_edit,
            check_update,
            install_update,
            present,
            ready
        ])
        .run(tauri::generate_context!())
        .expect("desktop runtime");
}
