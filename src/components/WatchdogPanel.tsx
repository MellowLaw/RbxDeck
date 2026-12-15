import { ExternalLink, Plus, Shield, X } from 'lucide-react';
import { useEffect, useState, type FormEvent } from 'react';
import { Modal } from './Modal';
import { accountError, games, watchdog } from '../lib/tauri';
import type { DesktopSession, GameDto, RecoveryWatch, WatchEvent, WatchStage } from '../types/ipc';

const status: Record<WatchStage, string> = {
  watching: 'Watching',
  scheduled: 'Scheduled',
  ready: 'Ready to reopen',
  awaiting_player: 'Waiting for you to join',
  paused: 'Paused',
  stopped: 'Stopped',
};

const events: Record<WatchEvent, string> = {
  watching: 'Started watching this window',
  network: 'Roblox reported a connection failure',
  crash: 'Windows reported a Roblox crash',
  kicked: 'Roblox reported an experience restriction · recovery paused',
  idle: 'Roblox reported an idle timeout · recovery paused',
  unclear_disconnect: 'Roblox disconnected without a recognized recovery code · recovery paused',
  normal_exit: 'Roblox closed normally',
  unclear_exit: 'Roblox exited with an unclassified status · recovery paused',
  ended: 'Session ended in RbxDeck',
  browser_opened: 'Saved destination sent to the browser',
  browser_failed: 'Could not open the saved destination',
  target_changed: 'The saved game or invitation changed · recovery paused',
  breaker: 'Retry limit reached within 10 minutes',
};

interface Props {
  watches: RecoveryWatch[];
  sessions: DesktopSession[];
  refresh: () => Promise<void>;
}

type Dialog = { type: 'add' } | { type: 'rearm'; watch: RecoveryWatch };

export function WatchdogPanel({ watches, sessions, refresh }: Props) {
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [saved, setSaved] = useState<GameDto[] | null>(null);
  const [windowId, setWindowId] = useState('');
  const [gameId, setGameId] = useState('');
  const [autoOpen, setAutoOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const free = sessions.filter((session) =>
    !watches.some((watch) => watch.monitoring_process && watch.session_id === session.id));
  const candidates = dialog?.type === 'rearm'
    ? free.filter((session) => session.id !== dialog.watch.session_id) : free;
  const selectedWindow = candidates.find((session) => session.id === windowId);
  const selectedGame = saved?.find((game) => game.id === gameId);

  useEffect(() => {
    if (dialog?.type !== 'add') return;
    let current = true;
    games.list().then((list) => {
      if (current) setSaved(list);
    }).catch((failure: unknown) => {
      if (current) setError(accountError(failure));
    });
    return () => { current = false; };
  }, [dialog]);

  function start(next: Dialog) {
    setWindowId(next.type === 'rearm' ? '' : free.length === 1 ? free[0].id : '');
    setGameId('');
    setSaved(null);
    setAutoOpen(false);
    setError('');
    setDialog(next);
  }

  function close() {
    setError('');
    setDialog(null);
  }

  async function act(work: () => Promise<void>, dismiss = false) {
    setBusy(true);
    setError('');
    try {
      await work();
      if (dismiss) close();
    } catch (failure) {
      setError(accountError(failure));
    } finally {
      await refresh();
      setBusy(false);
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!selectedWindow || !dialog) return;
    if (dialog.type === 'rearm') {
      const id = dialog.watch.id;
      void act(() => watchdog.rearm(id, selectedWindow.id), true);
    } else if (selectedGame) {
      void act(() => watchdog.watch(selectedWindow.id, selectedGame.id, autoOpen), true);
    }
  }

  return (
    <section className="watchdog-panel" aria-labelledby="watchdog-title">
      <header className="watchdog-header">
        <div>
          <h2 id="watchdog-title"><Shield size={17} aria-hidden /> Watchdog</h2>
          <p>Watch a Roblox window and reopen its saved game page when recovery is available.</p>
        </div>
        <button className="button" type="button" disabled={busy || !free.length} onClick={() => start({ type: 'add' })}>
          <Plus size={15} aria-hidden /> Watch a Window
        </button>
      </header>
      {error && !dialog && <p className="message error" role="alert">{error}</p>}
      {watches.length === 0 && <p className="field-hint">No windows are being watched.</p>}
      {watches.length > 0 && (
        <ul className="watch-list" aria-label="Saved window watches">
          {watches.map((watch) => {
            const canOpen = watch.stage === 'ready' || watch.stage === 'scheduled';
            const canRearm = ['awaiting_player', 'ready', 'stopped', 'paused'].includes(watch.stage)
              && free.some((session) => session.id !== watch.session_id);
            return (
              <li className="watch-card" key={watch.id}>
                <div className="watch-row">
                  <div className="min-w-0">
                    <h3 title={watch.game}>
                      {watch.account_name ? `${watch.account_name} · ${watch.game}` : watch.game}
                    </h3>
                    <p className="field-hint">
                      PID {watch.pid} · {watch.account_name
                        ? 'Automatic account rejoin'
                        : watch.auto_open
                          ? 'Automatic browser handoff'
                          : 'Manual browser handoff'}
                    </p>
                  </div>
                  <span className={`status-tag ${watch.stage === 'watching' ? 'text-ok' : (watch.stage === 'paused' || watch.stage === 'stopped') ? 'text-danger' : ''}`}>
                    {watch.stage === 'scheduled' && watch.delay_seconds !== null
                      ? `Opening in ${watch.delay_seconds}s` : status[watch.stage]}
                  </span>
                  <div className="session-buttons">
                    {canOpen && <button className="button" type="button" disabled={busy}
                      onClick={() => void act(() => watchdog.open(watch.id))}>
                      <ExternalLink size={14} aria-hidden /> Open Saved Game
                    </button>}
                    {canRearm && <button className="button" type="button" disabled={busy}
                      onClick={() => start({ type: 'rearm', watch })}>Watch Replacement</button>}
                    <button className="button session-icon" type="button" disabled={busy}
                      aria-label={`Remove watch for PID ${watch.pid}`} title="Remove watch"
                      onClick={() => void act(() => watchdog.remove(watch.id))}><X size={15} aria-hidden /></button>
                  </div>
                </div>
                {watch.monitoring_process && <p className="field-hint">
                  {watch.log_attached ? 'Player log attached' : 'Waiting for a unique Player log'}
                </p>}
                {watch.stage === 'awaiting_player' && <p className="field-hint">
                  Join in Roblox, then select Watch Replacement for the new window.
                </p>}
                <details className="watch-history">
                  <summary>Activity history</summary>
                  <ol>
                    {watch.history.map((entry, index) => (
                      <li key={`${entry.at}-${index}`}>
                        <time dateTime={entry.at}>{new Date(entry.at).toLocaleTimeString()}</time>
                        <span>{events[entry.event]}{entry.code !== null && ` · Code ${entry.code}`}</span>
                      </li>
                    ))}
                  </ol>
                </details>
              </li>
            );
          })}
        </ul>
      )}
      {dialog && (
        <Modal title={dialog.type === 'add' ? 'Watch a Roblox window' : 'Watch a replacement window'} busy={busy} onCancel={close}>
          <form className="editor-form" onSubmit={submit}>
            <label>
              Roblox window
              <select className="field" value={selectedWindow?.id ?? ''} disabled={busy || !candidates.length}
                onChange={(event) => setWindowId(event.target.value)}>
                <option value="">{candidates.length ? 'Select a Roblox window' : 'No eligible windows'}</option>
                {candidates.map((session) => <option value={session.id} key={session.id}>{session.title} · PID {session.pid}</option>)}
              </select>
            </label>
            {dialog.type === 'add' && (
              <>
                <label>
                  Saved game
                  <select className="field" value={selectedGame?.id ?? ''} disabled={busy || !saved?.length}
                    onChange={(event) => setGameId(event.target.value)}>
                    <option value="">{saved?.length ? 'Select a saved game' : saved ? 'Save a game in Games first' : 'Loading saved games…'}</option>
                    {saved?.map((game) => (
                      <option value={game.id} key={game.id}>{game.name}{game.private_server ? ' · Private invitation' : ''}</option>
                    ))}
                  </select>
                </label>
                <label className="watch-option">
                  <input type="checkbox" checked={autoOpen} disabled={busy} onChange={(event) => setAutoOpen(event.target.checked)} />
                  Automatically open this saved page after a recoverable failure
                </label>
              </>
            )}
            <p className="field-hint">Roblox handles the browser account and join. Confirm the window matches the saved game.</p>
            {error && <p className="message error" role="alert">{error}</p>}
            <div className="dialog-actions">
              <button type="button" className="button" disabled={busy} onClick={close}>Cancel</button>
              <button type="submit" className="button primary" disabled={busy || !selectedWindow || (dialog.type === 'add' && !selectedGame)}>
                {busy ? 'Working…' : 'Start Watching'}
              </button>
            </div>
          </form>
        </Modal>
      )}
    </section>
  );
}
