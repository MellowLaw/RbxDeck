import {
  Check,
  ChevronDown,
  Cpu,
  Download,
  Gauge,
  Grid2X2,
  Loader2,
  MemoryStick,
  Minimize2,
  PanelBottom,
  Power,
  X,
  Zap,
} from 'lucide-react';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { DesktopSnapshot, LauncherStatusDto, LayoutOptions, SessionAction, UpdateStateSnapshot } from '../types/ipc';

interface Props {
  snapshot: DesktopSnapshot | null;
  launchStatus: LauncherStatusDto | null;
  updateState: UpdateStateSnapshot | null;
  busy: boolean;
  onAction: (action: SessionAction) => void;
  onTileWithLayout: (options: LayoutOptions) => void;
  onCancelLaunch: () => void;
  onOpenUpdate: () => void;
  onAfkBoost: () => void;
  onPark: () => void;
}

const gib = (bytes: number) => (bytes / 1024 ** 3).toFixed(1);

const LAYOUT_CHOICES: { value: LayoutOptions['mode']; label: string }[] = [
  { value: 'grid', label: 'Auto Grid' },
  { value: 'cascade', label: 'Cascade' },
  { value: 'micro', label: 'Micro 320' },
];

function CircleStat({
  ratio,
  center,
  value,
  label,
  title,
}: {
  ratio: number;
  center: ReactNode;
  value: string;
  label: string;
  title: string;
}) {
  const size = 28;
  const stroke = 2.6;
  const radius = (size - stroke) / 2;
  const circumference = 2 * Math.PI * radius;
  const clamped = Math.min(1, Math.max(0, ratio));
  const offset = circumference * (1 - clamped);

  return (
    <div className="circle-stat" title={title}>
      <span className="circle-stat__ring" aria-hidden>
        <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`}>
          <circle
            className="circle-stat__track"
            cx={size / 2}
            cy={size / 2}
            r={radius}
            strokeWidth={stroke}
          />
          <circle
            className="circle-stat__arc"
            cx={size / 2}
            cy={size / 2}
            r={radius}
            strokeWidth={stroke}
            strokeDasharray={circumference}
            strokeDashoffset={offset}
          />
        </svg>
        <span className="circle-stat__center">{center}</span>
      </span>
      <span className="circle-stat__text">
        <b>{value}</b>
        <small>{label}</small>
      </span>
    </div>
  );
}

export function TelemetryBar({
  snapshot,
  launchStatus,
  updateState,
  busy,
  onAction,
  onTileWithLayout,
  onCancelLaunch,
  onOpenUpdate,
  onAfkBoost,
  onPark,
}: Props) {
  const [tileMenuOpen, setTileMenuOpen] = useState(false);
  const tileRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!tileMenuOpen) return;
    const onDown = (event: PointerEvent) => {
      if (tileRef.current && !tileRef.current.contains(event.target as Node)) {
        setTileMenuOpen(false);
      }
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setTileMenuOpen(false);
    };
    document.addEventListener('pointerdown', onDown, true);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onDown, true);
      document.removeEventListener('keydown', onKey);
    };
  }, [tileMenuOpen]);

  const items = snapshot?.sessions ?? [];
  const restore = items.length > 0 && items.every((session) => session.minimized);
  const ram = snapshot?.ram;
  const ramRatio = ram && ram.total_bytes > 0 ? ram.used_bytes / ram.total_bytes : 0;
  const cpuPercent = snapshot?.cpu_percent != null ? Math.round(snapshot.cpu_percent) : null;
  const gpuPercent = snapshot?.gpu_percent != null ? Math.round(snapshot.gpu_percent) : null;
  const toggleText = restore ? 'Restore' : 'Min All';
  const afkActive = Boolean(snapshot?.optimizer.active);
  const hk = snapshot?.hotkeys;
  const layout = snapshot?.layout;

  return (
    <header className="telemetry" aria-label="System telemetry and controls">
      <img
        src="/brand/logo-mark.svg"
        alt="RbxDeck"
        className="brand-corner-mark"
        width={26}
        height={26}
      />
      <div className="telemetry-metrics">
        <CircleStat
          ratio={ramRatio}
          center={<MemoryStick size={11} aria-hidden />}
          value={ram ? `${gib(ram.used_bytes)}/${gib(ram.total_bytes)}G` : '—'}
          label="RAM"
          title="System RAM"
        />
        <CircleStat
          ratio={Math.min(1, items.length / 8)}
          center={<span className="circle-stat__num">{snapshot ? items.length : '–'}</span>}
          value={items.length === 1 ? '1 Client' : `${items.length} Clients`}
          label="Roblox"
          title="Running Roblox clients"
        />
        {cpuPercent != null && (
          <CircleStat
            ratio={cpuPercent / 100}
            center={<Cpu size={11} aria-hidden />}
            value={`${cpuPercent}%`}
            label="CPU"
            title="CPU usage"
          />
        )}
        {gpuPercent != null && (
          <CircleStat
            ratio={gpuPercent / 100}
            center={<Gauge size={11} aria-hidden />}
            value={`${gpuPercent}%`}
            label="GPU"
            title="3D GPU usage"
          />
        )}
        {(snapshot?.optimizer.fps_saved != null || snapshot?.optimizer.bg_fps_saved != null) && (
          <span className="status-tag" title="NVIDIA FPS cap">
            <Gauge size={13} aria-hidden />
            {snapshot.optimizer.fps_saved ?? '—'}
            {snapshot.optimizer.bg_fps_saved != null ? `/${snapshot.optimizer.bg_fps_saved}` : ''} FPS
          </span>
        )}
        {launchStatus?.running && (
          <div className="launch-pill" role="status">
            <Loader2 size={13} className="spin" aria-hidden />
            <span>
              Launching {launchStatus.current_index}/{launchStatus.total}
              {launchStatus.current_account ? ` · ${launchStatus.current_account}` : ''}
            </span>
            <button
              type="button"
              className="launch-pill__cancel"
              title="Cancel launch"
              aria-label="Cancel launch"
              onClick={onCancelLaunch}
            >
              <X size={12} aria-hidden />
            </button>
          </div>
        )}
        {updateState?.available && (
          <button
            type="button"
            className="button telemetry-action text-ok"
            title={`Update to RbxDeck v${updateState.available.version}`}
            onClick={onOpenUpdate}
          >
            <Download size={13} aria-hidden />
            <span>
              {updateState.status === 'downloading'
                ? `Updating ${updateState.progressPercent ?? 0}%`
                : `v${updateState.available.version}`}
            </span>
          </button>
        )}
      </div>

      <div className="telemetry-actions" aria-label="Quick actions">
        <button className={`button telemetry-action${afkActive ? ' text-ok' : ''}`} type="button"
          disabled={busy} onClick={onAfkBoost}
          title={afkActive ? 'Turn off AFK Boost' : 'Enable AFK Boost & minimize all'}>
          <Zap size={13} aria-hidden /><span>{afkActive ? 'AFK On' : 'AFK Boost'}</span>
        </button>

        <button className="button telemetry-action" type="button"
          disabled={busy || !items.length} onClick={() => onAction('toggle')} aria-label={toggleText}
          title={hk?.toggle_ok ? `${toggleText} (${hk.toggle_binding})` : toggleText}>
          <Minimize2 size={14} aria-hidden /><span>{toggleText}</span>
        </button>

        <div className="tile-split" ref={tileRef}>
          <button
            className="button telemetry-action tile-split__main"
            type="button"
            disabled={busy || !items.length}
            onClick={() => onAction('tile')}
            title={hk?.tile_ok ? `Tile (${hk.tile_binding})` : 'Tile'}
          >
            <Grid2X2 size={14} aria-hidden /><span>Tile</span>
          </button>
          <button
            className="button telemetry-action tile-split__arrow"
            type="button"
            disabled={busy || !layout}
            aria-haspopup="menu"
            aria-expanded={tileMenuOpen}
            aria-label="Tile layout options"
            title="Choose tile layout"
            onClick={() => setTileMenuOpen((open) => !open)}
          >
            <ChevronDown size={13} className={tileMenuOpen ? 'chevron-open' : undefined} aria-hidden />
          </button>

          {tileMenuOpen && layout && (
            <div className="tile-menu" role="menu" aria-label="Tile layout options">
              <span className="tile-menu__section">Layout</span>
              {LAYOUT_CHOICES.map((choice) => {
                const active = layout.mode === choice.value;
                return (
                  <button
                    key={choice.value}
                    type="button"
                    role="menuitemradio"
                    aria-checked={active}
                    className={`tile-menu__item${active ? ' active' : ''}`}
                    onClick={() => {
                      setTileMenuOpen(false);
                      onTileWithLayout({ ...layout, mode: choice.value });
                    }}
                  >
                    <span>{choice.label}</span>
                    {active && <Check size={13} aria-hidden />}
                  </button>
                );
              })}
              {snapshot && snapshot.monitors.length > 1 && (
                <>
                  <span className="tile-menu__section">Monitor</span>
                  <button
                    type="button"
                    role="menuitemradio"
                    aria-checked={!layout.monitor_id}
                    className={`tile-menu__item${!layout.monitor_id ? ' active' : ''}`}
                    onClick={() => {
                      setTileMenuOpen(false);
                      onTileWithLayout({ ...layout, monitor_id: null });
                    }}
                  >
                    <span>Primary</span>
                    {!layout.monitor_id && <Check size={13} aria-hidden />}
                  </button>
                  {snapshot.monitors.map((monitor, index) => {
                    const active = layout.monitor_id === monitor.id;
                    return (
                      <button
                        key={monitor.id}
                        type="button"
                        role="menuitemradio"
                        aria-checked={active}
                        className={`tile-menu__item${active ? ' active' : ''}`}
                        onClick={() => {
                          setTileMenuOpen(false);
                          onTileWithLayout({ ...layout, monitor_id: monitor.id });
                        }}
                      >
                        <span>Display {index + 1}</span>
                        {active && <Check size={13} aria-hidden />}
                      </button>
                    );
                  })}
                </>
              )}
            </div>
          )}
        </div>

        <button className="button telemetry-action text-danger" type="button"
          disabled={busy || !items.length} onClick={() => onAction('kill')} aria-label="End All"
          title={hk?.kill_ok ? `End All (${hk.kill_binding})` : 'End All'}>
          <Power size={14} aria-hidden /><span>End All</span>
        </button>

        {snapshot?.tray && (
          <button className="button telemetry-action" type="button" disabled={busy} onClick={onPark}
            aria-label="Tray" title="Hide to tray">
            <PanelBottom size={14} aria-hidden /><span>Tray</span>
          </button>
        )}
      </div>
    </header>
  );
}
