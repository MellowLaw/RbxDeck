import { useRef, type MouseEventHandler, type PointerEvent, type ReactNode } from 'react';

interface Props {
  children: ReactNode;
  size?: 'sm' | 'md' | 'lg';
  variant?: 'primary' | 'subtle';
  disabled?: boolean;
  onClick?: MouseEventHandler<HTMLButtonElement>;
  type?: 'button' | 'submit';
  value?: string;
  className?: string;
  title?: string;
  ariaLabel?: string;
}

export function SpecularButton({
  children,
  size = 'md',
  variant = 'primary',
  disabled = false,
  onClick,
  type = 'button',
  value,
  className = '',
  title,
  ariaLabel,
}: Props) {
  const btnRef = useRef<HTMLButtonElement>(null);

  function onPointerMove(e: PointerEvent<HTMLButtonElement>) {
    const el = btnRef.current;
    if (!el || disabled) return;
    const rect = el.getBoundingClientRect();
    const x = ((e.clientX - rect.left) / Math.max(1, rect.width)) * 100;
    const y = ((e.clientY - rect.top) / Math.max(1, rect.height)) * 100;
    el.style.setProperty('--mx', `${x.toFixed(1)}%`);
    el.style.setProperty('--my', `${y.toFixed(1)}%`);
  }

  return (
    <button
      ref={btnRef}
      type={type}
      value={value}
      disabled={disabled}
      title={title}
      aria-label={ariaLabel}
      onClick={onClick}
      onPointerMove={onPointerMove}
      className={`specular-btn specular-btn--${size} specular-btn--${variant}${className ? ` ${className}` : ''}`}
    >
      <span className="specular-btn__rim" aria-hidden="true" />
      <span className="specular-btn__label">{children}</span>
    </button>
  );
}
