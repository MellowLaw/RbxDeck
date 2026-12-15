import { ExternalLink, Gamepad2, Layers, Loader2, Pencil } from 'lucide-react';
import { useState } from 'react';
import { SpecularButton } from './ui/SpecularButton';
import type { GameDto } from '../types/ipc';

interface Props {
  game: GameDto;
  disabled: boolean;
  opening: boolean;
  launching?: boolean;
  launchProgress?: string;
  accountCount: number;
  onEdit: () => void;
  onOpen: () => void;
  onLaunchAccounts: () => void;
}

export function GameCard({
  game,
  disabled,
  opening,
  launching = false,
  launchProgress = '',
  accountCount,
  onEdit,
  onOpen,
  onLaunchAccounts,
}: Props) {
  const [failedCover, setFailedCover] = useState<string | null>(null);
  const cover = game.cover_url;
  const isBusy = opening || launching;

  return (
    <article className={`game-card${launching ? ' is-launching' : ''}`}>
      <div className="game-cover">
        {cover && cover !== failedCover
          ? <img src={cover} alt="" referrerPolicy="no-referrer" onError={() => setFailedCover(cover)} />
          : <Gamepad2 size={30} aria-hidden />}
        <span className="game-mode">{game.private_server ? 'Private' : 'Public'}</span>
        <button className="button game-edit" type="button" disabled={disabled} onClick={onEdit}
          aria-label={`Edit ${game.name}`} title="Edit">
          <Pencil size={13} aria-hidden />
        </button>
      </div>
      <div className="game-card-body">
        <h3 title={game.name}>{game.name}</h3>
        <p className="place-id">{game.place_id}</p>
        {accountCount > 0 ? (
          <div className="game-card-actions">
            <SpecularButton size="sm" disabled={disabled} onClick={onLaunchAccounts} className="launch-spec-btn">
              {isBusy ? <Loader2 size={14} className="spin" aria-hidden /> : <Layers size={14} aria-hidden />}
              {launching
                ? `Launching ${launchProgress}…`
                : opening
                  ? 'Starting…'
                  : `Launch ${accountCount}`}
            </SpecularButton>
            <button className="button session-icon" type="button" disabled={disabled} onClick={onOpen}
              aria-label="Open in browser" title="Open in browser">
              <ExternalLink size={14} aria-hidden />
            </button>
          </div>
        ) : (
          <SpecularButton size="sm" disabled={disabled} onClick={onOpen} className="launch-spec-btn">
            {opening ? <Loader2 size={14} className="spin" aria-hidden /> : <ExternalLink size={14} aria-hidden />}
            {opening ? 'Opening…' : game.private_server ? 'Open Private' : 'Open Game'}
          </SpecularButton>
        )}
      </div>
    </article>
  );
}
