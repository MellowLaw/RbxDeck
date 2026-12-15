import { CircleAlert, Plus, RefreshCw, ShieldCheck, Tags, Trash2, UsersRound } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Modal } from '../components/Modal';
import { GlideSelect } from '../components/ui/GlideSelect';
import { ScrambledText } from '../components/ui/ScrambledText';
import { SpecularButton } from '../components/ui/SpecularButton';
import { accountError, accounts } from '../lib/tauri';
import type { AccountDto, CookieHealth } from '../types/ipc';

const healthLabels: Record<CookieHealth, string> = {
  valid: 'Valid',
  expired: 'Expired',
  unavailable: 'Unchecked',
};

function AccountAvatar({ account }: { account: AccountDto }) {
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  const url = account.avatar_url;
  return (
    <span className="avatar" aria-hidden>
      {url && url !== failedUrl
        ? <img src={url} alt="" onError={() => setFailedUrl(url)} referrerPolicy="no-referrer" />
        : Array.from(account.display_name.trim() || account.username).slice(0, 2).join('').toUpperCase()}
    </span>
  );
}

export function AccountsView() {
  const [items, setItems] = useState<AccountDto[] | null>(null);
  const [busy, setBusy] = useState<'list' | 'verify' | 'login' | 'cancel' | 'remove' | 'groups' | null>('list');
  const [dialog, setDialog] = useState<'login' | { mode: 'remove' | 'groups'; account: AccountDto } | null>(null);
  const [groupDraft, setGroupDraft] = useState('');
  const [groupFilter, setGroupFilter] = useState('');
  const [error, setError] = useState('');
  const [loginHint, setLoginHint] = useState('');
  const [notice, setNotice] = useState('');
  const groupOptions = new Map(items?.flatMap((account) => account.groups)
    .map((group) => [group.toLowerCase(), group] as const));
  const activeFilter = groupOptions.has(groupFilter) ? groupFilter : '';
  const visible = items?.filter((account) => !activeFilter
    || account.groups.some((group) => group.toLowerCase() === activeFilter));

  useEffect(() => {
    let current = true;
    accounts.list().then(
      (result) => {
        if (!current) return;
        setItems(result);
        if (result.some((account) => !account.avatar_url)) {
          void accounts.refreshAvatars().then((updated) => {
            if (current) setItems(updated);
          }).catch(() => {});
        }
      },
      (failure: unknown) => { if (current) setError(accountError(failure)); },
    ).finally(() => { if (current) setBusy(null); });
    return () => { current = false; };
  }, []);

  async function act(action: NonNullable<typeof busy>, work: () => Promise<void>) {
    setBusy(action);
    setError('');
    setNotice('');
    try {
      await work();
    } catch (failure) {
      setError(accountError(failure));
    } finally {
      setBusy(null);
    }
  }

  function startLogin() {
    void act('login', async () => {
      await accounts.startLogin();
      setLoginHint('');
      setDialog('login');
    });
  }

  function finishLogin() {
    void act('login', async () => {
      setLoginHint('');
      const result = await accounts.finishLogin().catch((failure: unknown) => {
        setDialog(null);
        throw failure;
      });
      if (result.status === 'pending') {
        setLoginHint('Complete sign-in in the Roblox window, then try again.');
        return;
      }
      setDialog(null);
      if (result.status === 'saved') {
        setItems(result.accounts);
        setNotice('Account saved.');
      } else {
        setNotice('Sign-in cancelled.');
      }
    });
  }

  function cancelLogin() {
    void act('cancel', async () => {
      await accounts.cancelLogin();
      setDialog(null);
    });
  }

  function verifyAll() {
    void act('verify', async () => {
      const result = await accounts.verifyAll();
      setItems(result);
      setNotice(result.some((account) => account.health === 'unavailable')
        ? 'Some accounts could not be checked.'
        : 'All accounts checked.');
    });
  }

  function removeAccount(account: AccountDto) {
    void act('remove', async () => {
      setItems(await accounts.remove(account.id));
      setDialog(null);
      setNotice(`Removed @${account.username}.`);
    });
  }

  function saveGroups(account: AccountDto) {
    void act('groups', async () => {
      setItems(await accounts.setGroups(account.id, groupDraft.split(',')));
      setDialog(null);
      setNotice('Groups updated.');
    });
  }

  const filterSelectOptions = [
    { value: '', label: 'All groups' },
    ...Array.from(groupOptions, ([key, label]) => ({ value: key, label })),
  ];

  return (
    <section className="page" aria-labelledby="accounts-title">
      <header className="view-header">
        <div className="session-title-group">
          <ScrambledText as="h1" id="accounts-title">Accounts</ScrambledText>
          {items && <span className="count">{items.length}</span>}
          <span className="status-tag text-ok" title="Encrypted locally via Windows DPAPI · Passwords never stored">
            <ShieldCheck size={13} aria-hidden /> DPAPI
          </span>
        </div>
        <div className="header-actions">
          {groupOptions.size > 0 && (
            <GlideSelect
              options={filterSelectOptions}
              value={activeFilter}
              onChange={setGroupFilter}
              size="sm"
              menuWidth={150}
              ariaLabel="Filter by group"
            />
          )}
          <button className="button" disabled={busy !== null || !items?.length} onClick={verifyAll}>
            <RefreshCw size={15} aria-hidden /> {busy === 'verify' ? 'Verifying…' : 'Verify All'}
          </button>
          <SpecularButton disabled={busy !== null || !items} onClick={startLogin}>
            <Plus size={16} aria-hidden /> Add Account
          </SpecularButton>
        </div>
      </header>
      {error && !dialog && <p role="alert" className="message error"><CircleAlert size={16} aria-hidden />{error}</p>}
      {notice && <p role="status" className="message">{notice}</p>}

      {!items && busy === 'list' && <p role="status" className="empty-state">Opening vault…</p>}
      {!items && busy === null && (
        <button className="button" onClick={() => void act('list', async () => setItems(await accounts.list()))}>
          <RefreshCw size={15} aria-hidden /> Retry
        </button>
      )}
      {items?.length === 0 && (
        <div className="empty-state">
          <span className="empty-icon"><UsersRound size={25} aria-hidden /></span>
          <h3>No accounts saved</h3>
        </div>
      )}
      {!!visible?.length && (
        <ul className="account-grid" aria-label="Saved Roblox accounts">
          {visible.map((account) => (
            <li key={account.id} className="account-card">
              <div className="account-identity">
                <AccountAvatar account={account} />
                <div className="min-w-0">
                  <h3 title={account.display_name}>{account.display_name}</h3>
                  <p title={account.username}>@{account.username}</p>
                </div>
                <button className="button account-tags" aria-label={`Edit groups for @${account.username}`}
                  title="Edit groups" disabled={busy !== null}
                  onClick={() => {
                    setError('');
                    setGroupDraft(account.groups.join(', '));
                    setDialog({ mode: 'groups', account });
                  }}>
                  <Tags size={15} aria-hidden />
                </button>
              </div>
              {!!account.groups.length && (
                <ul className="groups" aria-label="Account groups">
                  {account.groups.map((group) => <li key={group}>{group}</li>)}
                </ul>
              )}
              <div className="account-controls">
                <span className={`status-tag ${account.health === 'valid' ? 'text-ok' : account.health === 'expired' ? 'text-danger' : ''}`}>
                  {healthLabels[account.health]}
                </span>
                <button
                  className="button remove"
                  aria-label={`Remove @${account.username}`}
                  disabled={busy !== null}
                  onClick={() => { setError(''); setDialog({ mode: 'remove', account }); }}
                >
                  <Trash2 size={14} aria-hidden /> Remove
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}

      {dialog === 'login' && (
        <Modal title="Add a Roblox account" busy={busy !== null} onCancel={cancelLogin}>
          <p>Sign in in the Roblox window, then click Finish Login.</p>
          {loginHint && <p role="status" className="message">{loginHint}</p>}
          {error && <p role="alert" className="message error">{error}</p>}
          <div className="dialog-actions">
            <button className="button" disabled={busy !== null} onClick={cancelLogin}>
              {busy === 'cancel' ? 'Cancelling…' : 'Cancel'}
            </button>
            <SpecularButton disabled={busy !== null} onClick={finishLogin}>
              {busy === 'login' ? 'Finishing…' : 'Finish Login'}
            </SpecularButton>
          </div>
        </Modal>
      )}
      {dialog && dialog !== 'login' && dialog.mode === 'groups' && (
        <Modal title={`Groups · @${dialog.account.username}`} busy={busy !== null} onCancel={() => setDialog(null)}>
          <form className="editor-form" onSubmit={(event) => {
            event.preventDefault();
            saveGroups(dialog.account);
          }}>
            <label>
              Groups (comma-separated)
              <input className="field" value={groupDraft} placeholder="Main, AFK"
                onChange={(event) => setGroupDraft(event.target.value)} disabled={busy !== null} />
            </label>
            {error && <p role="alert" className="message error">{error}</p>}
            <div className="dialog-actions">
              <button className="button" type="button" disabled={busy !== null} onClick={() => setDialog(null)}>Cancel</button>
              <SpecularButton type="submit" disabled={busy !== null}>
                {busy === 'groups' ? 'Saving…' : 'Save'}
              </SpecularButton>
            </div>
          </form>
        </Modal>
      )}
      {dialog && dialog !== 'login' && dialog.mode === 'remove' && (
        <Modal key="remove-account" title="Are you sure?" busy={busy !== null} onCancel={() => setDialog(null)}>
          <p>Are you sure you want to remove <strong>@{dialog.account.username}</strong> and its saved session from this PC?</p>
          {error && <p role="alert" className="message error">{error}</p>}
          <div className="dialog-actions">
            <button className="button" disabled={busy !== null} onClick={() => setDialog(null)}>Cancel</button>
            <button className="button danger" disabled={busy !== null} onClick={() => removeAccount(dialog.account)}>
              {busy === 'remove' ? 'Removing…' : 'Yes, Remove'}
            </button>
          </div>
        </Modal>
      )}
    </section>
  );
}
