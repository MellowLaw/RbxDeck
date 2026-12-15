import { Download, Gauge, Keyboard, Monitor, RefreshCw, RotateCcw, ShieldCheck, VolumeX } from 'lucide-react';
import { useEffect, useState, type FormEvent } from 'react';
import { GlideSelect } from '../components/ui/GlideSelect';
import { ScrambledText } from '../components/ui/ScrambledText';
import { SpecularButton } from '../components/ui/SpecularButton';
import { SquishSwitch } from '../components/ui/SquishSwitch';
import { accountError, hotkeysApi, optimizer } from '../lib/tauri';
import type {
  DesktopSnapshot,
  HotkeyBindings,
  HotkeySnapshot,
  LayoutOptions,
  OptimizerSettings,
  OptimizerStatus,
  UpdateStateSnapshot,
} from '../types/ipc';

const presets = [5, 10, 15, 20, 30, 60];
const bgPresets = [20, 30, 60];

const DEFAULT_BINDINGS: HotkeyBindings = {
  toggle: 'Ctrl+Alt+M',
  tile: 'Ctrl+Alt+L',
  clicker: 'Ctrl+Alt+P',
  kill: 'Ctrl+Alt+X',
};

const FPS_OPTIONS = [
  { value: 'off', label: 'Off' },
  ...presets.map((fps) => ({ value: String(fps), label: `${fps} FPS` })),
  { value: 'custom', label: 'Custom' },
];

const BG_FPS_OPTIONS = [
  { value: '', label: 'Off' },
  ...bgPresets.map((fps) => ({ value: String(fps), label: `${fps} FPS` })),
];

const PRIORITY_OPTIONS = [
  { value: 'original', label: 'Normal' },
  { value: 'below_normal', label: 'Below normal' },
  { value: 'idle', label: 'Idle' },
];

const CPU_CAP_OPTIONS = [
  { value: '', label: 'Off' },
  { value: '5', label: '5%', tag: 'Ultra' },
  { value: '10', label: '10%', tag: 'AFK' },
  { value: '15', label: '15%' },
  { value: '20', label: '20%' },
  { value: '30', label: '30%' },
];

const TRIM_OPTIONS = [
  { value: '0', label: 'Off' },
  { value: '60', label: 'Every 60s' },
  { value: '120', label: 'Every 120s' },
];

const LAYOUT_OPTIONS = [
  { value: 'grid', label: 'Auto Grid' },
  { value: 'cascade', label: 'Cascade' },
  { value: 'micro', label: 'Micro 320' },
];

type HotkeyField = keyof HotkeyBindings;

function formatRecordedKey(event: KeyboardEvent): string | null {
  const key = event.key;
  if (key === 'Control' || key === 'Alt' || key === 'Shift' || key === 'Meta') return null;

  const mods: string[] = [];
  if (event.ctrlKey) mods.push('Ctrl');
  if (event.altKey) mods.push('Alt');
  if (event.shiftKey) mods.push('Shift');
  if (mods.length === 0) return null;

  let main = '';
  if (key.length === 1 && /[a-zA-Z0-9]/.test(key)) {
    main = key.toUpperCase();
  } else if (/^F([1-9]|1[0-2])$/.test(key)) {
    main = key.toUpperCase();
  } else if (key === ' ') {
    main = 'Space';
  } else if (key === 'Tab') {
    main = 'Tab';
  } else if (key === 'Enter') {
    main = 'Enter';
  } else if (key === 'Backspace') {
    main = 'Backspace';
  } else if (key === 'Delete') {
    main = 'Delete';
  } else if (key === 'Insert') {
    main = 'Insert';
  } else if (key === 'Home') {
    main = 'Home';
  } else if (key === 'End') {
    main = 'End';
  } else if (key === 'PageUp') {
    main = 'PageUp';
  } else if (key === 'PageDown') {
    main = 'PageDown';
  } else if (key === 'ArrowUp') {
    main = 'Up';
  } else if (key === 'ArrowDown') {
    main = 'Down';
  } else if (key === 'ArrowLeft') {
    main = 'Left';
  } else if (key === 'ArrowRight') {
    main = 'Right';
  } else {
    return null;
  }

  return [...mods, main].join('+');
}

interface Props {
  desktop: DesktopSnapshot | null;
  refresh: () => Promise<void>;
  updateState: UpdateStateSnapshot | null;
  onCheckUpdate: () => void;
  onInstallUpdate: () => void;
}

export function SettingsView({ desktop, refresh, updateState, onCheckUpdate, onInstallUpdate }: Props) {
  const [settings, setSettings] = useState<OptimizerSettings | null>(null);
  const [initialStatus, setInitialStatus] = useState<OptimizerStatus | null>(null);
  const [hotkeySnap, setHotkeySnap] = useState<HotkeySnapshot | null>(null);
  const [recording, setRecording] = useState<HotkeyField | null>(null);
  const [mode, setMode] = useState('off');
  const [custom, setCustom] = useState('12');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const status = desktop?.optimizer ?? initialStatus;

  useEffect(() => {
    let active = true;
    Promise.all([optimizer.get(), hotkeysApi.get()]).then(([result, hk]) => {
      if (!active) return;
      setSettings(result.preferences);
      setInitialStatus(result.status);
      setHotkeySnap(hk);
      const fps = result.preferences.fps;
      setMode(fps === null ? 'off' : presets.includes(fps) ? String(fps) : 'custom');
      if (fps !== null && !presets.includes(fps)) setCustom(String(fps));
    }).catch((failure: unknown) => { if (active) setError(accountError(failure)); });
    return () => { active = false; };
  }, []);

  useEffect(() => {
    if (!recording || !hotkeySnap) return;
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === 'Escape') {
        setRecording(null);
        return;
      }
      const combo = formatRecordedKey(event);
      if (!combo) return;
      const next: HotkeyBindings = { ...hotkeySnap.bindings, [recording]: combo };
      setRecording(null);
      setError('');
      setNotice('');
      void hotkeysApi.update(next).then((updated) => {
        setHotkeySnap(updated);
        setNotice(`Shortcut updated: ${combo}`);
        void refresh();
      }).catch((failure: unknown) => {
        setError(accountError(failure));
      });
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [recording, hotkeySnap, refresh]);

  function change<K extends keyof OptimizerSettings>(key: K, value: OptimizerSettings[K]) {
    setSettings((current) => current && { ...current, [key]: value });
    setNotice('');
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!settings) return;
    const enable = (event.nativeEvent as SubmitEvent).submitter?.getAttribute('value') !== 'save';
    const fps = mode === 'off' ? null : mode === 'custom' ? Number(custom) : Number(mode);
    if (fps !== null && (!Number.isInteger(fps) || fps < 5 || fps > 240)) {
      setError('FPS cap must be 5–240.');
      return;
    }
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const result = await optimizer.save({ ...settings, fps }, enable);
      setSettings(result.preferences);
      setInitialStatus(result.status);
      setNotice(enable ? 'Optimizer active.' : 'Saved.');
    } catch (failure) {
      setError(accountError(failure));
    } finally {
      await refresh();
      setBusy(false);
    }
  }

  async function restore() {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const result = await optimizer.restore();
      setInitialStatus(result.status);
      setNotice(result.status.restore_pending ? 'Restore pending — close Roblox and retry.' : 'Restored.');
    } catch (failure) {
      setError(accountError(failure));
    } finally {
      await refresh();
      setBusy(false);
    }
  }

  async function resetHotkeys() {
    setError('');
    setNotice('');
    try {
      const updated = await hotkeysApi.update(DEFAULT_BINDINGS);
      setHotkeySnap(updated);
      setNotice('Shortcuts reset to defaults.');
      await refresh();
    } catch (failure) {
      setError(accountError(failure));
    }
  }

  const monitorOptions = [
    { value: '', label: 'Primary' },
    ...(desktop?.monitors.map((m, i) => ({
      value: m.id,
      label: `Display ${i + 1}`,
      tag: `${m.width}×${m.height}`,
    })) ?? []),
  ];

  const hotkeyRows: { field: HotkeyField; label: string; ok: boolean }[] = [
    { field: 'toggle', label: 'Minimize / Restore', ok: hotkeySnap?.status.toggle_ok ?? true },
    { field: 'tile', label: 'Re-Tile Windows', ok: hotkeySnap?.status.tile_ok ?? true },
    { field: 'clicker', label: 'Auto-Click', ok: hotkeySnap?.status.clicker_ok ?? true },
    { field: 'kill', label: 'End All', ok: hotkeySnap?.status.kill_ok ?? true },
  ];

  return (
    <section
      className="page"
      aria-labelledby="optimize-title"
      data-recording-hotkey={recording ? 'true' : undefined}
    >
      <header className="view-header">
        <div className="session-title-group">
          <ScrambledText as="h1" id="optimize-title">Settings</ScrambledText>
          {status && (
            <span className={`status-tag${status.active ? ' text-ok' : ''}`}>
              {status.active ? 'Optimizer active' : 'Off'}
            </span>
          )}
        </div>
      </header>
      {error && <p className="message error" role="alert">{error}</p>}
      {notice && <p className="message" role="status">{notice}</p>}
      {status?.restore_pending && (
        <p className="message error" role="status">Restore pending — close Roblox and click Restore.</p>
      )}
      {!settings && !error && <p className="empty-state" role="status">Loading…</p>}
      {settings && (
        <form onSubmit={(event) => void save(event)} className="optimizer-form">
          <fieldset className="settings-section" disabled={busy}>
            <legend><Gauge size={15} aria-hidden /> FPS Cap</legend>
            {status?.hardware && !status.hardware.has_nvidia ? (
              <p className="field-hint">
                No NVIDIA GPU detected — CPU Hard Cap, EcoQoS &amp; Core Pinning work on all CPUs and GPUs.
              </p>
            ) : (
              <>
                <div className="setting-row">
                  <span>Foreground FPS</span>
                  <GlideSelect
                    options={FPS_OPTIONS}
                    value={mode}
                    onChange={setMode}
                    disabled={busy}
                    menuWidth={140}
                    ariaLabel="Foreground FPS"
                  />
                </div>
                {mode === 'custom' && (
                  <div className="setting-row">
                    <span>Custom FPS (5–240)</span>
                    <input className="field compact-input" type="number" min="5" max="240" step="1" required
                      value={custom} onChange={(event) => setCustom(event.target.value)} />
                  </div>
                )}
                <div className="setting-row">
                  <span>Background FPS</span>
                  <GlideSelect
                    options={BG_FPS_OPTIONS}
                    value={settings.background_fps ? String(settings.background_fps) : ''}
                    onChange={(val) => change('background_fps', val ? Number(val) : null)}
                    disabled={busy}
                    menuWidth={140}
                    ariaLabel="Background FPS"
                  />
                </div>
                {status?.driver_note && status.driver_note !== 'Off' && (
                  <p className="field-hint">{status.driver_note}</p>
                )}
              </>
            )}
            <div className="setting-row">
              <span>Low-graphics XML preset</span>
              <SquishSwitch
                checked={settings.xml_preset}
                onChange={(checked) => change('xml_preset', checked)}
                disabled={busy}
                ariaLabel="Low-graphics XML preset"
                width={44}
                height={24}
              />
            </div>
          </fieldset>

          <fieldset className="settings-section" disabled={busy}>
            <legend><VolumeX size={15} aria-hidden /> System &amp; Audio</legend>
            <div className="setting-row">
              <span>Auto-enable on launch</span>
              <SquishSwitch
                checked={settings.auto_enable_on_launch}
                onChange={(checked) => change('auto_enable_on_launch', checked)}
                disabled={busy}
                ariaLabel="Auto-enable on launch"
                width={44}
                height={24}
              />
            </div>
            <div className="setting-row">
              <span>AFK CPU Hard Cap</span>
              <GlideSelect
                options={CPU_CAP_OPTIONS}
                value={settings.cpu_cap_percent ? String(settings.cpu_cap_percent) : ''}
                onChange={(val) => change('cpu_cap_percent', val ? Number(val) : null)}
                disabled={busy}
                menuWidth={140}
                ariaLabel="AFK CPU Hard Cap"
              />
            </div>
            <div className="setting-row">
              <span>
                Background core pinning
                {status?.hardware.cpu_summary ? ` (${status.hardware.cpu_summary})` : ''}
              </span>
              <SquishSwitch
                checked={settings.pin_background_cores}
                onChange={(checked) => change('pin_background_cores', checked)}
                disabled={busy}
                ariaLabel="Background core pinning"
                width={44}
                height={24}
              />
            </div>
            <div className="setting-row">
              <span>EcoQoS efficiency mode</span>
              <SquishSwitch
                checked={settings.eco_qos}
                onChange={(checked) => change('eco_qos', checked)}
                disabled={busy}
                ariaLabel="EcoQoS efficiency mode"
                width={44}
                height={24}
              />
            </div>
            <div className="setting-row">
              <span>CPU priority</span>
              <GlideSelect
                options={PRIORITY_OPTIONS}
                value={settings.priority}
                onChange={(val) => change('priority', val as OptimizerSettings['priority'])}
                disabled={busy}
                menuWidth={150}
                ariaLabel="CPU priority"
              />
            </div>
            <div className="setting-row">
              <span>Auto-mute Roblox</span>
              <SquishSwitch
                checked={settings.auto_mute}
                onChange={(checked) => change('auto_mute', checked)}
                disabled={busy}
                ariaLabel="Auto-mute Roblox"
                width={44}
                height={24}
              />
            </div>
          </fieldset>

          <fieldset className="settings-section" disabled={busy}>
            <legend><ShieldCheck size={15} aria-hidden /> Memory</legend>
            <div className="setting-row">
              <span>Trim minimized RAM</span>
              <GlideSelect
                options={TRIM_OPTIONS}
                value={String(settings.trim_secs)}
                onChange={(val) => change('trim_secs', Number(val))}
                disabled={busy}
                menuWidth={140}
                ariaLabel="Trim minimized RAM"
              />
            </div>
            <div className="setting-row">
              <span>RAM Guard ({settings.ram_guard_percent}%)</span>
              <input className="mono-range" type="range" min="75" max="95" value={settings.ram_guard_percent}
                onChange={(event) => change('ram_guard_percent', Number(event.target.value))} />
            </div>
          </fieldset>

          <fieldset className="settings-section" disabled={busy}>
            <legend><Monitor size={15} aria-hidden /> Layout</legend>
            <div className="setting-row">
              <span>Default layout</span>
              <GlideSelect
                options={LAYOUT_OPTIONS}
                value={settings.layout.mode}
                onChange={(val) => change('layout', { ...settings.layout, mode: val as LayoutOptions['mode'] })}
                disabled={busy}
                menuWidth={140}
                ariaLabel="Default layout"
              />
            </div>
            <div className="setting-row">
              <span>Monitor</span>
              <GlideSelect
                options={monitorOptions}
                value={settings.layout.monitor_id ?? ''}
                onChange={(val) => change('layout', { ...settings.layout, monitor_id: val || null })}
                disabled={busy}
                menuWidth={180}
                ariaLabel="Monitor"
              />
            </div>
          </fieldset>

          {status?.hardware && (
            <fieldset className="settings-section settings-section-wide" disabled={busy}>
              <legend><Monitor size={15} aria-hidden /> Hardware Profile</legend>
              <p className="field-hint">
                {status.hardware.gpus.length > 0 ? status.hardware.gpus.join(' · ') : 'Standard GPU'}
                {' · '}
                {status.hardware.cpu_summary}
                {' · '}
                Recommended up to {status.hardware.recommended_clients} clients
              </p>
              {status.hardware.advisories.map((tip) => (
                <p key={tip} className="field-hint">{tip}</p>
              ))}
            </fieldset>
          )}

          {hotkeySnap && (
            <fieldset className="settings-section settings-section-wide" disabled={busy}>
              <legend>
                <Keyboard size={15} aria-hidden /> Shortcuts
                <button type="button" className="button compact-btn legend-action" onClick={() => void resetHotkeys()}>
                  <RotateCcw size={12} aria-hidden /> Reset
                </button>
              </legend>
              <div className="hotkey-grid">
                {hotkeyRows.map(({ field, label, ok }) => {
                  const isRec = recording === field;
                  return (
                    <div className="hotkey-row" key={field}>
                      <span className="hotkey-label">{label}</span>
                      <div className="hotkey-right">
                        <span className={`hotkey-state ${ok ? 'text-ok' : 'text-danger'}`}>
                          {ok ? 'Active' : 'In use'}
                        </span>
                        <button
                          type="button"
                          className={`hotkey-pill${isRec ? ' recording' : ''}`}
                          onClick={() => setRecording(isRec ? null : field)}
                        >
                          {isRec ? 'Press keys…' : hotkeySnap.bindings[field]}
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
              <p className="field-hint">In-app navigation: 1–4 switches tabs.</p>
            </fieldset>
          )}

          {updateState && (
            <fieldset className="settings-section settings-section-wide" disabled={busy}>
              <legend><Download size={15} aria-hidden /> Updates</legend>
              <div className="setting-row">
                <span>
                  RbxDeck v{updateState.currentVersion}
                  {' · '}
                  <span className={
                    updateState.status === 'available' || updateState.status === 'upToDate'
                      ? 'text-ok'
                      : updateState.status === 'error'
                        ? 'text-danger'
                        : ''
                  }>
                    {updateState.status === 'checking'
                      ? 'Checking…'
                      : updateState.status === 'available' && updateState.available
                        ? `v${updateState.available.version} available`
                        : updateState.status === 'downloading'
                          ? `Downloading ${updateState.progressPercent ?? 0}%`
                          : updateState.status === 'installing'
                            ? 'Installing…'
                            : updateState.status === 'upToDate'
                              ? 'Up to date'
                              : updateState.status === 'error'
                                ? (updateState.error ?? 'Check failed')
                                : 'Ed25519-signed GitHub Releases'}
                  </span>
                </span>
                <div className="header-actions">
                  <button
                    type="button"
                    className="button compact-btn"
                    disabled={updateState.status === 'checking' || updateState.status === 'downloading' || updateState.status === 'installing'}
                    onClick={onCheckUpdate}
                  >
                    <RefreshCw size={13} aria-hidden /> Check for Updates
                  </button>
                  {updateState.available && (
                    <SpecularButton
                      type="button"
                      size="sm"
                      disabled={updateState.status === 'downloading' || updateState.status === 'installing'}
                      onClick={onInstallUpdate}
                    >
                      <Download size={13} aria-hidden /> Update Now
                    </SpecularButton>
                  )}
                </div>
              </div>
            </fieldset>
          )}

          <div className="optimizer-actions">
            <button className="button" type="button" disabled={busy || (!status?.active && !status?.restore_pending)}
              onClick={() => void restore()}>Restore</button>
            {!status?.active && <button className="button" type="submit" value="save" disabled={busy}>Save</button>}
            <SpecularButton type="submit" value="enable" disabled={busy}>
              {busy ? 'Working…' : status?.active ? 'Apply' : 'Enable Optimizer'}
            </SpecularButton>
          </div>
        </form>
      )}
    </section>
  );
}
