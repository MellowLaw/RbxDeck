export type CookieHealth = 'valid' | 'expired' | 'unavailable';

export interface AccountDto {
  id: string;
  user_id: number;
  username: string;
  display_name: string;
  avatar_url: string | null;
  groups: string[];
  added_at: string;
  last_verified: string | null;
  health: CookieHealth;
}

export type LoginResult =
  | { status: 'pending' }
  | { status: 'closed' }
  | { status: 'saved'; accounts: AccountDto[] };

export interface GameDto {
  id: string;
  place_id: string;
  name: string;
  cover_url: string | null;
  private_server: boolean;
}

export interface GameInput {
  id: string | null;
  place: string;
  name: string;
  private_server: boolean;
  invitation: string;
}

export type SessionAction = 'toggle' | 'tile' | 'minimize' | 'restore' | 'focus' | 'kill';
export type WindowSize = 'default' | 'normal' | 'small';

export type PowerTier = 'active' | 'afk' | 'ultra';

export interface DesktopSession {
  id: string;
  pid: number;
  title: string;
  account_id: string | null;
  username: string | null;
  avatar_url: string | null;
  game_id: string | null;
  game_name: string | null;
  uptime_secs: number | null;
  power_tier: PowerTier;
  muted: boolean;
  minimized: boolean;
  ram_mb: number | null;
  tile_size: WindowSize;
}

export interface LayoutOptions {
  mode: 'grid' | 'cascade' | 'micro' | 'micro_large';
  monitor_id: string | null;
}

export interface HotkeyBindings {
  toggle: string;
  tile: string;
  clicker: string;
  kill: string;
}

export interface HotkeyStatus {
  toggle_binding: string;
  toggle_ok: boolean;
  toggle_conflict: boolean;
  tile_binding: string;
  tile_ok: boolean;
  clicker_binding: string;
  clicker_ok: boolean;
  kill_binding: string;
  kill_ok: boolean;
}

export interface HotkeySnapshot {
  bindings: HotkeyBindings;
  status: HotkeyStatus;
}

export interface DesktopSnapshot {
  sessions: DesktopSession[];
  monitors: { id: string; primary: boolean; width: number; height: number }[];
  layout: LayoutOptions;
  ram: { used_bytes: number; total_bytes: number } | null;
  hotkeys: HotkeyStatus;
  tray: boolean;
  cpu_percent: number | null;
  gpu_percent: number | null;
  optimizer: OptimizerStatus;
  ram_guard_active: boolean;
  toggle_result: string | null;
  watches: RecoveryWatch[];
}

export type WatchStage = 'watching' | 'scheduled' | 'ready' | 'awaiting_player' | 'paused' | 'stopped';

export type WatchEvent = 'watching' | 'network' | 'crash' | 'kicked' | 'idle' | 'normal_exit'
  | 'unclear_disconnect' | 'unclear_exit' | 'ended' | 'browser_opened' | 'browser_failed'
  | 'target_changed' | 'breaker';

export interface RecoveryWatch {
  id: string;
  pid: number;
  session_id: string;
  monitoring_process: boolean;
  game: string;
  account_name: string | null;
  auto_open: boolean;
  stage: WatchStage;
  delay_seconds: number | null;
  log_attached: boolean;
  history: { at: string; event: WatchEvent; code: number | null }[];
}

export interface HardwareInfo {
  cpu_summary: string;
  gpus: string[];
  has_nvidia: boolean;
  dual_gpu: boolean;
  recommended_clients: number;
  advisories: string[];
}

export interface OptimizerSettings {
  fps: number | null;
  background_fps: number | null;
  auto_enable_on_launch: boolean;
  cpu_cap_percent: number | null;
  pin_background_cores: boolean;
  xml_preset: boolean;
  eco_qos: boolean;
  priority: 'original' | 'below_normal' | 'idle';
  auto_mute: boolean;
  trim_secs: number;
  ram_guard_percent: number;
  layout: LayoutOptions;
}

export interface OptimizerStatus {
  active: boolean;
  driver_note: string;
  xml_note: string;
  fps_saved: number | null;
  bg_fps_saved: number | null;
  ram_guard_percent: number;
  optimized_processes: number;
  muted_sessions: number;
  audio_ready: boolean;
  restore_pending: boolean;
  hardware: HardwareInfo;
}

export interface OptimizerSnapshot {
  preferences: OptimizerSettings;
  status: OptimizerStatus;
}

export interface ClickTarget {
  enabled: boolean;
  x: number;
  y: number;
}

export interface ClickerStatusDto {
  running: boolean;
  interval_ms: number;
  pause_on_mouse_move: boolean;
  targets: Record<string, ClickTarget>;
  last_note: string | null;
}

export interface UpdateInfo {
  version: string;
  currentVersion: string;
  notes: string;
  fullNotes: string;
  pubDate: string | null;
}

export interface UpdateStateSnapshot {
  status: 'idle' | 'checking' | 'available' | 'downloading' | 'installing' | 'upToDate' | 'error';
  currentVersion: string;
  available: UpdateInfo | null;
  progressPercent: number | null;
  downloadedBytes: number;
  totalBytes: number | null;
  error: string | null;
  dismissed: boolean;
}

export interface LauncherStatusDto {
  roblox_installed: boolean;
  running_players: number;
  accounts: AccountDto[];
  selected_accounts: string[];
  stagger_secs: number;
  auto_tile_after_launch: boolean;
  same_server: boolean;
  running: boolean;
  current_index: number;
  total: number;
  current_account: string | null;
  last_message: string | null;
}
