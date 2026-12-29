mod logsource;

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use chrono::{DateTime, Utc};
use drift_core::watcher::{LogWatchHandle, WatcherMessage};
use drift_core::{
    HypixelPlayerParser, LogEvent, LogWatcher, PlayerProfile, PlayerStatsSummary, RosterIdentity,
    StatsCache,
};
use futures::future::{BoxFuture, FutureExt, Shared};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio::sync::Semaphore;

const DEFAULT_COLUMNS: &[&str] = &["name", "stars", "fkdr", "wlr", "winstreak", "power"];
const LAUNCHERS: &[&str] = &["lunar", "official", "prism", "multimc", "other"];

type FetchFuture = Shared<BoxFuture<'static, Result<PlayerRow, String>>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OverlaySettings {
    #[serde(default = "legacy_settings_version")]
    pub settings_version: u32,
    pub hotkey: String,
    pub click_through: bool,
    pub eula_accepted: bool,
    pub launcher: String,
    pub log_selection_mode: String,
    pub log_file: Option<String>,
    pub overlay_enabled: bool,
    pub overlay_opacity: f64,
    pub theme: String,
    pub visible_columns: Vec<String>,
    pub sort_key: String,
    pub sort_desc: bool,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            settings_version: 3,
            hotkey: "CommandOrControl+Shift+O".to_string(),
            click_through: false,
            eula_accepted: false,
            launcher: String::new(),
            log_selection_mode: "auto".to_string(),
            log_file: None,
            overlay_enabled: true,
            overlay_opacity: 0.82,
            theme: "drift".to_string(),
            visible_columns: DEFAULT_COLUMNS
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            sort_key: "power".to_string(),
            sort_desc: true,
        }
    }
}

fn legacy_settings_version() -> u32 {
    0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayerRow {
    name: String,
    uuid: Option<String>,
    rank: String,
    stars: i64,
    fkdr: f64,
    wlr: f64,
    bblr: f64,
    wins: i64,
    finals: i64,
    beds: i64,
    winstreak: Option<i64>,
    power: f64,
    is_party: bool,
    status: String,
    error: Option<String>,
}

impl PlayerRow {
    fn local(name: impl Into<String>, is_party: bool) -> Self {
        Self {
            name: name.into(),
            uuid: None,
            rank: "—".into(),
            stars: 0,
            fkdr: 0.0,
            wlr: 0.0,
            bblr: 0.0,
            wins: 0,
            finals: 0,
            beds: 0,
            winstreak: None,
            power: 0.0,
            is_party,
            status: "local".into(),
            error: None,
        }
    }

    fn from_profile(profile: &PlayerProfile, is_party: bool) -> Self {
        let summary = PlayerStatsSummary::from_profile(profile);
        Self {
            name: profile.name.clone(),
            uuid: Some(profile.uuid.clone()),
            rank: summary.rank,
            stars: summary.stars,
            fkdr: summary.fkdr,
            wlr: summary.wlr,
            bblr: summary.beds_per_loss,
            wins: summary.wins,
            finals: summary.finals,
            beds: summary.beds,
            winstreak: summary.winstreak,
            power: profile.power_score(),
            is_party,
            status: "ready".into(),
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GameContext {
    phase: String,
    mode: Option<String>,
    map: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveState {
    players: Vec<PlayerRow>,
    party: Vec<String>,
    context: Option<GameContext>,
    status: String,
}

impl Default for LiveState {
    fn default() -> Self {
        Self {
            players: Vec::new(),
            party: Vec::new(),
            context: None,
            status: "Ready".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionAnalytics {
    started_at: DateTime<Utc>,
    duration_seconds: i64,
    wins: i64,
    losses: i64,
    finals: i64,
    beds: i64,
    streak: i64,
}

struct SessionTracker {
    started_at: DateTime<Utc>,
    wins: i64,
    losses: i64,
    finals: i64,
    beds: i64,
    streak: i64,
}

impl Default for SessionTracker {
    fn default() -> Self {
        Self {
            started_at: Utc::now(),
            wins: 0,
            losses: 0,
            finals: 0,
            beds: 0,
            streak: 0,
        }
    }
}

impl SessionTracker {
    fn apply_delta(&mut self, wins: i64, losses: i64, finals: i64, beds: i64) {
        self.wins += wins.max(0);
        self.losses += losses.max(0);
        self.finals += finals.max(0);
        self.beds += beds.max(0);
        if wins > 0 {
            self.streak += wins;
        } else if losses > 0 {
            self.streak = 0;
        }
    }

    fn snapshot(&self) -> SessionAnalytics {
        SessionAnalytics {
            started_at: self.started_at,
            duration_seconds: (Utc::now() - self.started_at).num_seconds().max(0),
            wins: self.wins,
            losses: self.losses,
            finals: self.finals,
            beds: self.beds,
            streak: self.streak,
        }
    }
}

struct AppState {
    live: Mutex<LiveState>,
    session: Mutex<SessionTracker>,
    watcher: Mutex<Option<LogWatchHandle>>,
    client: reqwest::Client,
    limiter: Arc<Semaphore>,
    inflight: Mutex<HashMap<String, FetchFuture>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            live: Mutex::new(LiveState::default()),
            session: Mutex::new(SessionTracker::default()),
            watcher: Mutex::new(None),
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(12))
                .user_agent("DriftOverlay/0.2")
                .build()
                .expect("valid HTTP client configuration"),
            limiter: Arc::new(Semaphore::new(4)),
            inflight: Mutex::new(HashMap::new()),
        }
    }
}

#[tauri::command]
fn show_overlay(app: AppHandle) -> Result<(), String> {
    let window = overlay_window(&app)?;
    window.show().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())
}

#[tauri::command]
fn hide_overlay(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("overlay") {
        window.close().map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn toggle_overlay(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("overlay") {
        if window.is_visible().map_err(|error| error.to_string())? {
            window.close().map_err(|error| error.to_string())
        } else {
            window.show().map_err(|error| error.to_string())?;
            window.set_focus().map_err(|error| error.to_string())
        }
    } else {
        show_overlay(app)
    }
}

#[tauri::command]
fn set_click_through(app: AppHandle, enabled: bool) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("overlay") {
        window
            .set_ignore_cursor_events(enabled)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Result<OverlaySettings, String> {
    read_settings(&app)
}

#[tauri::command]
fn save_settings(
    app: AppHandle,
    state: State<AppState>,
    mut settings: OverlaySettings,
) -> Result<OverlaySettings, String> {
    if settings.log_selection_mode == "auto" {
        settings.log_file = logsource::best_log_file_for_launcher(&settings.launcher)
            .map(|path| path.to_string_lossy().into_owned());
    }
    validate_settings(&settings)?;
    let previous = read_settings(&app)?;
    app.global_shortcut()
        .unregister_all()
        .map_err(|error| error.to_string())?;
    if let Err(error) = app.global_shortcut().register(settings.hotkey.as_str()) {
        let _ = app.global_shortcut().register(previous.hotkey.as_str());
        return Err(format!("That hotkey could not be registered: {error}"));
    }
    set_click_through(app.clone(), settings.click_through)?;
    write_settings(&app, &settings)?;
    if let Some(path) = settings
        .log_file
        .clone()
        .filter(|path| !path.trim().is_empty())
    {
        start_watcher_for_path(&app, &state, PathBuf::from(path))?;
    } else {
        stop_log_watcher(&state)?;
    }
    if settings.eula_accepted {
        if settings.overlay_enabled {
            show_overlay(app.clone())?;
        } else {
            hide_overlay(app.clone())?;
        }
    }
    let _ = app.emit("settings-updated", settings.clone());
    Ok(settings)
}

#[tauri::command]
async fn select_log_file(app: AppHandle) -> Result<Option<String>, String> {
    let selected = app
        .dialog()
        .file()
        .set_title("Choose Minecraft latest.log")
        .add_filter("Minecraft log", &["log"])
        .blocking_pick_file();
    let Some(selected) = selected else {
        return Ok(None);
    };
    let path = selected.into_path().map_err(|error| error.to_string())?;
    if !path.is_file() {
        return Err("Choose an existing Minecraft log file.".into());
    }
    if path.extension().and_then(|value| value.to_str()) != Some("log") {
        return Err("Choose a .log file, normally logs/latest.log.".into());
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn get_live_state(state: State<AppState>) -> Result<LiveState, String> {
    state
        .live
        .lock()
        .map_err(|error| error.to_string())
        .map(|live| live.clone())
}

#[tauri::command]
fn get_session_analytics(state: State<AppState>) -> Result<SessionAnalytics, String> {
    state
        .session
        .lock()
        .map_err(|error| error.to_string())
        .map(|session| session.snapshot())
}

#[tauri::command]
fn start_log_watcher(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    let path = PathBuf::from(path);
    let mut settings = read_settings(&app)?;
    settings.log_file = Some(path.to_string_lossy().into_owned());
    write_settings(&app, &settings)?;
    start_watcher_for_path(&app, &state, path)
}

#[tauri::command]
async fn search_player(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<PlayerRow, String> {
    let name = name.trim().to_string();
    validate_username(&name)?;
    let key = developer_key(std::env::var("HYPIXEL_API_KEY").ok())?;
    let row = fetch_player_row(app.clone(), state.inner(), name, key).await?;
    apply_player_row(&app, row.clone());
    Ok(row)
}

#[tauri::command]
fn get_player_note(app: AppHandle, name: String) -> Result<Option<String>, String> {
    let name = name.trim();
    validate_username(name)?;
    StatsCache::open(notes_path(&app)?)
        .map_err(|error| error.to_string())?
        .player_note(name)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn save_player_note(app: AppHandle, name: String, note: String) -> Result<(), String> {
    let name = name.trim();
    validate_username(name)?;
    validate_player_note(&note)?;
    StatsCache::open(notes_path(&app)?)
        .map_err(|error| error.to_string())?
        .save_player_note(name, &note)
        .map_err(|error| error.to_string())
}

fn developer_key(raw: Option<String>) -> Result<reqwest::header::HeaderValue, String> {
    let raw = raw.unwrap_or_default();
    if raw.trim().is_empty() {
        return Err("Manual search needs HYPIXEL_API_KEY in your local developer environment.".into());
    }
    let mut key = reqwest::header::HeaderValue::from_str(raw.trim())
        .map_err(|_| "Invalid HYPIXEL_API_KEY format.".to_string())?;
    key.set_sensitive(true);
    Ok(key)
}

#[tauri::command]
fn check_stats_service() -> bool {
    developer_key(std::env::var("HYPIXEL_API_KEY").ok()).is_ok()
}

fn overlay_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(window) = app.get_webview_window("overlay") {
        return Ok(window);
    }
    let settings = read_settings(app)?;
    let window = WebviewWindowBuilder::new(
        app,
        "overlay",
        WebviewUrl::App("index.html?window=overlay".into()),
    )
    .title("Drift Overlay Stats")
    .inner_size(680.0, 300.0)
    .min_inner_size(440.0, 180.0)
    .transparent(true)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(true)
    .build()
    .map_err(|error| error.to_string())?;
    window
        .set_ignore_cursor_events(settings.click_through)
        .map_err(|error| error.to_string())?;
    Ok(window)
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    let config_dir = app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?;
    Ok(config_dir.join("settings.json"))
}

fn cache_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(dir.join("stats.sqlite3"))
}

fn notes_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(dir.join("notes.sqlite3"))
}

fn read_settings(app: &AppHandle) -> Result<OverlaySettings, String> {
    let path = settings_path(app)?;
    if !path.exists() {
        return Ok(OverlaySettings::default());
    }
    let contents = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let settings: OverlaySettings =
        serde_json::from_str(&contents).map_err(|error| error.to_string())?;
    Ok(migrate_settings(settings))
}

fn migrate_settings(mut settings: OverlaySettings) -> OverlaySettings {
    if settings.settings_version < 2 {
        settings.visible_columns = DEFAULT_COLUMNS
            .iter()
            .map(|value| (*value).to_string())
            .collect();
        settings.settings_version = 2;
    }
    if settings.settings_version < 3 {
        settings.launcher = infer_launcher(settings.log_file.as_deref()).to_string();
        settings.log_selection_mode = if settings.launcher == "other" {
            "manual".into()
        } else {
            "auto".into()
        };
        settings.overlay_enabled = true;
        settings.settings_version = 3;
    }
    if settings.visible_columns.is_empty() {
        settings.visible_columns = DEFAULT_COLUMNS
            .iter()
            .map(|value| (*value).to_string())
            .collect();
    }
    settings.theme = match settings.theme.as_str() {
        "dark" => "drift".into(),
        "darker" => "midnight".into(),
        _ => settings.theme,
    };
    settings
}

fn validate_settings(settings: &OverlaySettings) -> Result<(), String> {
    if settings.hotkey.trim().is_empty() {
        return Err("Choose a show/hide hotkey.".into());
    }
    if !(0.25..=1.0).contains(&settings.overlay_opacity) {
        return Err("Overlay opacity must be between 25% and 100%.".into());
    }
    if settings.eula_accepted && !LAUNCHERS.contains(&settings.launcher.as_str()) {
        return Err("Choose the Minecraft launcher you normally use.".into());
    }
    if !matches!(settings.log_selection_mode.as_str(), "auto" | "manual") {
        return Err("Choose automatic or manual log selection.".into());
    }
    if settings.eula_accepted && settings.log_file.is_none() {
        return Err(if settings.log_selection_mode == "auto" {
            "No log was found for that launcher. Launch Minecraft once, refresh, or choose the log manually."
                .into()
        } else {
            "Choose your Minecraft latest.log before finishing setup.".into()
        });
    }
    Ok(())
}

fn infer_launcher(path: Option<&str>) -> &'static str {
    let normalized = path.unwrap_or_default().replace('\\', "/").to_lowercase();
    if normalized.contains(".lunarclient/") {
        "lunar"
    } else if normalized.contains("prismlauncher/") {
        "prism"
    } else if normalized.contains("multimc/") {
        "multimc"
    } else if normalized.contains("minecraft/logs/latest.log") {
        "official"
    } else {
        "other"
    }
}

fn validate_username(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 16
        || !name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return Err(
            "Minecraft usernames must contain 1-16 letters, numbers, or underscores.".into(),
        );
    }
    Ok(())
}

fn validate_player_note(note: &str) -> Result<(), String> {
    if note.chars().count() > 500 {
        return Err("Player notes can contain at most 500 characters.".into());
    }
    Ok(())
}

fn write_settings(app: &AppHandle, settings: &OverlaySettings) -> Result<(), String> {
    let path = settings_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let contents = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    fs::write(path, contents).map_err(|error| error.to_string())
}

fn register_configured_shortcut(app: &AppHandle) -> Result<(), String> {
    let mut settings = read_settings(app)?;
    if app
        .global_shortcut()
        .register(settings.hotkey.as_str())
        .is_err()
    {
        settings.hotkey = OverlaySettings::default().hotkey;
        app.global_shortcut()
            .register(settings.hotkey.as_str())
            .map_err(|error| format!("Could not register Drift's fallback hotkey: {error}"))?;
    }
    // Rewriting also migrates legacy settings by dropping obsolete fields such
    // as the old plaintext personal API key.
    write_settings(app, &settings)?;
    set_click_through(app.clone(), settings.click_through)
}

fn start_watcher_for_path(app: &AppHandle, state: &AppState, path: PathBuf) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!(
            "Minecraft log was not found at {}",
            path.to_string_lossy()
        ));
    }
    let (handle, rx) = LogWatcher::new(path.clone())
        .start_channel()
        .map_err(|error| error.to_string())?;
    let mut watcher_slot = state.watcher.lock().map_err(|error| error.to_string())?;
    *watcher_slot = Some(handle);
    let app_handle = app.clone();
    thread::spawn(move || {
        while let Ok(message) = rx.recv() {
            handle_watcher_message(app_handle.clone(), message);
        }
    });
    update_status(app, format!("Watching {}", path.to_string_lossy()));
    Ok(())
}

fn stop_log_watcher(state: &AppState) -> Result<(), String> {
    let mut watcher_slot = state.watcher.lock().map_err(|error| error.to_string())?;
    *watcher_slot = None;
    Ok(())
}

fn handle_watcher_message(app: AppHandle, message: WatcherMessage) {
    match message {
        WatcherMessage::Status { message, .. } => update_status(&app, message),
        WatcherMessage::Events(events) => {
            for event in events {
                match event {
                    LogEvent::Roster(roster) => handle_roster(app.clone(), roster),
                    LogEvent::Party(party) => handle_party(app.clone(), party),
                    LogEvent::Context { phase, mode, map } => {
                        handle_context(app.clone(), phase, mode, map)
                    }
                    LogEvent::SessionDelta {
                        wins,
                        losses,
                        finals,
                        beds,
                    } => handle_session_delta(app.clone(), wins, losses, finals, beds),
                }
            }
        }
    }
}

fn handle_session_delta(app: AppHandle, wins: i64, losses: i64, finals: i64, beds: i64) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut session) = state.session.lock() {
            session.apply_delta(wins, losses, finals, beds);
            let _ = app.emit("session-updated", session.snapshot());
        }
    }
}

fn update_status(app: &AppHandle, status: String) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut live) = state.live.lock() {
            live.status = status;
            let _ = app.emit("lobby-updated", live.clone());
        }
    }
}

fn handle_roster(app: AppHandle, roster: Vec<RosterIdentity>) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if let Ok(mut live) = state.live.lock() {
        live.players = roster
            .iter()
            .map(|identity| PlayerRow::local(&identity.name, identity.is_party))
            .collect();
        let _ = app.emit("lobby-updated", live.clone());
    };
}

fn handle_party(app: AppHandle, party: Vec<String>) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut live) = state.live.lock() {
            live.party = party.clone();
            for name in &party {
                if !live
                    .players
                    .iter()
                    .any(|row| row.name.eq_ignore_ascii_case(name))
                {
                    live.players.push(PlayerRow::local(name, true));
                }
            }
            for row in &mut live.players {
                row.is_party = party
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&row.name));
            }
            let _ = app.emit("party-updated", party.clone());
            let _ = app.emit("lobby-updated", live.clone());
        }
    }
}

fn handle_context(app: AppHandle, phase: String, mode: Option<String>, map: Option<String>) {
    let context = GameContext { phase, mode, map };
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut live) = state.live.lock() {
            live.context = Some(context.clone());
            let _ = app.emit("game-detected", context);
            let _ = app.emit("lobby-updated", live.clone());
        }
    }
}

fn apply_player_row(app: &AppHandle, row: PlayerRow) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut live) = state.live.lock() {
            if let Some(existing) = live
                .players
                .iter_mut()
                .find(|p| p.name.eq_ignore_ascii_case(&row.name))
            {
                let party = existing.is_party || row.is_party;
                *existing = PlayerRow {
                    is_party: party,
                    ..row
                };
                let _ = app.emit("lobby-updated", live.clone());
            }
        }
    }
}

async fn fetch_player_row(
    app: AppHandle,
    state: &AppState,
    name: String,
    api_key: reqwest::header::HeaderValue,
) -> Result<PlayerRow, String> {
    let key = name.to_lowercase();
    let future = {
        let mut inflight = state.inflight.lock().map_err(|error| error.to_string())?;
        if let Some(existing) = inflight.get(&key) {
            existing.clone()
        } else {
            let client = state.client.clone();
            let limiter = state.limiter.clone();
            let app_for_future = app.clone();
            let name_for_future = name.clone();
            let fut: FetchFuture = async move {
                let _permit = limiter.acquire().await.map_err(|error| error.to_string())?;
                let profile =
                    fetch_profile(app_for_future, client, name_for_future, api_key).await?;
                let row = PlayerRow::from_profile(&profile, false);
                Ok(row)
            }
            .boxed()
            .shared();
            inflight.insert(key.clone(), fut.clone());
            fut
        }
    };
    let result = future.await;
    if let Ok(mut inflight) = state.inflight.lock() {
        inflight.remove(&key);
    }
    result
}

async fn fetch_profile(
    app: AppHandle,
    client: reqwest::Client,
    name: String,
    api_key: reqwest::header::HeaderValue,
) -> Result<PlayerProfile, String> {
    let path = cache_path(&app)?;
    let now = Utc::now();
    let cached_uuid = StatsCache::open(&path)
        .ok()
        .and_then(|cache| cache.cached_uuid(&name, now).ok().flatten());
    if let Some(uuid) = cached_uuid.as_deref() {
        if let Ok(cache) = StatsCache::open(&path) {
            if let Ok(Some(cached)) = cache.cached_profile(uuid, now) {
                if !cached.is_stale {
                    return Ok(cached.profile);
                }
            }
        }
    }

    let uuid = match cached_uuid {
        Some(uuid) => uuid,
        None => fetch_uuid(&client, &name).await?,
    };
    let body = fetch_player(&client, &uuid, api_key).await?;

    let profile = HypixelPlayerParser::parse(&body).map_err(|error| error.to_string())?;
    save_profile_and_uuid(&path, &profile, &name);
    if !uuid.eq_ignore_ascii_case(&profile.uuid) {
        save_profile_and_uuid(&path, &profile, &profile.name);
    }
    Ok(profile)
}

fn save_profile_and_uuid(path: &PathBuf, profile: &PlayerProfile, searched_name: &str) {
    if let Ok(cache) = StatsCache::open(path) {
        let _ = cache.save_profile(profile);
        let _ = cache.save_uuid(&profile.uuid, searched_name);
        let _ = cache.save_uuid(&profile.uuid, &profile.name);
    }
}

async fn fetch_uuid(
    client: &reqwest::Client,
    name: &str,
) -> Result<String, String> {
    let url = format!("https://api.minecraftservices.com/minecraft/profile/lookup/name/{name}");
    let value = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?
        .error_for_status()
        .map_err(|error| error.to_string())?
        .json::<Value>()
        .await
        .map_err(|error| error.to_string())?;
    value
        .get("uuid")
        .or_else(|| value.get("id"))
        .and_then(Value::as_str)
        .or_else(|| value.as_str())
        .map(|uuid| uuid.replace('-', ""))
        .ok_or_else(|| "UUID response did not include a uuid".to_string())
}

fn player_request(
    client: &reqwest::Client,
    uuid: &str,
    key: reqwest::header::HeaderValue,
) -> reqwest::RequestBuilder {
    client.get("https://api.hypixel.net/v2/player")
        .query(&[("uuid", uuid)])
        .header("API-Key", key)
}

async fn fetch_player(
    client: &reqwest::Client,
    uuid: &str,
    key: reqwest::header::HeaderValue,
) -> Result<Vec<u8>, String> {
    let bytes = player_request(client, uuid, key)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| friendly_fetch_error(&error.to_string()))?
        .bytes()
        .await
        .map_err(|_| "Could not read the player response.".to_string())?;
    Ok(bytes.to_vec())
}

fn friendly_fetch_error(error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("403") || lower.contains("401") {
        "Hypixel rejected the key. Check HYPIXEL_API_KEY and restart Drift.".into()
    } else if lower.contains("429") {
        "Stats service is busy. Try again later.".into()
    } else if lower.contains("404") || lower.contains("not found") {
        "No public profile was found."
            .into()
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "Stats lookup timed out. Check your connection and try again.".into()
    } else {
        "Stats are temporarily unavailable for this player.".into()
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let _ = toggle_overlay(app.clone());
                    }
                })
                .build(),
        )
        .setup(|app| {
            register_configured_shortcut(app.handle())?;
            let mut settings = read_settings(app.handle())?;
            let configured = settings
                .log_file
                .as_ref()
                .filter(|path| !path.trim().is_empty())
                .map(PathBuf::from)
                .filter(|path| path.is_file());
            let selected = if settings.eula_accepted {
                configured.or_else(|| {
                    if settings.log_selection_mode == "auto" {
                        logsource::best_log_file_for_launcher(&settings.launcher)
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            if let Some(path) = selected {
                settings.log_file = Some(path.to_string_lossy().into_owned());
                write_settings(app.handle(), &settings)?;
                if let Some(state) = app.try_state::<AppState>() {
                    if let Err(error) = start_watcher_for_path(app.handle(), &state, path) {
                        update_status(app.handle(), error);
                    }
                }
            } else {
                update_status(
                    app.handle(),
                    if settings.eula_accepted {
                        "No Minecraft log found yet. Launch Minecraft, then choose a log in Settings."
                            .into()
                    } else {
                        "Finish first-time setup to choose which Minecraft log Drift may read."
                            .into()
                    },
                );
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            show_overlay,
            hide_overlay,
            toggle_overlay,
            set_click_through,
            get_settings,
            save_settings,
            select_log_file,
            get_live_state,
            get_session_analytics,
            start_log_watcher,
            search_player,
            get_player_note,
            save_player_note,
            check_stats_service,
            logsource::detect_log_files
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_request_keeps_key_out_of_urls_and_debug_output() {
        assert!(developer_key(None).is_err());
        assert!(developer_key(Some("  ".into())).is_err());
        let key = developer_key(Some("fixture-only".into())).unwrap();
        let request = player_request(&reqwest::Client::new(), "test", key).build().unwrap();
        assert_eq!(request.url().as_str(), "https://api.hypixel.net/v2/player?uuid=test");
        assert_eq!(request.headers()["API-Key"], "fixture-only");
        assert!(!format!("{request:?}").contains("fixture-only"));
        assert_eq!(PlayerRow::local("Example", false).status, "local");
    }

    #[test]
    fn legacy_secret_fields_are_discarded_when_settings_are_rewritten() {
        let settings: OverlaySettings = serde_json::from_value(serde_json::json!({
            "hotkey": "CommandOrControl+Shift+O",
            "devApiKey": "must-not-survive",
            "proxyBaseUrl": "https://example.invalid",
            "ownIgn": "old-name"
        }))
        .expect("legacy settings should still deserialize");

        let rewritten =
            serde_json::to_value(migrate_settings(settings)).expect("settings should serialize");
        assert_eq!(
            rewritten.get("settingsVersion"),
            Some(&serde_json::json!(3))
        );
        assert_eq!(
            rewritten.get("visibleColumns"),
            Some(&serde_json::json!([
                "name",
                "stars",
                "fkdr",
                "wlr",
                "winstreak",
                "power"
            ]))
        );
        assert!(rewritten.get("devApiKey").is_none());
        assert!(rewritten.get("proxyBaseUrl").is_none());
        assert!(rewritten.get("ownIgn").is_none());
        assert_eq!(rewritten.get("launcher"), Some(&serde_json::json!("other")));
        assert_eq!(
            rewritten.get("logSelectionMode"),
            Some(&serde_json::json!("manual"))
        );
    }

    #[test]
    fn session_tracker_uses_end_of_game_deltas() {
        let mut tracker = SessionTracker::default();
        tracker.apply_delta(1, 0, 4, 2);
        tracker.apply_delta(1, 0, 2, 1);
        assert_eq!(tracker.snapshot().streak, 2);

        tracker.apply_delta(0, 1, 1, 0);
        let snapshot = tracker.snapshot();
        assert_eq!((snapshot.wins, snapshot.losses), (2, 1));
        assert_eq!((snapshot.finals, snapshot.beds), (7, 3));
        assert_eq!(snapshot.streak, 0);
    }

    #[test]
    fn usernames_and_user_facing_errors_are_bounded() {
        assert!(validate_username("Technoblade").is_ok());
        assert!(validate_username("bad-name").is_err());
        assert!(validate_username("seventeen_chars__").is_err());
        assert!(friendly_fetch_error("HTTP 429").contains("busy"));
        assert!(friendly_fetch_error("request timed out").contains("timed out"));
        assert!(validate_player_note("Useful teammate").is_ok());
        assert!(validate_player_note(&"x".repeat(501)).is_err());
    }

    #[test]
    fn launcher_is_inferred_from_existing_log_paths() {
        assert_eq!(
            infer_launcher(Some("/Users/test/.lunarclient/profiles/1/logs/latest.log")),
            "lunar"
        );
        assert_eq!(
            infer_launcher(Some("C:\\Users\\test\\AppData\\Roaming\\PrismLauncher\\instances\\bw\\.minecraft\\logs\\latest.log")),
            "prism"
        );
        assert_eq!(infer_launcher(Some("/tmp/custom.log")), "other");
    }
}
