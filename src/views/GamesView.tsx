import { Check, ChevronDown, CircleAlert, Gamepad2, Loader2, Plus, RefreshCw, Search, Users, X } from 'lucide-react';
import { useEffect, useState, type FormEvent } from 'react';
import { GameCard } from '../components/GameCard';
import { Modal } from '../components/Modal';
import { GlideSelect } from '../components/ui/GlideSelect';
import { ScrambledText } from '../components/ui/ScrambledText';
import { SpecularButton } from '../components/ui/SpecularButton';
import { SquishSwitch } from '../components/ui/SquishSwitch';
import { games, launcher } from '../lib/tauri';
import type { AccountDto, GameDto, GameInput, LauncherStatusDto } from '../types/ipc';

interface EditorProps {
  game: GameDto | null;
  busy: boolean;
  error: string;
  save: (input: GameInput) => void;
  close: () => void;
  remove: () => void;
}

function GameEditor({ game, busy, error, save, close, remove }: EditorProps) {
  const [place, setPlace] = useState(game?.place_id ?? '');
  const [name, setName] = useState(game?.name ?? '');
  const [privateServer, setPrivateServer] = useState(game?.private_server ?? false);
  const [invitation, setInvitation] = useState('');

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    save({ id: game?.id ?? null, place, name, private_server: privateServer, invitation });
  }

  return (
    <Modal title={game ? 'Edit game' : 'Add game'} busy={busy} onCancel={close}>
      <form className="editor-form" onSubmit={handleSubmit}>
        <label>
          Place ID or URL
          <input className="field" value={place} onChange={(event) => setPlace(event.target.value)}
            placeholder="1818 or https://www.roblox.com/games/…" required maxLength={512}
            disabled={busy} spellCheck={false} />
        </label>
        <label>
          Name
          <input className="field" value={name} onChange={(event) => setName(event.target.value)}
            placeholder="Optional" maxLength={100} disabled={busy} />
        </label>
        <SquishSwitch
          checked={privateServer}
          onChange={setPrivateServer}
          label="Private server link"
          disabled={busy}
        />
        {privateServer && (
          <label>
            Invitation URL
            <input className="field" type="url" value={invitation}
              onChange={(event) => setInvitation(event.target.value)} autoComplete="off"
              spellCheck={false} maxLength={512} required={!game?.private_server}
              placeholder={game?.private_server ? 'Leave empty to keep saved link' : 'https://www.roblox.com/share?…'}
              disabled={busy} />
          </label>
        )}
        {error && <p role="alert" className="message error">{error}</p>}
        <div className="dialog-actions game-dialog-actions">
          {game && <button type="button" className="button remove" disabled={busy} onClick={remove}>Remove</button>}
          <button type="button" className="button" disabled={busy} onClick={close}>Cancel</button>
          <SpecularButton type="submit" disabled={busy}>
            {busy ? 'Saving…' : 'Save'}
          </SpecularButton>
        </div>
      </form>
    </Modal>
  );
}

type Dialog = { mode: 'edit'; game: GameDto | null } | { mode: 'remove'; game: GameDto };

const staggerOptions = [
  { value: '3', label: '3s', tag: 'Fast' },
  { value: '5', label: '5s' },
  { value: '8', label: '8s', tag: 'Safe' },
  { value: '10', label: '10s' },
  { value: '15', label: '15s' },
];

function RosterTile({ account, active, disabled, toggle }: {
  account: AccountDto;
  active: boolean;
  disabled: boolean;
  toggle: () => void;
}) {
  const initials = Array.from(account.username).slice(0, 2).join('').toUpperCase();
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={toggle}
      className={`roster-tile${active ? ' active' : ''}`}
      title={account.username}
      aria-pressed={active}
    >
      <span className="roster-tile__avatar" aria-hidden>
        {account.avatar_url
          ? <img src={account.avatar_url} alt="" referrerPolicy="no-referrer" />
          : initials}
      </span>
      <span className="roster-tile__name">{account.username}</span>
      <span className="roster-tile__check" aria-hidden>
        {active && <Check size={13} strokeWidth={2.8} />}
      </span>
    </button>
  );
}

export function GamesView({ active, onLaunchActivity }: { active: boolean; onLaunchActivity?: () => void }) {
  const [items, setItems] = useState<GameDto[] | null>(null);
  const [launcherStatus, setLauncherStatus] = useState<LauncherStatusDto | null>(null);
  const [selectedAccounts, setSelectedAccounts] = useState<string[]>([]);
  const [rosterOpen, setRosterOpen] = useState(false);
  const [staggerSecs, setStaggerSecs] = useState(8);
  const [autoTile, setAutoTile] = useState(true);
  const [sameServer, setSameServer] = useState(true);
  const [query, setQuery] = useState('');
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [busy, setBusy] = useState<'load' | 'save' | 'remove' | 'open' | 'launcher' | null>('load');
  const [openingId, setOpeningId] = useState<string | null>(null);
  const [launchingGameId, setLaunchingGameId] = useState<string | null>(null);
  const filter = query.trim().toLocaleLowerCase();
  const visible = items?.filter((game) => game.name.toLocaleLowerCase().includes(filter)
    || game.place_id.includes(filter)) ?? [];

  function syncLauncherDraft(status: LauncherStatusDto) {
    setLauncherStatus(status);
    setSelectedAccounts(status.selected_accounts);
    setStaggerSecs(status.stagger_secs);
    setAutoTile(status.auto_tile_after_launch);
    setSameServer(status.same_server);
    if (status.selected_accounts.length === 0 && status.accounts.length > 0) {
      setRosterOpen(true);
    }
  }

  useEffect(() => {
    let current = true;
    Promise.all([games.list(), launcher.status()]).then(
      ([saved, status]) => {
        if (!current) return;
        setItems(saved);
        syncLauncherDraft(status);
        if (saved.some((g) => !g.cover_url)) {
          void games.refreshMetadata().then((updated) => {
            if (current) setItems(updated);
          }).catch(() => {});
        }
      },
      (failure: unknown) => {
        if (current) setError(typeof failure === 'string' ? failure : 'Could not load saved games.');
      },
    ).finally(() => { if (current) setBusy(null); });
    return () => { current = false; };
  }, []);

  useEffect(() => {
    if (!active) return;
    let current = true;
    void launcher.status().then((status) => {
      if (!current) return;
      setLauncherStatus(status);
      if (selectedAccounts.length === 0 || !draftDirty) {
        setSelectedAccounts(status.selected_accounts);
        setStaggerSecs(status.stagger_secs);
        setAutoTile(status.auto_tile_after_launch);
        setSameServer(status.same_server);
      }
    }).catch(() => {});
    return () => { current = false; };
  }, [active]);

  useEffect(() => {
    if (!launcherStatus?.running) {
      setLaunchingGameId(null);
      return;
    }
    const timer = window.setInterval(() => {
      void launcher.status().then((status) => {
        setLauncherStatus(status);
        if (!status.running) {
          setLaunchingGameId(null);
          onLaunchActivity?.();
        }
      });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [launcherStatus?.running, onLaunchActivity]);

  async function act(action: NonNullable<typeof busy>, work: () => Promise<void>) {
    setError('');
    setNotice('');
    setBusy(action);
    try {
      await work();
    } catch (failure) {
      setError(typeof failure === 'string' ? failure : 'Action failed.');
    } finally {
      setBusy(null);
      setOpeningId(null);
    }
  }

  function edit(game: GameDto | null) {
    setError('');
    setDialog({ mode: 'edit', game });
  }

  function close() {
    setError('');
    setDialog(null);
  }

  function save(input: GameInput) {
    void act('save', async () => {
      setItems(await games.save(input));
      setQuery('');
      close();
    });
  }

  function remove(game: GameDto) {
    void act('remove', async () => {
      setItems(await games.remove(game.id));
      close();
    });
  }

  function open(game: GameDto) {
    setOpeningId(game.id);
    void act('open', async () => {
      await games.open(game.id);
    });
  }

  function launchAccounts(game: GameDto) {
    if (selectedAccounts.length === 0) {
      setError('Select at least one account.');
      setRosterOpen(true);
      return;
    }
    setOpeningId(game.id);
    setLaunchingGameId(game.id);
    void act('open', async () => {
      if (draftDirty) {
        const saved = await launcher.configure(selectedAccounts, staggerSecs, autoTile, sameServer);
        syncLauncherDraft(saved);
      }
      setLauncherStatus(await launcher.start(game.id));
      onLaunchActivity?.();
    });
  }

  function refreshLauncher() {
    void act('launcher', async () => {
      const [status, updatedGames] = await Promise.all([launcher.status(), games.refreshMetadata()]);
      syncLauncherDraft(status);
      setItems(updatedGames);
    });
  }

  function toggleAccount(id: string) {
    setSelectedAccounts((current) =>
      current.includes(id) ? current.filter((item) => item !== id) : [...current, id],
    );
  }

  function saveLauncherConfig() {
    void act('launcher', async () => {
      const status = await launcher.configure(selectedAccounts, staggerSecs, autoTile, sameServer);
      syncLauncherDraft(status);
      setNotice('Saved.');
    });
  }

  function cancelLaunch() {
    void act('launcher', async () => {
      setLauncherStatus(await launcher.cancel());
    });
  }

  const readyAccountCount = launcherStatus?.roblox_installed ? selectedAccounts.length : 0;
  const locked = busy !== null || Boolean(launcherStatus?.running);
  const savedSelection = launcherStatus?.selected_accounts ?? [];
  const draftDirty = launcherStatus !== null && (
    staggerSecs !== launcherStatus.stagger_secs
    || autoTile !== launcherStatus.auto_tile_after_launch
    || sameServer !== launcherStatus.same_server
    || selectedAccounts.length !== savedSelection.length
    || selectedAccounts.some((id, index) => savedSelection[index] !== id)
  );
  const allAccounts = launcherStatus?.accounts ?? [];
  const selectedAccountObjs = allAccounts.filter((a) => selectedAccounts.includes(a.id));
  const allGroups = Array.from(new Set(allAccounts.flatMap((a) => a.groups)));

  return (
    <section className="page" aria-labelledby="games-title">
      <header className="view-header">
        <ScrambledText as="h1" id="games-title">Games</ScrambledText>
        <div className="header-actions">
          <label className="game-search">
            <Search size={15} aria-hidden />
            <input className="field" type="search" value={query}
              onChange={(event) => setQuery(event.target.value)} placeholder="Search…"
              aria-label="Search games" />
          </label>
          <SpecularButton type="button" disabled={busy !== null || !items}
            onClick={() => edit(null)}>
            <Plus size={16} aria-hidden /> Add Game
          </SpecularButton>
        </div>
      </header>

      {launcherStatus && (
        <div className="launcher-strip" aria-label="Multi-Account Launcher">
          <div className="launch-dock">
            <button
              type="button"
              className="roster-trigger"
              aria-expanded={rosterOpen}
              onClick={() => setRosterOpen((openState) => !openState)}
            >
              {selectedAccountObjs.length > 0 ? (
                <span className="avatar-stack" aria-hidden>
                  {selectedAccountObjs.slice(0, 5).map((acc) => (
                    <span key={acc.id} className="avatar-stack__item">
                      {acc.avatar_url
                        ? <img src={acc.avatar_url} alt="" referrerPolicy="no-referrer" />
                        : Array.from(acc.username).slice(0, 1).join('').toUpperCase()}
                    </span>
                  ))}
                  {selectedAccountObjs.length > 5 && (
                    <span className="avatar-stack__item avatar-stack__more">
                      +{selectedAccountObjs.length - 5}
                    </span>
                  )}
                </span>
              ) : (
                <Users size={16} aria-hidden />
              )}
              <span className="roster-trigger__count">
                {selectedAccounts.length} / {allAccounts.length} Accounts
              </span>
              <span className={`status-tag ${launcherStatus.roblox_installed ? 'text-ok' : 'text-danger'}`}>
                {launcherStatus.roblox_installed
                  ? launcherStatus.running_players > 0
                    ? `${launcherStatus.running_players} running`
                    : 'Ready'
                  : 'Roblox missing'}
              </span>
              <ChevronDown
                size={15}
                className={`roster-trigger__chevron${rosterOpen ? ' open' : ''}`}
                aria-hidden
              />
            </button>

            {launcherStatus.roblox_installed && (
              <div className="launch-dock__controls">
                <div className="launcher-inline">
                  <span>Stagger</span>
                  <GlideSelect
                    options={staggerOptions}
                    value={String(staggerSecs)}
                    onChange={(val) => setStaggerSecs(Number(val))}
                    disabled={locked}
                    size="sm"
                    menuWidth={120}
                    ariaLabel="Stagger delay"
                  />
                </div>
                <SquishSwitch
                  checked={autoTile}
                  onChange={setAutoTile}
                  label="Auto-tile"
                  disabled={locked}
                  width={42}
                  height={22}
                />
                <SquishSwitch
                  checked={sameServer}
                  onChange={setSameServer}
                  label="Same server"
                  disabled={locked}
                  width={42}
                  height={22}
                />
                {draftDirty && (
                  <SpecularButton type="button" size="sm"
                    disabled={locked || selectedAccounts.length === 0}
                    onClick={saveLauncherConfig}>Save</SpecularButton>
                )}
              </div>
            )}
          </div>

          {rosterOpen && launcherStatus.roblox_installed && (
            <div className="roster-drawer">
              <div className="roster-drawer__bar">
                <span className="field-hint">Select accounts to launch together</span>
                <div className="launcher-quick-picks">
                  {allGroups.map((group) => (
                    <button key={group} type="button" className="button compact-btn" disabled={locked}
                      onClick={() => setSelectedAccounts(
                        allAccounts
                          .filter((a) => a.groups.some((g) => g.toLowerCase() === group.toLowerCase()))
                          .map((a) => a.id),
                      )}>{group}</button>
                  ))}
                  <button type="button" className="button compact-btn" disabled={locked}
                    onClick={() => setSelectedAccounts(allAccounts.map((a) => a.id))}>All</button>
                  <button type="button" className="button compact-btn" disabled={locked}
                    onClick={() => setSelectedAccounts([])}>None</button>
                  <button className="button compact-btn" type="button" disabled={locked} onClick={refreshLauncher}
                    title="Refresh"><RefreshCw size={13} aria-hidden /></button>
                </div>
              </div>
              {allAccounts.length > 0 ? (
                <div className="roster-grid">
                  {allAccounts.map((account) => (
                    <RosterTile
                      key={account.id}
                      account={account}
                      active={selectedAccounts.includes(account.id)}
                      disabled={locked}
                      toggle={() => toggleAccount(account.id)}
                    />
                  ))}
                </div>
              ) : (
                <span className="field-hint"><Users size={14} aria-hidden /> Add accounts on Accounts.</span>
              )}
            </div>
          )}

          {launcherStatus.running && (
            <div className="launcher-progress" role="status">
              <div className="launcher-progress__top">
                <span className="launcher-progress__label">
                  <Loader2 size={14} className="spin" aria-hidden />
                  Launching {launcherStatus.current_index} / {launcherStatus.total}
                  {launcherStatus.current_account ? ` · ${launcherStatus.current_account}` : ''}
                </span>
                <button className="button danger compact-btn" type="button" onClick={cancelLaunch}>
                  <X size={13} aria-hidden /> Cancel
                </button>
              </div>
              <div className="launcher-progress__bar" aria-hidden>
                <div
                  className="launcher-progress__fill"
                  style={{ width: `${Math.min(100, Math.round((launcherStatus.current_index / Math.max(1, launcherStatus.total)) * 100))}%` }}
                />
              </div>
            </div>
          )}
          {!launcherStatus.running && launcherStatus.last_message && (
            <p className="field-hint" role="status">{launcherStatus.last_message}</p>
          )}
        </div>
      )}

      {error && !dialog && <p role="alert" className="message error"><CircleAlert size={16} aria-hidden />{error}</p>}
      {notice && <p role="status" className="message">{notice}</p>}
      {!items && busy === 'load' && <p className="empty-state" role="status">Loading…</p>}
      {items && items.length === 0 && (
        <div className="empty-state">
          <span className="empty-icon"><Gamepad2 size={26} aria-hidden /></span>
          <h3>No games saved</h3>
        </div>
      )}
      {!!items?.length && (visible.length ? (
        <ul className="game-grid" aria-label="Saved Roblox games">
          {visible.map((game) => (
            <li key={game.id}>
              <GameCard game={game} disabled={locked}
                opening={openingId === game.id}
                launching={Boolean(launcherStatus?.running && launchingGameId === game.id)}
                launchProgress={launcherStatus ? `${launcherStatus.current_index}/${launcherStatus.total}` : ''}
                accountCount={readyAccountCount}
                onEdit={() => edit(game)} onOpen={() => open(game)}
                onLaunchAccounts={() => launchAccounts(game)} />
            </li>
          ))}
        </ul>
      ) : <p role="status" className="empty-state">No matches.</p>)}

      {dialog?.mode === 'edit' && (
        <GameEditor game={dialog.game} busy={busy !== null} error={error} save={save} close={close}
          remove={() => {
            if (dialog.game) {
              setError('');
              setDialog({ mode: 'remove', game: dialog.game });
            }
          }} />
      )}
      {dialog?.mode === 'remove' && (
        <Modal key="remove-game" title="Are you sure?" busy={busy !== null} onCancel={close}>
          <p>Are you sure you want to remove <strong>{dialog.game.name}</strong>?</p>
          {error && <p role="alert" className="message error">{error}</p>}
          <div className="dialog-actions">
            <button className="button" type="button" disabled={busy !== null} onClick={close}>Cancel</button>
            <button className="button danger" type="button" disabled={busy !== null}
              onClick={() => remove(dialog.game)}>Yes, Remove</button>
          </div>
        </Modal>
      )}
    </section>
  );
}
