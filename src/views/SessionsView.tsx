import {
  Crosshair,
  Grid2X2,
  Monitor,
  MousePointerClick,
  Pencil,
  Power,
  RotateCw,
  Shield,
  Volume2,
  VolumeX,
} from 'lucide-react';
import { useEffect, useState, type MouseEvent } from 'react';
import { Modal } from '../components/Modal';
import { WatchdogPanel } from '../components/WatchdogPanel';
import { GlideSelect } from '../components/ui/GlideSelect';
import { JellyRadio } from '../components/ui/JellyRadio';
import { ScrambledText } from '../components/ui/ScrambledText';
import { SpecularButton } from '../components/ui/SpecularButton';
import { SquishSwitch } from '../components/ui/SquishSwitch';
import { accountError, clicker, desktop } from '../lib/tauri';
import type {
  ClickerStatusDto,
  DesktopSession,
  DesktopSnapshot,
  LayoutOptions,
  PowerTier,
  SessionAction,
  WindowSize,
} from '../types/ipc';

interface Props {
  snapshot: DesktopSnapshot | null;
  error: string;
  busy: boolean;
  onAction: (action: SessionAction, id?: string) => void;
  onLayout: (options: LayoutOptions) => void;
  onWindowSize: (id: string, size: WindowSize) => void;
  onRename: (id: string, username: string) => Promise<void>;
  refresh: () => Promise<void>;
}

const POWER_CYCLE: Record<PowerTier, PowerTier> = {
  active: 'afk',
  afk: 'ultra',
  ultra: 'active',
};

const POWER_LABEL: Record<PowerTier, string> = {
  active: 'Active',
  afk: 'AFK',
  ultra: 'Ultra',
};

const LAYOUT_OPTIONS = [
  { value: 'grid', label: 'Auto Grid' },
  { value: 'cascade', label: 'Cascade' },
  { value: 'micro', label: 'Micro 320' },
];

const SPEED_OPTIONS = [
  { value: '250', label: '0.25s', tag: 'Fast' },
  { value: '500', label: '0.5s' },
  { value: '1000', label: '1s' },
  { value: '3000', label: '3s' },
  { value: '10000', label: '10s' },
  { value: '60000', label: '60s', tag: 'AFK' },
];

function formatUptime(secs: number | null) {
  if (secs == null) return '';
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m`;
  const hrs = Math.floor(mins / 60);
  return `${hrs}h ${mins % 60}m`;
}

export function SessionsView({ snapshot, error, busy, onAction, onLayout, onRename, refresh }: Props) {
  const [tab, setTab] = useState<'grid' | 'watchdog'>('grid');
  const [previews, setPreviews] = useState<Record<string, string>>({});
  const [clickerState, setClickerState] = useState<ClickerStatusDto | null>(null);
  const [pickingId, setPickingId] = useState<string | null>(null);
  const [lastPickedSpot, setLastPickedSpot] = useState<{ x: number; y: number } | null>(null);
  const [renaming, setRenaming] = useState<DesktopSession | null>(null);
  const [label, setLabel] = useState('');
  const [renameError, setRenameError] = useState('');
  const [saving, setSaving] = useState(false);
  const [cardBusy, setCardBusy] = useState<string | null>(null);
  const sessions = snapshot?.sessions ?? [];
  const watches = snapshot?.watches ?? [];
  const layout = snapshot?.layout;
  const hotkeys = snapshot?.hotkeys;

  useEffect(() => {
    let active = true;
    void clicker.status().then((status) => {
      if (active) setClickerState(status);
    }).catch(() => {});
    const timer = window.setInterval(() => {
      void clicker.status().then((status) => {
        if (active) setClickerState(status);
      }).catch(() => {});
    }, 1000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    if (tab !== 'grid' || sessions.length === 0) return;
    let active = true;
    const pull = () => {
      void desktop.previews().then((map) => {
        if (active) setPreviews(map);
      }).catch(() => {});
    };
    pull();
    const timer = window.setInterval(pull, 1500);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [tab, sessions.length]);

  async function saveLabel() {
    if (!renaming) return;
    setSaving(true);
    setRenameError('');
    try {
      await onRename(renaming.id, label);
      setRenaming(null);
    } catch (failure) {
      setRenameError(accountError(failure));
    } finally {
      setSaving(false);
    }
  }

  async function runCard(id: string, work: () => Promise<void>) {
    setCardBusy(id);
    try {
      await work();
      await refresh();
    } finally {
      setCardBusy(null);
    }
  }

  function handlePreviewClick(session: DesktopSession, event: MouseEvent<HTMLButtonElement>) {
    if (pickingId === session.id) {
      const rect = event.currentTarget.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const x = Math.min(0.98, Math.max(0.02, (event.clientX - rect.left) / rect.width));
      const y = Math.min(0.98, Math.max(0.02, (event.clientY - rect.top) / rect.height));
      setLastPickedSpot({ x, y });
      setPickingId(null);
      void clicker.setTarget(session.id, true, x, y).then(setClickerState).catch(() => {});
      return;
    }
    onAction('focus', session.id);
  }

  const enabledCount = sessions.filter((s) => clickerState?.targets[s.id]?.enabled).length;
  const monitorOptions = [
    { value: '', label: 'Primary' },
    ...(snapshot?.monitors.map((m, i) => ({ value: m.id, label: `Display ${i + 1}` })) ?? []),
  ];

  return (
    <section className="page" aria-labelledby="sessions-title">
      <header className="view-header">
        <div className="session-title-group">
          <ScrambledText as="h1" id="sessions-title">Active Sessions</ScrambledText>
          <JellyRadio
            value={tab}
            onChange={(val) => setTab(val as 'grid' | 'watchdog')}
            size="sm"
            ariaLabel="Session view"
            items={[
              { value: 'grid', label: `Live (${sessions.length})` },
              { value: 'watchdog', label: `Watchdog (${watches.length})`, icon: <Shield size={12} aria-hidden /> },
            ]}
          />
        </div>
        <div className="session-buttons">
          {snapshot && layout && (
            <>
              <GlideSelect
                options={LAYOUT_OPTIONS}
                value={layout.mode}
                onChange={(val) => onLayout({ ...layout, mode: val as LayoutOptions['mode'] })}
                disabled={busy}
                size="sm"
                menuWidth={140}
                ariaLabel="Layout mode"
              />
              {snapshot.monitors.length > 1 && (
                <GlideSelect
                  options={monitorOptions}
                  value={layout.monitor_id ?? ''}
                  onChange={(val) => onLayout({ ...layout, monitor_id: val || null })}
                  disabled={busy}
                  size="sm"
                  menuWidth={140}
                  ariaLabel="Monitor"
                />
              )}
            </>
          )}
          <button className="button" disabled={busy || !sessions.some((s) => !s.minimized)}
            title={hotkeys?.toggle_binding ? `Minimize All (${hotkeys.toggle_binding})` : 'Minimize All'}
            onClick={() => onAction('minimize')}>Min All</button>
          <button className="button" disabled={busy || !sessions.some((s) => s.minimized)}
            onClick={() => onAction('restore')}>Restore</button>
          <SpecularButton size="sm" disabled={busy || !sessions.length || !snapshot?.monitors.length}
            title={`Re-Tile (${hotkeys?.tile_binding ?? 'Ctrl+Alt+L'})`} onClick={() => onAction('tile')}>
            <Grid2X2 size={14} aria-hidden /> Tile
          </SpecularButton>
          <button className="button session-end" disabled={busy || !sessions.length}
            title={`End All (${hotkeys?.kill_binding ?? 'Ctrl+Alt+X'})`} onClick={() => onAction('kill')}>
            <Power size={14} aria-hidden />
          </button>
        </div>
      </header>

      {error && <p className="message error" role="status">{error}</p>}

      {tab === 'watchdog' ? (
        snapshot && <WatchdogPanel watches={watches} sessions={sessions} refresh={refresh} />
      ) : (
        <>
          {sessions.length > 0 && clickerState && (
            <div className="clicker-bar" aria-label="Auto-Click Controls">
              <SpecularButton
                type="button"
                size="sm"
                title={`Start / Stop Auto-Click (${hotkeys?.clicker_binding ?? 'Ctrl+Alt+P'})`}
                disabled={!clickerState.running && enabledCount === 0}
                onClick={() => void clicker.toggle().then(setClickerState).catch(() => {})}>
                <MousePointerClick size={14} aria-hidden />
                {clickerState.running ? 'Stop Clicking' : `Auto-Click (${enabledCount})`}
              </SpecularButton>
              <GlideSelect
                options={SPEED_OPTIONS}
                value={String(clickerState.interval_ms)}
                onChange={(val) => void clicker
                  .configure(Number(val), clickerState.pause_on_mouse_move)
                  .then(setClickerState).catch(() => {})}
                size="sm"
                menuWidth={130}
                ariaLabel="Click speed"
              />
              <SquishSwitch
                checked={clickerState.pause_on_mouse_move}
                onChange={(checked) => void clicker
                  .configure(clickerState.interval_ms, checked)
                  .then(setClickerState).catch(() => {})}
                label="Pause on move"
                width={42}
                height={22}
              />
              {lastPickedSpot && (
                <button type="button" className="button compact-btn"
                  onClick={() => void clicker.applyAll(lastPickedSpot.x, lastPickedSpot.y, true)
                    .then((next) => { setClickerState(next); setLastPickedSpot(null); }).catch(() => {})}>
                  Apply spot to all
                </button>
              )}
              {pickingId && (
                <span className="field-hint">
                  Click spot on preview ·{' '}
                  <button type="button" className="link-btn" onClick={() => setPickingId(null)}>Cancel</button>
                </span>
              )}
              {!pickingId && clickerState.last_note && !clickerState.running && (
                <span className="field-hint">{clickerState.last_note}</span>
              )}
              <span className="field-hint clicker-hotkey">{hotkeys?.clicker_binding ?? 'Ctrl+Alt+P'}</span>
            </div>
          )}

          {!snapshot && !error && <p className="empty-state" role="status">Scanning…</p>}
          {snapshot && sessions.length === 0 && (
            <div className="empty-state">
              <span className="empty-icon"><Monitor size={24} aria-hidden /></span>
              <h3>No active Roblox windows</h3>
            </div>
          )}
          {sessions.length > 0 && (
            <ul className="session-grid" aria-label="Active Roblox windows">
              {sessions.map((session) => {
                const displayName = session.username ?? session.title.replace(/^\[|\] - Roblox$/g, '');
                const preview = previews[session.id];
                const isCardBusy = busy || cardBusy === session.id;
                const uptime = formatUptime(session.uptime_secs);
                const target = clickerState?.targets[session.id] ?? { enabled: false, x: 0.5, y: 0.5 };
                const isPicking = pickingId === session.id;
                return (
                  <li className="session-card" key={session.id}>
                    <button type="button"
                      className={`session-preview${isPicking ? ' picking' : ''}`}
                      disabled={isCardBusy}
                      title={isPicking ? 'Click anywhere on frame to set click spot' : 'Click to focus window'}
                      onClick={(event) => handlePreviewClick(session, event)}>
                      {preview && !session.minimized ? (
                        <img src={preview} alt={displayName} />
                      ) : (
                        <div className="session-preview-empty">
                          {session.avatar_url ? (
                            <img className="preview-avatar" src={session.avatar_url} alt="" referrerPolicy="no-referrer" />
                          ) : (
                            <Monitor size={26} aria-hidden />
                          )}
                          <span>{session.minimized ? 'Minimized' : 'Loading…'}</span>
                        </div>
                      )}
                      {(target.enabled || isPicking) && (
                        <span className="click-dot" style={{ left: `${target.x * 100}%`, top: `${target.y * 100}%` }} aria-hidden />
                      )}
                      <div className="session-overlay-top">
                        <span className="overlay-pill overlay-user">
                          {session.avatar_url && (
                            <img className="pill-avatar" src={session.avatar_url} alt="" referrerPolicy="no-referrer" />
                          )}
                          <span>{displayName}</span>
                        </span>
                        <span className="overlay-pill">
                          {session.ram_mb !== null ? `${session.ram_mb}M` : '—'}
                          {uptime ? ` · ${uptime}` : ''}
                        </span>
                      </div>
                      {session.game_name && (
                        <span className="overlay-pill overlay-game">{session.game_name}</span>
                      )}
                    </button>
                    <div className="session-footer">
                      <button type="button" className={`power-pill ${session.power_tier}`} disabled={isCardBusy}
                        title="Cycle power (Active → AFK → Ultra)"
                        onClick={() => void runCard(session.id, () => desktop.setPower(session.id, POWER_CYCLE[session.power_tier]))}>
                        {POWER_LABEL[session.power_tier]}
                      </button>
                      <div className="session-card-icons">
                        <button type="button"
                          className={`button session-icon${target.enabled ? ' icon-active' : ''}`}
                          disabled={isCardBusy}
                          title={target.enabled ? 'Auto-Click ON' : 'Auto-Click OFF'}
                          aria-label="Toggle auto-click"
                          onClick={() => void clicker.setTarget(session.id, !target.enabled, target.x, target.y).then(setClickerState).catch(() => {})}>
                          <MousePointerClick size={14} aria-hidden />
                        </button>
                        <button type="button"
                          className={`button session-icon${isPicking ? ' icon-active' : ''}`}
                          disabled={isCardBusy}
                          title="Set click spot"
                          aria-label="Set click spot"
                          onClick={() => setPickingId(isPicking ? null : session.id)}>
                          <Crosshair size={14} aria-hidden />
                        </button>
                        <button type="button" className="button session-icon" disabled={isCardBusy}
                          title={session.muted ? 'Unmute' : 'Mute'}
                          aria-label={session.muted ? 'Unmute' : 'Mute'}
                          onClick={() => void runCard(session.id, () => desktop.setMute(session.id, !session.muted))}>
                          {session.muted ? <VolumeX size={14} aria-hidden /> : <Volume2 size={14} aria-hidden />}
                        </button>
                        {session.account_id && session.game_id && (
                          <button type="button" className="button session-icon" disabled={isCardBusy}
                            title="Relaunch" aria-label="Relaunch account"
                            onClick={() => void runCard(session.id, () => desktop.relaunch(session.id))}>
                            <RotateCw size={14} aria-hidden />
                          </button>
                        )}
                        <button type="button" className="button session-icon" disabled={isCardBusy}
                          title="Rename" aria-label={`Label PID ${session.pid}`}
                          onClick={() => {
                            setLabel(session.username ?? /^\[([A-Za-z0-9_]{1,20})\] - Roblox$/.exec(session.title)?.[1] ?? '');
                            setRenameError('');
                            setRenaming(session);
                          }}>
                          <Pencil size={14} aria-hidden />
                        </button>
                        <button type="button" className="button session-icon session-end" disabled={isCardBusy}
                          title="End session" aria-label={`End PID ${session.pid}`}
                          onClick={() => onAction('kill', session.id)}>
                          <Power size={14} aria-hidden />
                        </button>
                      </div>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </>
      )}

      {renaming && (
        <Modal title="Label window" busy={saving} onCancel={() => setRenaming(null)}>
          <form className="editor-form" onSubmit={(event) => { event.preventDefault(); void saveLabel(); }}>
            <label>
              Username
              <input className="field" value={label} required maxLength={20} pattern="[A-Za-z0-9_]+"
                onChange={(event) => setLabel(event.target.value)} disabled={saving} />
            </label>
            {renameError && <p className="message error" role="alert">{renameError}</p>}
            <div className="dialog-actions">
              <button className="button" type="button" disabled={saving} onClick={() => setRenaming(null)}>Cancel</button>
              <SpecularButton type="submit" disabled={saving}>Save</SpecularButton>
            </div>
          </form>
        </Modal>
      )}
    </section>
  );
}
