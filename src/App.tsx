import { useCallback, useEffect, useState } from 'react';
import { Download, Loader2, X } from 'lucide-react';
import { Modal } from './components/Modal';
import { Sidebar, type View } from './components/Sidebar';
import { TelemetryBar } from './components/TelemetryBar';
import { SpecularButton } from './components/ui/SpecularButton';
import { AccountsView } from './views/AccountsView';
import { GamesView } from './views/GamesView';
import { SessionsView } from './views/SessionsView';
import { SettingsView } from './views/SettingsView';
import { accountError, desktop, launcher, optimizer, updaterApi } from './lib/tauri';
import { useDesktop } from './lib/useDesktop';
import type { LauncherStatusDto, LayoutOptions, SessionAction, UpdateStateSnapshot, WindowSize } from './types/ipc';

const VIEW_ORDER: View[] = ['games', 'sessions', 'accounts', 'settings'];

export default function App() {
  const [view, setView] = useState<View>('games');
  const [theme, setTheme] = useState<'dark' | 'light'>(() =>
    localStorage.getItem('rbxdeck-theme') === 'light' ? 'light' : 'dark',
  );
  const { snapshot, error, refresh } = useDesktop();
  const [launchStatus, setLaunchStatus] = useState<LauncherStatusDto | null>(null);
  const [updateState, setUpdateState] = useState<UpdateStateSnapshot | null>(null);
  const [updateModalForced, setUpdateModalForced] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ message: string; error: boolean } | null>(null);

  const refreshLaunch = useCallback(async () => {
    try {
      setLaunchStatus(await launcher.status());
    } catch {
      /* ignore transient poll failures */
    }
  }, []);

  useEffect(() => {
    void refreshLaunch();
  }, [refreshLaunch]);

  useEffect(() => {
    let active = true;
    void updaterApi.state().then((snap) => {
      if (active) setUpdateState(snap);
    }).catch(() => {});
    const sub = updaterApi.listen((snap) => {
      if (active) setUpdateState(snap);
    });
    return () => {
      active = false;
      void sub.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    if (!launchStatus?.running) return;
    const timer = window.setInterval(() => {
      void refreshLaunch();
    }, 1000);
    return () => window.clearInterval(timer);
  }, [launchStatus?.running, refreshLaunch]);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem('rbxdeck-theme', theme);
  }, [theme]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.altKey || event.metaKey) return;
      const target = event.target as HTMLElement | null;
      if (
        target?.closest('input, textarea, select, [contenteditable="true"], [data-recording-hotkey="true"]')
      ) {
        return;
      }
      const idx = Number(event.key) - 1;
      if (idx >= 0 && idx < VIEW_ORDER.length) {
        setView(VIEW_ORDER[idx]);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  async function run(work: () => Promise<string | void>) {
    setBusy(true);
    setNotice(null);
    try {
      const message = await work();
      if (message) setNotice({ message, error: false });
      await refresh();
    } catch (failure) {
      setNotice({ message: accountError(failure), error: true });
    } finally {
      setBusy(false);
    }
  }

  function act(action: SessionAction, id?: string) {
    void run(async () => {
      const count = await desktop.action(action, id);
      if (count > 0 && action === 'tile') return `Tiled ${count} window${count === 1 ? '' : 's'}.`;
      if (count > 0 && action === 'kill') return `Ended ${count} session${count === 1 ? '' : 's'}.`;
    });
  }

  function setLayout(options: LayoutOptions) {
    void run(async () => desktop.setLayout(options));
  }

  function tileWithLayout(options: LayoutOptions) {
    void run(async () => {
      await desktop.setLayout(options);
      const count = await desktop.action('tile');
      if (count > 0) return `Tiled ${count} window${count === 1 ? '' : 's'}.`;
    });
  }

  function setWindowSize(id: string, size: WindowSize) {
    void run(async () => desktop.setWindowSize(id, size));
  }

  function cancelLaunch() {
    void launcher.cancel().then(setLaunchStatus).catch(() => {});
  }

  const updateBusy = updateState?.status === 'downloading' || updateState?.status === 'installing';
  const showUpdateModal = Boolean(
    updateState?.available && (updateModalForced || updateBusy || !updateState.dismissed),
  );

  function dismissUpdate() {
    setUpdateModalForced(false);
    void updaterApi.dismiss().then(setUpdateState).catch(() => {});
  }

  function skipUpdate() {
    setUpdateModalForced(false);
    void updaterApi.skip().then(setUpdateState).catch(() => {});
  }

  function installUpdate() {
    void updaterApi.install().catch(() => {});
  }

  return (
    <div className="shell">
      <TelemetryBar
        snapshot={snapshot}
        launchStatus={launchStatus}
        updateState={updateState}
        busy={busy}
        onAction={act}
        onTileWithLayout={tileWithLayout}
        onCancelLaunch={cancelLaunch}
        onOpenUpdate={() => setUpdateModalForced(true)}
        onAfkBoost={() => void run(async () => {
          const enabled = await optimizer.toggleAfkBoost();
          return enabled ? 'AFK Boost on.' : 'AFK Boost off.';
        })}
        onPark={() => void run(desktop.park)}
      />
      <Sidebar
        active={view}
        select={setView}
        sessions={snapshot?.sessions.length ?? 0}
        theme={theme}
        toggleTheme={() => setTheme((current) => (current === 'dark' ? 'light' : 'dark'))}
      />
      <main className="workspace">
        <div hidden={view !== 'accounts'}><AccountsView /></div>
        <div hidden={view !== 'games'}>
          <GamesView active={view === 'games'} onLaunchActivity={() => void refreshLaunch()} />
        </div>
        {view === 'sessions' && (
          <SessionsView snapshot={snapshot} error={error} busy={busy} onAction={act}
            onLayout={setLayout} onWindowSize={setWindowSize} refresh={refresh}
            onRename={async (id, username) => {
              await desktop.rename(id, username);
              await refresh();
            }} />
        )}
        {view === 'settings' && (
          <SettingsView
            desktop={snapshot}
            refresh={refresh}
            updateState={updateState}
            onCheckUpdate={() => void updaterApi.check(true).then((snap) => {
              setUpdateState(snap);
              if (snap.available) setUpdateModalForced(true);
            }).catch(() => {})}
            onInstallUpdate={() => {
              setUpdateModalForced(true);
              installUpdate();
            }}
          />
        )}
      </main>
      {notice && (
        <div className={`desktop-notice${notice.error ? ' error' : ''}`}>
          <span role={notice.error ? 'alert' : 'status'}>{notice.message}</span>
          <button className="button session-icon" aria-label="Dismiss" onClick={() => setNotice(null)}>
            <X size={14} aria-hidden />
          </button>
        </div>
      )}
      {showUpdateModal && updateState?.available && (
        <Modal
          key="app-update"
          title={`RbxDeck v${updateState.available.version} available`}
          busy={updateBusy}
          onCancel={dismissUpdate}
        >
          <p>
            v{updateState.available.currentVersion} → <strong>v{updateState.available.version}</strong>
            {' · Signed GitHub Release'}
          </p>
          {updateState.available.fullNotes && (
            <pre className="update-notes">{updateState.available.fullNotes}</pre>
          )}
          {updateBusy && (
            <div className="launcher-progress__bar" aria-hidden>
              <div
                className="launcher-progress__fill"
                style={{ width: `${updateState.progressPercent ?? 100}%` }}
              />
            </div>
          )}
          {updateState.error && <p role="alert" className="message error">{updateState.error}</p>}
          <div className="dialog-actions game-dialog-actions">
            {!updateBusy && (
              <button type="button" className="button remove" onClick={skipUpdate}>Skip</button>
            )}
            <button type="button" className="button" disabled={updateBusy} onClick={dismissUpdate}>
              Later
            </button>
            <SpecularButton type="button" disabled={updateBusy} onClick={installUpdate}>
              {updateBusy
                ? <><Loader2 size={14} className="spin" aria-hidden /> {updateState.status === 'installing' ? 'Installing…' : `${updateState.progressPercent ?? 0}%`}</>
                : <><Download size={14} aria-hidden /> Update Now</>}
            </SpecularButton>
          </div>
        </Modal>
      )}
    </div>
  );
}
