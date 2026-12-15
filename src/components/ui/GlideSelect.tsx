import { Check, ChevronDown } from 'lucide-react';
import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react';

export interface GlideOption {
  value: string;
  label: string;
  tag?: string;
}

interface Props {
  options: (string | GlideOption)[];
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  size?: 'sm' | 'md';
  menuWidth?: number;
  align?: 'left' | 'right';
  disabled?: boolean;
  ariaLabel?: string;
  className?: string;
}

const SIZES = {
  sm: { chip: 30, row: 28, font: 12 },
  md: { chip: 36, row: 32, font: 13 },
};

export function GlideSelect({
  options,
  value,
  onChange,
  placeholder = 'Select…',
  size = 'sm',
  menuWidth = 172,
  align = 'left',
  disabled = false,
  ariaLabel = 'Select',
  className = '',
}: Props) {
  const items: GlideOption[] = options.map((o) => (typeof o === 'string' ? { value: o, label: o } : o));
  const selected = items.findIndex((it) => it.value === value);
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState<number | null>(null);
  const [side, setSide] = useState<'bottom' | 'top'>('bottom');
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const pillRef = useRef<HTMLSpanElement>(null);
  const id = useId();
  const s = SIZES[size];
  const step = s.row + 2;

  useLayoutEffect(() => {
    if (!open || !rootRef.current || !menuRef.current) return;
    const rect = rootRef.current.getBoundingClientRect();
    const need = menuRef.current.offsetHeight + 8;
    setSide(rect.bottom + need > window.innerHeight ? 'top' : 'bottom');
  }, [open]);

  useLayoutEffect(() => {
    const p = pillRef.current;
    if (!p || !open) return;
    if (active === null) {
      p.style.opacity = '0';
      return;
    }
    p.style.transform = `translateY(${active * step}px)`;
    p.style.opacity = '1';
  }, [active, open, step]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: globalThis.PointerEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
        setActive(null);
      }
    };
    document.addEventListener('pointerdown', onDown, true);
    return () => document.removeEventListener('pointerdown', onDown, true);
  }, [open]);

  function pick(index: number) {
    const item = items[index];
    if (item && item.value !== value) onChange(item.value);
    setOpen(false);
    setActive(null);
    triggerRef.current?.focus({ preventScroll: true });
  }

  function onKeyDown(e: KeyboardEvent<HTMLButtonElement>) {
    if (!open) {
      if (e.key === 'Enter' || e.key === ' ' || e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        setActive(selected >= 0 ? selected : 0);
        setOpen(true);
      }
      return;
    }
    const cur = active ?? Math.max(0, selected);
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive(Math.min(items.length - 1, cur + 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive(Math.max(0, cur - 1));
    } else if (e.key === 'Home') {
      e.preventDefault();
      setActive(0);
    } else if (e.key === 'End') {
      e.preventDefault();
      setActive(items.length - 1);
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      pick(cur);
    } else if (e.key === 'Escape' || e.key === 'Tab') {
      if (e.key === 'Escape') e.preventDefault();
      setOpen(false);
      setActive(null);
    }
  }

  return (
    <div
      ref={rootRef}
      className={`glide-select${className ? ` ${className}` : ''}`}
      data-disabled={disabled ? '' : undefined}
      style={{
        ['--gs-chip' as string]: `${s.chip}px`,
        ['--gs-row' as string]: `${s.row}px`,
        ['--gs-font' as string]: `${s.font}px`,
        ['--gs-menu-w' as string]: `${menuWidth}px`,
      }}
    >
      <button
        ref={triggerRef}
        type="button"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={`${id}-list`}
        aria-label={ariaLabel}
        disabled={disabled}
        className="glide-select__trigger"
        onClick={() => {
          if (disabled) return;
          if (open) {
            setOpen(false);
            setActive(null);
          } else {
            setActive(selected >= 0 ? selected : 0);
            setOpen(true);
          }
        }}
        onKeyDown={onKeyDown}
      >
        <span className="glide-select__label">
          {selected >= 0 ? items[selected].label : placeholder}
        </span>
        <ChevronDown size={13} className="glide-select__chevron" aria-hidden />
      </button>
      {open && (
        <div ref={menuRef} className="glide-select__menu" data-side={side} data-align={align}>
          <div id={`${id}-list`} role="listbox" aria-label={ariaLabel} className="glide-select__list"
            onPointerLeave={() => setActive(selected >= 0 ? selected : null)}>
            <span ref={pillRef} className="glide-select__pill" aria-hidden="true" />
            {items.map((item, i) => (
              <div
                key={item.value}
                role="option"
                aria-selected={i === selected}
                className="glide-select__option"
                onPointerEnter={() => setActive(i)}
                onClick={() => pick(i)}
              >
                <span className="glide-select__name">{item.label}</span>
                {item.tag && <span className="glide-select__tag">{item.tag}</span>}
                <Check size={13} className="glide-select__check" data-on={i === selected ? '' : undefined} aria-hidden />
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
