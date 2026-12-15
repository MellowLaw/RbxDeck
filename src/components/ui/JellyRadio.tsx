import type { ReactNode } from 'react';

export interface JellyItem {
  value: string;
  label: ReactNode;
  icon?: ReactNode;
  disabled?: boolean;
}

interface Props {
  items: (string | JellyItem)[];
  value: string;
  onChange: (value: string) => void;
  size?: 'sm' | 'md';
  disabled?: boolean;
  ariaLabel?: string;
  className?: string;
}

export function JellyRadio({
  items,
  value,
  onChange,
  size = 'sm',
  disabled = false,
  ariaLabel = 'Options',
  className = '',
}: Props) {
  const list: JellyItem[] = items.map((it) => (typeof it === 'string' ? { value: it, label: it } : it));
  const activeIndex = list.findIndex((it) => it.value === value);

  return (
    <div
      role="radiogroup"
      aria-label={ariaLabel}
      data-size={size}
      data-disabled={disabled ? '' : undefined}
      className={`jelly-radio${className ? ` ${className}` : ''}`}
    >
      {list.map((item, idx) => {
        const isActive = item.value === value;
        const shift = activeIndex < 0 || isActive ? 0 : idx < activeIndex ? -2 : 2;
        return (
          <button
            key={item.value}
            type="button"
            role="radio"
            aria-checked={isActive}
            disabled={disabled || item.disabled}
            data-on={isActive ? 'true' : 'false'}
            className="jelly-radio__chip"
            style={{ ['--jr-shift' as string]: `${shift}px` }}
            onClick={() => {
              if (!disabled && !item.disabled && item.value !== value) onChange(item.value);
            }}
          >
            {item.icon && <span className="jelly-radio__icon">{item.icon}</span>}
            <span>{item.label}</span>
          </button>
        );
      })}
    </div>
  );
}
