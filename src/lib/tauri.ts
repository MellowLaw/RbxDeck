import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { AccountDto, ClickerStatusDto, DesktopSnapshot, GameDto, GameInput, HotkeyBindings, HotkeySnapshot, LauncherStatusDto, LayoutOptions, LoginResult, OptimizerSettings, OptimizerSnapshot, PowerTier, SessionAction, UpdateStateSnapshot, WindowSize } from '../types/ipc';

export const accounts = {
  list: () => invoke<AccountDto[]>('accounts_list'),
  startLogin: () => invoke<void>('accounts_start_login'),
  finishLogin: () => invoke<LoginResult>('accounts_complete_login'),
  cancelLogin: () => invoke<void>('accounts_cancel_login'),
  verifyAll: () => invoke<AccountDto[]>('accounts_verify_all'),
  refreshAvatars: () => invoke<AccountDto[]>('accounts_refresh_avatars'),
  remove: (id: string) => invoke<AccountDto[]>('accounts_delete', { id }),
  setGroups: (id: string, groups: string[]) => invoke<AccountDto[]>('accounts_set_groups', { id, groups }),
};

export const games = {
  list: () => invoke<GameDto[]>('games_list'),
  save: (input: GameInput) => invoke<GameDto[]>('games_save', { input }),
  remove: (id: string) => invoke<GameDto[]>('games_delete', { id }),
  refreshMetadata: () => invoke<GameDto[]>('games_refresh_metadata'),
  open: (id: string) => invoke<void>('games_open', { id }),
};

export const launcher = {
  status: () => invoke<LauncherStatusDto>('launcher_status'),
  configure: (selectedAccounts: string[], staggerSecs: number, autoTileAfterLaunch: boolean, sameServer: boolean) =>
    invoke<LauncherStatusDto>('launcher_configure', {
      accounts: selectedAccounts,
      staggerSecs,
      autoTileAfterLaunch,
      sameServer,
    }),
  start: (gameId: string) => invoke<LauncherStatusDto>('launcher_start', { gameId }),
  cancel: () => invoke<LauncherStatusDto>('launcher_cancel'),
};

export const clicker = {
  status: () => invoke<ClickerStatusDto>('clicker_status'),
  toggle: () => invoke<ClickerStatusDto>('clicker_toggle'),
  configure: (intervalMs: number, pauseOnMouseMove: boolean) =>
    invoke<ClickerStatusDto>('clicker_configure', { intervalMs, pauseOnMouseMove }),
  setTarget: (id: string, enabled: boolean, x: number, y: number) =>
    invoke<ClickerStatusDto>('clicker_set_target', { id, enabled, x, y }),
  applyAll: (x: number, y: number, enableAll: boolean) =>
    invoke<ClickerStatusDto>('clicker_apply_all', { x, y, enableAll }),
};

export const desktop = {
  snapshot: () => invoke<DesktopSnapshot>('desktop_snapshot'),
  previews: () => invoke<Record<string, string>>('sessions_previews'),
  action: (action: SessionAction, id?: string) => invoke<number>('instances_action', { action, id: id ?? null }),
  rename: (id: string, username: string) => invoke<void>('instances_rename', { id, username }),
  setPower: (id: string, tier: PowerTier) => invoke<void>('session_set_power', { id, tier }),
  setMute: (id: string, muted: boolean) => invoke<void>('session_toggle_mute', { id, muted }),
  relaunch: (id: string) => invoke<void>('session_relaunch', { id }),
  setLayout: (options: LayoutOptions) => invoke<void>('layout_set', { options }),
  setWindowSize: (id: string, size: WindowSize) => invoke<void>('layout_set_window_size', { id, size }),
  park: () => invoke<void>('system_hide_to_tray'),
};

export const optimizer = {
  get: () => invoke<OptimizerSnapshot>('settings_get'),
  save: (settings: OptimizerSettings, enable: boolean) =>
    invoke<OptimizerSnapshot>('settings_update', { settings, enable }),
  restore: () => invoke<OptimizerSnapshot>('optimizer_restore_defaults'),
  toggleAfkBoost: () => invoke<boolean>('optimizer_toggle_afk_boost'),
};

export const hotkeysApi = {
  get: () => invoke<HotkeySnapshot>('hotkeys_get'),
  update: (bindings: HotkeyBindings) => invoke<HotkeySnapshot>('hotkeys_update', { bindings }),
};

export const watchdog = {
  watch: (sessionId: string, gameId: string, autoOpen: boolean) =>
    invoke<void>('watchdog_watch', { sessionId, gameId, autoOpen }),
  rearm: (id: string, sessionId: string) => invoke<void>('watchdog_rearm', { id, sessionId }),
  remove: (id: string) => invoke<void>('watchdog_remove', { id }),
  open: (id: string) => invoke<void>('watchdog_open', { id }),
};

export const updaterApi = {
  state: () => invoke<UpdateStateSnapshot>('updater_state'),
  check: (manual = true) => invoke<UpdateStateSnapshot>('updater_check', { manual }),
  install: () => invoke<void>('updater_install'),
  dismiss: () => invoke<UpdateStateSnapshot>('updater_dismiss'),
  skip: () => invoke<UpdateStateSnapshot>('updater_skip'),
  listen: (handler: (snap: UpdateStateSnapshot) => void) =>
    listen<UpdateStateSnapshot>('app-update-state', ({ payload }) => handler(payload)),
};

export function accountError(error: unknown) {
  return typeof error === 'string' ? error : 'RbxDeck could not complete that action. Try again.';
}
