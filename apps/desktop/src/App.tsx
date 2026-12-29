import { useEffect, useMemo, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

type Tab = "live" | "players" | "settings" | "about";
type PlayerStatus = "local" | "ready" | "unknown" | "error";

type Settings = {
  settingsVersion: number;
  hotkey: string;
  clickThrough: boolean;
  eulaAccepted: boolean;
  launcher: string;
  logSelectionMode: "auto" | "manual";
  logFile: string | null;
  overlayEnabled: boolean;
  overlayOpacity: number;
  theme: string;
  visibleColumns: string[];
  sortKey: string;
  sortDesc: boolean;
};

type PlayerRow = {
  name: string;
  uuid: string | null;
  rank: string;
  stars: number;
  fkdr: number;
  wlr: number;
  bblr: number;
  wins: number;
  finals: number;
  beds: number;
  winstreak: number | null;
  power: number;
  isParty: boolean;
  status: PlayerStatus;
  error: string | null;
};

type GameContext = { phase: string; mode: string | null; map: string | null };
type LiveState = { players: PlayerRow[]; party: string[]; context: GameContext | null; status: string };
type SessionAnalytics = {
  startedAt: string;
  durationSeconds: number;
  wins: number;
  losses: number;
  finals: number;
  beds: number;
  streak: number;
};

type ColumnKey = "rank" | "name" | "stars" | "fkdr" | "wlr" | "bblr" | "wins" | "finals" | "winstreak" | "power";

type Column = { key: ColumnKey; label: string; value: (row: PlayerRow) => string | number };

const columns: Column[] = [
  { key: "rank", label: "Tag", value: (row) => row.rank },
  { key: "name", label: "Name", value: (row) => row.name },
  { key: "stars", label: "Stars", value: (row) => row.stars },
  { key: "fkdr", label: "FKDR", value: (row) => formatNumber(row.fkdr) },
  { key: "wlr", label: "WLR", value: (row) => formatNumber(row.wlr) },
  { key: "bblr", label: "BBLR", value: (row) => formatNumber(row.bblr) },
  { key: "wins", label: "Wins", value: (row) => row.wins },
  { key: "finals", label: "Finals", value: (row) => row.finals },
  { key: "winstreak", label: "WS", value: (row) => row.winstreak ?? "—" },
  { key: "power", label: "Power", value: (row) => formatNumber(row.power) },
];

const defaultSettings: Settings = {
  settingsVersion: 3,
  hotkey: "CommandOrControl+Shift+O",
  clickThrough: false,
  eulaAccepted: false,
  launcher: "",
  logSelectionMode: "auto",
  logFile: null,
  overlayEnabled: true,
  overlayOpacity: 0.82,
  theme: "drift",
  visibleColumns: ["name", "stars", "fkdr", "wlr", "winstreak", "power"],
  sortKey: "power",
  sortDesc: true,
};

const emptyLive: LiveState = { players: [], party: [], context: null, status: "Ready" };
const emptySession: SessionAnalytics = {
  startedAt: new Date().toISOString(),
  durationSeconds: 0,
  wins: 0,
  losses: 0,
  finals: 0,
  beds: 0,
  streak: 0,
};

function App() {
  const windowKind = useMemo(() => new URLSearchParams(window.location.search).get("window") === "overlay" ? "overlay" : "main", []);

  useEffect(() => {
    document.documentElement.dataset.window = windowKind;
    document.body.dataset.window = windowKind;
  }, [windowKind]);

  if (!isTauri()) return <Demo />;
  return windowKind === "overlay" ? <OverlayWindow /> : <MainWindow />;
}

function Demo() {
  const [settings, setSettings] = useState(defaultSettings);
  const players: PlayerRow[] = ["CobaltFox", "DustyOrbit", "CoralKite", "LimeArc"].map((name, index) => ({
    name, uuid: null, rank: "", isParty: index === 1, status: "ready", error: null,
    stars: [216, 85, 123, 46][index], fkdr: [4.8, 2.7, 3.9, 1.6][index],
    wlr: [2.3, 1.9, 2.1, 0.9][index], winstreak: [7, 2, 4, 1][index],
    power: [82, 56, 64, 38][index], bblr: 0, wins: 0, finals: 0, beds: 0,
  }));
  const session = { ...emptySession, durationSeconds: 1632, wins: 4, losses: 2, finals: 12, beds: 5, streak: 3 };
  return (
    <main className="app-shell">
      <header className="hero">
        <img className="brand-wordmark" src="/drift-wordmark-flat.svg" alt="Drift Overlay" width="224" height="84" />
        <p className="muted">Fictional match · Select a column to sort</p>
      </header>
      <section className="panel">
        <Overview live={{ ...emptyLive, players, context: { phase: "In game", mode: "Doubles", map: "Sample arena" } }}
          session={session} settings={settings} setSettings={setSettings}
          status="Offline demo" serviceStatus="Sample data" />
      </section>
    </main>
  );
}

function MainWindow() {
  const [activeTab, setActiveTab] = useState<Tab>("live");
  const { settings, setSettings, settingsReady, live, session, status, setStatus } = useAppData();
  const [logFiles, setLogFiles] = useState<string[]>([]);
  const [serviceStatus, setServiceStatus] = useState("Checking stats service…");

  useEffect(() => {
    document.documentElement.dataset.theme = settings.theme;
  }, [settings.theme]);

  useEffect(() => {
    if (!settings.launcher || settings.logSelectionMode !== "auto") {
      setLogFiles([]);
      return;
    }
    void invoke<string[]>("detect_log_files", { launcher: settings.launcher })
      .then(setLogFiles)
      .catch((error: unknown) => setStatus(String(error)));
  }, [settings.launcher, settings.logSelectionMode, setStatus]);

  useEffect(() => {
    void invoke<boolean>("check_stats_service")
      .then((configured) => setServiceStatus(configured ? "Manual lookup configured" : "Local only · HYPIXEL_API_KEY unset"))
      .catch(() => setServiceStatus("Unavailable · stats lookups may fail"));
  }, []);

  async function saveSettings(nextSettings = settings) {
    try {
      const savedSettings = await invoke<Settings>("save_settings", { settings: nextSettings });
      setSettings({ ...defaultSettings, ...savedSettings });
      setStatus("Settings saved");
      return null;
    } catch (error) {
      const message = String(error);
      setStatus(message);
      return message;
    }
  }

  async function setOverlayEnabled(enabled: boolean) {
    const error = await saveSettings({ ...settings, overlayEnabled: enabled });
    if (!error) setStatus(enabled ? "Overlay enabled" : "Overlay disabled");
  }

  async function prepareOverlayMove() {
    const error = await saveSettings({ ...settings, overlayEnabled: true, clickThrough: false });
    if (!error) setStatus("Overlay unlocked. Drag the bar labeled ‘Click here to drag and move’.");
  }

  if (!settingsReady) return <LoadingScreen />;

  if (!settings.eulaAccepted) {
    return <FirstRun settings={settings} serviceStatus={serviceStatus} onComplete={saveSettings} />;
  }

  const tabs: Tab[] = ["live", "players", "settings", "about"];

  return (
    <main className="app-shell">
      <header className="hero">
        <div>
          <p className="eyebrow">Ready when the match starts</p>
          <h1 className="hero-title">
            <img className="brand-wordmark" src="/drift-wordmark-flat.svg" alt="Drift Overlay" width="224" height="84" />
          </h1>
          <p className="muted">Run <strong>/who</strong> in BedWars. Use Players for individual searches.</p>
        </div>
        <div className="actions">
          <button onClick={() => void prepareOverlayMove()}>Move overlay</button>
          <button className={settings.overlayEnabled ? "secondary" : ""} onClick={() => void setOverlayEnabled(!settings.overlayEnabled)}>
            {settings.overlayEnabled ? "Disable overlay" : "Enable overlay"}
          </button>
        </div>
      </header>

      <nav className="tabs" aria-label="Main sections">
        {tabs.map((tab) => (
          <button className={activeTab === tab ? "active" : ""} key={tab} onClick={() => setActiveTab(tab)}>
            {tab[0].toUpperCase() + tab.slice(1)}
          </button>
        ))}
      </nav>

      <section className="panel">
        {activeTab === "live" && <Overview live={live} session={session} settings={settings} setSettings={(next) => { setSettings(next); void saveSettings(next); }} status={status} serviceStatus={serviceStatus} />}
        {activeTab === "players" && <SearchCompare />}
        {activeTab === "settings" && (
          <SettingsTab
            settings={settings}
            setSettings={setSettings}
            saveSettings={() => void saveSettings()}
            logFiles={logFiles}
            refreshLogs={() => void invoke<string[]>("detect_log_files", { launcher: settings.launcher }).then(setLogFiles).catch((error: unknown) => setStatus(String(error)))}
            pickLog={() => invoke<string | null>("select_log_file")}
            serviceStatus={serviceStatus}
          />
        )}
        {activeTab === "about" && <About />}
      </section>
    </main>
  );
}

function useAppData() {
  const [settings, setSettings] = useState<Settings>(defaultSettings);
  const [settingsReady, setSettingsReady] = useState(false);
  const [live, setLive] = useState<LiveState>(emptyLive);
  const [session, setSession] = useState<SessionAnalytics>(emptySession);
  const [status, setStatus] = useState("Ready");

  useEffect(() => {
    void Promise.all([
      invoke<Settings>("get_settings"),
      invoke<LiveState>("get_live_state"),
      invoke<SessionAnalytics>("get_session_analytics"),
    ])
      .then(([loadedSettings, loadedLive, loadedSession]) => {
        setSettings({ ...defaultSettings, ...loadedSettings });
        setLive(loadedLive);
        setSession(loadedSession);
        setStatus(loadedLive.status);
      })
      .catch((error: unknown) => setStatus(String(error)))
      .finally(() => setSettingsReady(true));
  }, []);

  useEffect(() => {
    const unlisteners = [
      listen<LiveState>("lobby-updated", (event) => {
        setLive(event.payload);
        setStatus(event.payload.status);
      }),
      listen<SessionAnalytics>("session-updated", (event) => setSession(event.payload)),
      listen<Settings>("settings-updated", (event) => setSettings({ ...defaultSettings, ...event.payload })),
    ];
    return () => {
      void Promise.all(unlisteners).then((callbacks) => callbacks.forEach((callback) => callback()));
    };
  }, []);

  useEffect(() => {
    const updateDuration = () => setSession((current) => {
      const startedAt = Date.parse(current.startedAt);
      if (!Number.isFinite(startedAt)) return current;
      const durationSeconds = Math.max(0, Math.floor((Date.now() - startedAt) / 1000));
      return durationSeconds === current.durationSeconds ? current : { ...current, durationSeconds };
    });
    updateDuration();
    // The UI displays whole minutes, so a 15-second tick keeps it current without
    // forcing the entire window to re-render every second while Minecraft runs.
    const interval = window.setInterval(updateDuration, 15_000);
    return () => window.clearInterval(interval);
  }, []);

  return { settings, setSettings, settingsReady, live, session, status, setStatus };
}

function LoadingScreen() {
  return (
    <main className="app-shell center-shell">
      <section className="card loading-card">
        <img className="brand-mark first-run-mark" src="/drift-icon.svg" alt="" width="64" height="64" aria-hidden="true" />
        <p className="eyebrow">Starting Drift</p>
        <h1>Loading your setup…</h1>
      </section>
    </main>
  );
}

function FirstRun({ settings, serviceStatus, onComplete }: { settings: Settings; serviceStatus: string; onComplete: (settings: Settings) => Promise<string | null> }) {
  const [draft, setDraft] = useState<Settings>({ ...settings, launcher: "", logSelectionMode: "auto", logFile: null, overlayEnabled: true });
  const [detectedLogs, setDetectedLogs] = useState<string[]>([]);
  const [message, setMessage] = useState("Choose the launcher you normally use.");
  const [picking, setPicking] = useState(false);

  useEffect(() => {
    if (!draft.launcher || draft.launcher === "other" || draft.logSelectionMode !== "auto") {
      setDetectedLogs([]);
      return;
    }
    let active = true;
    setMessage("Looking for that launcher's latest log…");
    void invoke<string[]>("detect_log_files", { launcher: draft.launcher })
      .then((paths) => {
        if (!active) return;
        setDetectedLogs(paths);
        setMessage(paths.length > 0
          ? `Found ${paths.length} log${paths.length === 1 ? "" : "s"}. Drift will use the newest one.`
          : "No log found yet. Launch Minecraft once, then try again or choose the file yourself.");
      })
      .catch((error: unknown) => {
        if (active) setMessage(`Could not check logs: ${String(error)}`);
      });
    return () => { active = false; };
  }, [draft.launcher, draft.logSelectionMode]);

  function chooseLauncher(launcher: string) {
    setDraft((current) => ({
      ...current,
      launcher,
      logSelectionMode: launcher === "other" ? "manual" : current.logSelectionMode,
      logFile: null,
    }));
  }

  function chooseMode(logSelectionMode: "auto" | "manual") {
    setDraft((current) => ({ ...current, logSelectionMode, logFile: null }));
    setMessage(logSelectionMode === "auto"
      ? "Drift will look only in the normal log location for your launcher."
      : "Choose the launcher's latest.log file to continue.");
  }

  async function pickManualLog() {
    setPicking(true);
    try {
      const selected = await invoke<string | null>("select_log_file");
      if (selected) {
        setDraft((current) => ({ ...current, logFile: selected }));
        setMessage("Log selected. Drift will read this file locally while Minecraft runs.");
      }
    } catch (error) {
      setMessage(`Could not choose that log: ${String(error)}`);
    } finally {
      setPicking(false);
    }
  }

  async function finishSetup() {
    if (!selectedLog) return;
    setMessage("Saving your setup…");
    const error = await onComplete({ ...draft, eulaAccepted: true, logFile: selectedLog });
    if (error) setMessage(`Setup could not be saved: ${error}`);
  }

  const selectedLog = draft.logSelectionMode === "auto" ? detectedLogs[0] ?? null : draft.logFile;
  const canFinish = Boolean(draft.launcher && selectedLog);

  return (
    <main className="app-shell center-shell">
      <section className="card onboarding-card">
        <img className="brand-mark first-run-mark" src="/drift-icon.svg" alt="" width="64" height="64" aria-hidden="true" />
        <p className="eyebrow">First-time setup</p>
        <h1>Make Drift yours</h1>

        <section className="setup-question">
          <div className="question-heading"><span>1</span><div><h2>Which launcher do you usually use?</h2><p>Drift uses this only to find the local chat log that contains BedWars roster events. You can always change it in Settings.</p></div></div>
          <label className="launcher-label">Minecraft launcher
            <select aria-label="Minecraft launcher" value={draft.launcher} onChange={(event) => chooseLauncher(event.currentTarget.value)}>
              <option value="">Choose your launcher…</option>
              <option value="lunar">Lunar Client</option>
              <option value="official">Official Minecraft Launcher</option>
              <option value="prism">Prism Launcher</option>
              <option value="multimc">MultiMC</option>
              <option value="other">Other launcher</option>
            </select>
          </label>
        </section>

        <section className={`setup-question ${draft.launcher ? "" : "disabled-section"}`}>
          <div className="question-heading"><span>2</span><div><h2>How should Drift find your chat log?</h2><p>The log stays on your computer. Drift reads recognized BedWars events and never uploads your full chat log.</p></div></div>
          <div className="choice-grid" role="radiogroup" aria-label="Log selection method">
            <label className={`choice-card ${draft.logSelectionMode === "auto" ? "selected" : ""}`}>
              <input type="radio" name="log-mode" value="auto" checked={draft.logSelectionMode === "auto"} disabled={!draft.launcher || draft.launcher === "other"} onChange={() => chooseMode("auto")} />
              <span><strong>Find it automatically <em>Recommended</em></strong><small>Drift checks the normal log location for your selected launcher.</small></span>
            </label>
            <label className={`choice-card ${draft.logSelectionMode === "manual" ? "selected" : ""}`}>
              <input type="radio" name="log-mode" value="manual" checked={draft.logSelectionMode === "manual"} disabled={!draft.launcher} onChange={() => chooseMode("manual")} />
              <span><strong>Select it myself <em className="neutral">Not recommended</em></strong><small>You choose the launcher's logs/latest.log file.</small></span>
            </label>
          </div>
          {draft.logSelectionMode === "manual" && draft.launcher ? <button className="secondary" disabled={picking} onClick={() => void pickManualLog()}>{picking ? "Opening file picker…" : draft.logFile ? "Choose a different log" : "Choose latest.log"}</button> : null}
          <div className={`setup-status ${selectedLog ? "success" : ""}`} aria-live="polite">
            <span className="status-dot" />
            <div><strong>{message}</strong>{selectedLog ? <small>{selectedLog}</small> : null}</div>
          </div>
        </section>

        <section className="setup-question compact-question">
          <div className="question-heading"><span>3</span><div><h2>Start with the overlay enabled?</h2><p>You can disable it from the main screen or Settings. When click-through is off, drag its top bar to move it anywhere.</p></div></div>
          <label className="switch-row"><input type="checkbox" checked={draft.overlayEnabled} onChange={(event) => setDraft({ ...draft, overlayEnabled: event.currentTarget.checked })} /><span>{draft.overlayEnabled ? "Overlay enabled" : "Overlay disabled"}</span></label>
        </section>

        <div className="setup-footer">
          <div><p><span className="status-dot" /> Stats service: {serviceStatus}</p><p className="muted">In BedWars, run <strong>/who</strong>. Drift is unofficial and never injects into Minecraft.</p></div>
          <button disabled={!canFinish} onClick={() => void finishSetup()}>Finish setup</button>
        </div>
      </section>
    </main>
  );
}

function Overview({ live, session, settings, setSettings, status, serviceStatus }: {
  live: LiveState;
  session: SessionAnalytics;
  settings: Settings;
  setSettings: (settings: Settings) => void;
  status: string;
  serviceStatus: string;
}) {
  return (
    <div className="stack">
      <div className="grid">
        <article className="card">
          <h2>Session</h2>
          <div className="metric-grid">
            <Metric label="Duration" value={formatDuration(session.durationSeconds)} />
            <Metric label="Games" value={session.wins + session.losses} />
            <Metric label="Wins" value={session.wins} />
            <Metric label="Losses" value={session.losses} />
            <Metric label="Finals" value={session.finals} />
            <Metric label="Beds" value={session.beds} />
            <Metric label="Streak" value={session.streak} />
          </div>
        </article>
        <article className="card">
          <h2>Connection</h2>
          <p><span className="status-dot" /> {status}</p>
          <p className="muted">{live.context ? [live.context.phase, live.context.mode, live.context.map].filter(Boolean).join(" · ") : "Waiting for BedWars log events."}</p>
          <p className="muted">Stats: {serviceStatus}</p>
        </article>
      </div>
      {live.players.length === 0 ? <section className="card quick-start"><div><p className="eyebrow">Next step</p><h2>Join BedWars and run /who</h2><p className="muted">Drift reads the visible roster from your local Minecraft log. It never injects into the game or sends commands for you.</p></div><span className="hotkey-chip">{settings.hotkey}</span></section> : null}
      <StatsTable rows={live.players} settings={settings} onSort={(sortKey) => setSettings({ ...settings, sortKey, sortDesc: settings.sortKey === sortKey ? !settings.sortDesc : true })} />
    </div>
  );
}

function SettingsTab({ settings, setSettings, saveSettings, logFiles, refreshLogs, pickLog, serviceStatus }: {
  settings: Settings;
  setSettings: (settings: Settings) => void;
  saveSettings: () => void;
  logFiles: string[];
  refreshLogs: () => void;
  pickLog: () => Promise<string | null>;
  serviceStatus: string;
}) {
  const update = <K extends keyof Settings>(key: K, value: Settings[K]) => setSettings({ ...settings, [key]: value });

  async function chooseManualLog() {
    try {
      const path = await pickLog();
      if (path) setSettings({ ...settings, logSelectionMode: "manual", logFile: path });
    } catch (error) {
      console.error("Could not select Minecraft log", error);
    }
  }

  return (
    <div className="settings-grid">
      <section className="settings-form">
        <h2>Minecraft connection</h2>
        <p className="muted">Drift uses this to read recognized BedWars events from your local chat log. The full log is never uploaded.</p>
        <label>Launcher
          <select value={settings.launcher} onChange={(event) => setSettings({ ...settings, launcher: event.currentTarget.value, logSelectionMode: event.currentTarget.value === "other" ? "manual" : settings.logSelectionMode, logFile: null })}>
            <option value="lunar">Lunar Client</option>
            <option value="official">Official Minecraft Launcher</option>
            <option value="prism">Prism Launcher</option>
            <option value="multimc">MultiMC</option>
            <option value="other">Other launcher</option>
          </select>
        </label>
        <fieldset className="mode-fieldset">
          <legend>Log selection</legend>
          <label className="checkbox-row"><input type="radio" name="settings-log-mode" checked={settings.logSelectionMode === "auto"} disabled={settings.launcher === "other"} onChange={() => setSettings({ ...settings, logSelectionMode: "auto", logFile: null })} /> Automatic (recommended)</label>
          <label className="checkbox-row"><input type="radio" name="settings-log-mode" checked={settings.logSelectionMode === "manual"} onChange={() => setSettings({ ...settings, logSelectionMode: "manual", logFile: null })} /> Select it myself</label>
        </fieldset>
        <div className="path-list card-lite">
          {settings.logSelectionMode === "auto" ? (
            <>
              <button className="secondary compact" onClick={refreshLogs}>Refresh auto-detect</button>
              {logFiles.length === 0 ? <p className="muted">No log found for this launcher. Launch Minecraft once, refresh, or select it yourself.</p> : <><p className="muted">Newest detected log:</p><code>{logFiles[0]}</code></>}
            </>
          ) : (
            <>
              <button className="secondary compact" onClick={() => void chooseManualLog()}>{settings.logFile ? "Choose a different log" : "Choose latest.log"}</button>
              <code>{settings.logFile ?? "No log selected"}</code>
            </>
          )}
        </div>
        <label>Show/hide hotkey<input value={settings.hotkey} onChange={(event) => update("hotkey", event.currentTarget.value)} /></label>
        <label>Theme<select value={settings.theme} onChange={(event) => update("theme", event.currentTarget.value)}><option value="drift">Drift</option><option value="drift-violet">Drift Violet</option><option value="midnight">Midnight</option><option value="amber">Amber</option></select></label>
      </section>

      <section className="settings-form">
        <h2>Overlay</h2>
        <label className="checkbox-row"><input checked={settings.overlayEnabled} type="checkbox" onChange={(event) => update("overlayEnabled", event.currentTarget.checked)} /> Enable overlay</label>
        <p className={settings.clickThrough ? "warning" : "muted"}>{settings.clickThrough ? "Click-through is on, so the overlay ignores the mouse. Use Move overlay in the top-right of the main window to unlock it." : "Drag the top bar labeled ‘Click here to drag and move’ to place the overlay anywhere."}</p>
        <label>Opacity ({Math.round(settings.overlayOpacity * 100)}%)<input min="0.25" max="1" step="0.05" type="range" value={settings.overlayOpacity} onChange={(event) => update("overlayOpacity", Number(event.currentTarget.value))} /></label>
        <label className="checkbox-row"><input checked={settings.clickThrough} type="checkbox" onChange={(event) => update("clickThrough", event.currentTarget.checked)} /> Click-through overlay</label>
        <label>Default sort<select value={settings.sortKey} onChange={(event) => update("sortKey", event.currentTarget.value)}>{columns.map((column) => <option value={column.key} key={column.key}>{column.label}</option>)}</select></label>
        <label className="checkbox-row"><input checked={settings.sortDesc} type="checkbox" onChange={(event) => update("sortDesc", event.currentTarget.checked)} /> Descending sort</label>
        <fieldset>
          <legend>Visible columns</legend>
          {columns.map((column) => (
            <label className="checkbox-row" key={column.key}>
              <input checked={settings.visibleColumns.includes(column.key)} type="checkbox" onChange={(event) => {
                const visibleColumns = event.currentTarget.checked ? [...settings.visibleColumns, column.key] : settings.visibleColumns.filter((key) => key !== column.key);
                update("visibleColumns", visibleColumns.length ? visibleColumns : ["name"]);
              }} />
              {column.label}
            </label>
          ))}
        </fieldset>
      </section>

      <section className="settings-form wide">
        <h2>Save & health</h2>
        <p><span className="status-dot" /> Stats service: {serviceStatus}</p>
        <p className="muted">Rosters stay local. For manual searches, developers can set HYPIXEL_API_KEY at launch in their own build.</p>
        <button onClick={saveSettings}>Save settings</button>
      </section>
    </div>
  );
}

function OverlayWindow() {
  const { settings, settingsReady, live } = useAppData();
  useEffect(() => {
    document.documentElement.dataset.theme = settings.theme;
  }, [settings.theme]);
  async function startOverlayDrag(event: React.MouseEvent<HTMLDivElement>) {
    if (event.button !== 0 || settings.clickThrough) return;
    event.preventDefault();
    await getCurrentWindow().startDragging();
  }
  if (!settingsReady || !settings.overlayEnabled) return null;
  return (
    <main className="overlay-root">
      <section className="stats-panel" style={{ opacity: settings.overlayOpacity }}>
        <div className="stats-header" data-tauri-drag-region onMouseDown={(event) => void startOverlayDrag(event)}><span className="stats-brand" data-tauri-drag-region><img src="/drift-icon.svg" alt="" width="20" height="20" aria-hidden="true" />Drift Overlay</span><span className="drag-hint" data-tauri-drag-region>Click here to drag and move</span><strong data-tauri-drag-region>{live.context?.mode ?? "BedWars"}</strong></div>
        <StatsTable rows={live.players} settings={settings} compact />
      </section>
    </main>
  );
}

function StatsTable({ rows, settings, compact = false, onSort }: { rows: PlayerRow[]; settings: Settings; compact?: boolean; onSort?: (key: string) => void }) {
  const visible = columns.filter((column) => settings.visibleColumns.includes(column.key));
  const sorted = sortRows(rows, settings.sortKey, settings.sortDesc);
  return (
    <article className={compact ? "table-card compact-table" : "card table-card"}>
      {!compact ? <h2>Live roster</h2> : null}
      {sorted.length === 0 ? <p className="muted">Waiting for /who, party, or queue roster events.</p> : (
        <table className="stats-table">
          <thead><tr>{visible.map((column) => <th key={column.key}>{compact ? <span className="th-label">{column.label}{settings.sortKey === column.key ? settings.sortDesc ? " ↓" : " ↑" : ""}</span> : <button className="th-button" onClick={() => onSort?.(column.key)}>{column.label}{settings.sortKey === column.key ? settings.sortDesc ? " ↓" : " ↑" : ""}</button>}</th>)}</tr></thead>
          <tbody>{sorted.map((row) => <tr key={`${row.name}-${row.uuid ?? row.status}`} className={`${row.isParty ? "party" : ""} ${row.status}`} title={row.error ?? (row.status === "unknown" ? "Profile unavailable." : undefined)}>{visible.map((column) => <td key={column.key} className={tierClass(row, column.key)}>{renderCell(row, column)}</td>)}</tr>)}</tbody>
        </table>
      )}
    </article>
  );
}

function SearchCompare() {
  const [leftName, setLeftName] = useState("");
  const [rightName, setRightName] = useState("");
  const [left, setLeft] = useState<PlayerRow | null>(null);
  const [right, setRight] = useState<PlayerRow | null>(null);
  const [message, setMessage] = useState("Look up one player at a time. Matching roster rows update after a search.");

  async function lookup(name: string, side: "left" | "right") {
    if (!name.trim()) return;
    setMessage(`Fetching ${name}…`);
    try {
      const row = await invoke<PlayerRow>("search_player", { name });
      if (side === "left") setLeft(row); else setRight(row);
      setMessage("Compare loaded.");
    } catch (error) {
      setMessage(String(error));
    }
  }

  return (
    <section className="card">
      <h2>Search & Compare</h2>
      <div className="compare-inputs">
        <label>Player A<input value={leftName} onChange={(event) => setLeftName(event.currentTarget.value)} onKeyDown={(event) => { if (event.key === "Enter") void lookup(leftName, "left"); }} /></label>
        <button onClick={() => void lookup(leftName, "left")}>Fetch A</button>
        <label>Player B<input value={rightName} onChange={(event) => setRightName(event.currentTarget.value)} onKeyDown={(event) => { if (event.key === "Enter") void lookup(rightName, "right"); }} /></label>
        <button onClick={() => void lookup(rightName, "right")}>Fetch B</button>
      </div>
      <p className="muted">{message}</p>
      <div className="grid two">{left ? <PlayerCard row={left} /> : null}{right ? <PlayerCard row={right} /> : null}</div>
    </section>
  );
}

function PlayerCard({ row }: { row: PlayerRow }) {
  return <article className="card-lite player-card"><h3>{row.rank} {row.name}</h3><div className="player-metrics"><Metric label="Stars" value={row.stars} /><Metric label="FKDR" value={formatNumber(row.fkdr)} /><Metric label="WLR" value={formatNumber(row.wlr)} /><Metric label="Power" value={formatNumber(row.power)} /></div><PlayerNote name={row.name} /></article>;
}

function PlayerNote({ name }: { name: string }) {
  const [note, setNote] = useState("");
  const [savedNote, setSavedNote] = useState("");
  const [message, setMessage] = useState("Loading local note…");

  useEffect(() => {
    let active = true;
    setNote("");
    setSavedNote("");
    setMessage("Loading local note…");
    void invoke<string | null>("get_player_note", { name })
      .then((loaded) => {
        if (!active) return;
        const value = loaded ?? "";
        setNote(value);
        setSavedNote(value);
        setMessage(value ? "Saved only on this device." : "Private to this device. Nothing saved yet.");
      })
      .catch((error: unknown) => {
        if (active) setMessage(`Could not load note: ${String(error)}`);
      });
    return () => { active = false; };
  }, [name]);

  async function saveNote() {
    setMessage("Saving…");
    try {
      await invoke("save_player_note", { name, note });
      const normalized = note.trim();
      setNote(normalized);
      setSavedNote(normalized);
      setMessage(normalized ? "Saved only on this device." : "Local note removed.");
    } catch (error) {
      setMessage(`Could not save note: ${String(error)}`);
    }
  }

  return (
    <section className="player-note">
      <div className="player-note-heading"><strong>Private note</strong><span>{note.length}/500</span></div>
      <textarea
        aria-label={`Private note for ${name}`}
        maxLength={500}
        placeholder="Teammate, playstyle, or reminder…"
        rows={3}
        value={note}
        onChange={(event) => setNote(event.currentTarget.value)}
        onKeyDown={(event) => { if ((event.metaKey || event.ctrlKey) && event.key === "Enter") void saveNote(); }}
      />
      <div className="player-note-footer">
        <span className="muted" aria-live="polite">{message}</span>
        <button className="secondary compact" disabled={note.trim() === savedNote} onClick={() => void saveNote()}>Save note</button>
      </div>
    </section>
  );
}

function Metric({ label, value }: { label: string; value: string | number }) {
  return <div className="metric"><span>{label}</span><strong>{value}</strong></div>;
}

function About() {
  return (
    <article className="card about-card">
      <img className="brand-mark about-mark" src="/drift-icon.svg" alt="" width="72" height="72" aria-hidden="true" />
      <div>
        <h2>About</h2>
        <p className="muted">Version 0.2.1</p>
        <p>Drift Overlay parses local Minecraft logs, and looks up individual profiles only when you request them.</p>
        <p className="muted">MIT · Tron3398-AI. This project is independent and not affiliated with Mojang, Microsoft, or Hypixel.</p>
      </div>
    </article>
  );
}

function sortRows(rows: PlayerRow[], key: string, desc: boolean) {
  return [...rows].sort((a, b) => {
    const av = valueForSort(a, key);
    const bv = valueForSort(b, key);
    const result = typeof av === "string" || typeof bv === "string" ? String(av).localeCompare(String(bv)) : av - bv;
    return desc ? -result : result;
  });
}

function valueForSort(row: PlayerRow, key: string): string | number {
  if (key === "rank" || key === "name") return row[key];
  if (key === "winstreak") return row.winstreak ?? -1;
  if (key in row) return Number(row[key as keyof PlayerRow]) || 0;
  return 0;
}

function renderCell(row: PlayerRow, column: Column) {
  if (row.status === "local" && column.key !== "name") return "—";
  if ((row.status === "unknown" || row.status === "error") && column.key !== "name") return row.status === "error" ? "!" : "?";
  if (column.key === "name") return <span>{row.isParty ? "★ " : ""}{row.name}{row.status === "unknown" ? " (unknown)" : row.status === "error" ? " (retry)" : ""}</span>;
  return column.value(row);
}

function tierClass(row: PlayerRow, key: ColumnKey) {
  const value = key === "power" ? row.power : key === "fkdr" ? row.fkdr : key === "wlr" ? row.wlr : key === "bblr" ? row.bblr : 0;
  if (value >= 75 || (key !== "power" && value >= 8)) return "tier hot";
  if (value >= 45 || (key !== "power" && value >= 3)) return "tier warm";
  return "";
}

function formatNumber(value: number) {
  return Number.isFinite(value) ? value.toFixed(2) : "0.00";
}

function formatDuration(seconds: number) {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  return hours > 0 ? `${hours}h ${minutes}m` : `${minutes}m`;
}

export default App;
