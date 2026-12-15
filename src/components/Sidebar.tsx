import { Gamepad2, Monitor, Moon, Settings2, Sun, UsersRound } from 'lucide-react';
import { useState } from 'react';

const views = [
  { id: 'games', title: 'Games', icon: Gamepad2 },
  { id: 'sessions', title: 'Sessions', icon: Monitor },
  { id: 'accounts', title: 'Accounts', icon: UsersRound },
  { id: 'settings', title: 'Settings', icon: Settings2 },
] as const;

export type View = (typeof views)[number]['id'];

interface Props {
  active: View;
  select: (view: View) => void;
  sessions: number;
  theme: 'dark' | 'light';
  toggleTheme: () => void;
}

export function Sidebar({ active, select, sessions, theme, toggleTheme }: Props) {
  const [expanded, setExpanded] = useState(false);

  return (
    <aside
      className="disney-nav"
      data-expanded={expanded ? 'true' : undefined}
      aria-label="Main navigation"
      onMouseEnter={() => setExpanded(true)}
      onMouseLeave={() => setExpanded(false)}
    >
      <div className="disney-nav__backdrop" aria-hidden="true" />
      <nav className="disney-nav__list">
        {views.map(({ id, title, icon: Icon }) => (
          <button
            key={id}
            type="button"
            className="disney-nav__item"
            aria-current={active === id ? 'page' : undefined}
            aria-label={title}
            onClick={(event) => {
              event.currentTarget.blur();
              select(id);
            }}
          >
            <span className="disney-nav__icon">
              <Icon size={20} strokeWidth={active === id ? 2.4 : 1.8} aria-hidden />
              {id === 'sessions' && sessions > 0 && (
                <span className="disney-nav__mini-count" aria-hidden>{sessions}</span>
              )}
            </span>
            <span className="disney-nav__label">
              <span>{title}</span>
              {id === 'sessions' && sessions > 0 && (
                <span className="disney-nav__count">{sessions}</span>
              )}
            </span>
          </button>
        ))}
        <button
          type="button"
          className="disney-nav__item disney-nav__theme"
          aria-label={theme === 'dark' ? 'Switch to light mode' : 'Switch to dark mode'}
          onClick={(event) => {
            event.currentTarget.blur();
            toggleTheme();
          }}
        >
          <span className="disney-nav__icon">
            {theme === 'dark'
              ? <Sun size={19} strokeWidth={1.8} aria-hidden />
              : <Moon size={19} strokeWidth={1.8} aria-hidden />}
          </span>
          <span className="disney-nav__label">{theme === 'dark' ? 'Light' : 'Dark'}</span>
        </button>
      </nav>
    </aside>
  );
}
