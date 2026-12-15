import { useEffect, useId, useRef, useState, type PointerEvent } from 'react';

interface Props {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label?: string;
  disabled?: boolean;
  width?: number;
  height?: number;
  ariaLabel?: string;
  className?: string;
}

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

export function SquishSwitch({
  checked,
  onChange,
  label = '',
  disabled = false,
  width = 46,
  height = 24,
  ariaLabel,
  className = '',
}: Props) {
  const id = useId();
  const inset = Math.max(3, Math.round(height * 0.13));
  const thumb = height - inset * 2;
  const min = inset;
  const max = width - inset - thumb;
  const mid = (min + max) / 2;

  const trackRef = useRef<HTMLSpanElement>(null);
  const thumbRef = useRef<HTMLSpanElement>(null);
  const stateRef = useRef({ x: checked ? max : min, v: 0, dragging: false, hovered: false });
  const gripRef = useRef<{ id: number; startX: number; grab: number | null; moved: boolean } | null>(null);
  const skipClick = useRef(false);
  const [dragging, setDragging] = useState(false);

  useEffect(() => {
    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    const target = checked ? max : min;
    const st = stateRef.current;
    if (st.dragging) return;
    if (reduce) {
      st.x = target;
      st.v = 0;
      if (thumbRef.current) thumbRef.current.style.transform = `translate3d(${target}px, 0, 0)`;
      return;
    }

    let raf = 0;
    let last = performance.now();
    const step = (now: number) => {
      const dt = Math.min(0.032, (now - last) / 1000);
      last = now;
      const k = 320;
      const d = 24;
      const force = (target - st.x) * k - st.v * d;
      st.v += force * dt;
      st.x += st.v * dt;

      const stretch = 1 + Math.min(0.32, Math.abs(st.v) / 650);
      const hover = st.hovered ? 1.04 : 1;
      const sx = stretch * hover;
      const sy = hover / stretch;

      if (thumbRef.current) {
        thumbRef.current.style.transform = `translate3d(${st.x.toFixed(2)}px, 0, 0) scale(${sx.toFixed(3)}, ${sy.toFixed(3)})`;
      }

      if (Math.abs(target - st.x) > 0.08 || Math.abs(st.v) > 0.5) {
        raf = requestAnimationFrame(step);
      } else {
        st.x = target;
        st.v = 0;
        if (thumbRef.current) {
          thumbRef.current.style.transform = `translate3d(${target}px, 0, 0) scale(${hover}, ${hover})`;
        }
      }
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [checked, min, max]);

  const localX = (clientX: number) => {
    const el = trackRef.current;
    if (!el) return 0;
    return clientX - el.getBoundingClientRect().left;
  };

  function onPointerDown(e: PointerEvent<HTMLButtonElement>) {
    if (disabled || e.button !== 0) return;
    gripRef.current = { id: e.pointerId, startX: e.clientX, grab: null, moved: false };
    stateRef.current.dragging = true;
    setDragging(true);
    try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* noop */ }
  }

  function onPointerMove(e: PointerEvent<HTMLButtonElement>) {
    const g = gripRef.current;
    if (!g || g.id !== e.pointerId) return;
    const lx = localX(e.clientX);
    if (g.grab === null) {
      g.grab = lx - stateRef.current.x;
      return;
    }
    if (!g.moved && Math.abs(e.clientX - g.startX) > 4) g.moved = true;
    if (!g.moved) return;
    const nx = clamp(lx - g.grab, min, max);
    stateRef.current.x = nx;
    if (thumbRef.current) {
      thumbRef.current.style.transform = `translate3d(${nx.toFixed(2)}px, 0, 0) scale(1.12, 0.9)`;
    }
    const next = nx > mid;
    if (next !== checked) onChange(next);
  }

  function onPointerUp(e: PointerEvent<HTMLButtonElement>) {
    const g = gripRef.current;
    if (!g || g.id !== e.pointerId) return;
    gripRef.current = null;
    stateRef.current.dragging = false;
    setDragging(false);
    try { e.currentTarget.releasePointerCapture(e.pointerId); } catch { /* noop */ }
    if (!g.moved) onChange(!checked);
    skipClick.current = true;
    window.setTimeout(() => { skipClick.current = false; }, 0);
  }

  return (
    <span className={`squish-switch-root${className ? ` ${className}` : ''}`}>
      <button
        id={id}
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={ariaLabel || label || undefined}
        disabled={disabled}
        className="squish-switch"
        data-on={checked ? '' : undefined}
        data-held={dragging ? '' : undefined}
        style={{
          ['--ss-w' as string]: `${width}px`,
          ['--ss-h' as string]: `${height}px`,
          ['--ss-inset' as string]: `${inset}px`,
          ['--ss-thumb' as string]: `${thumb}px`,
        }}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onPointerEnter={() => { stateRef.current.hovered = true; }}
        onPointerLeave={() => { stateRef.current.hovered = false; }}
        onClick={() => {
          if (skipClick.current) {
            skipClick.current = false;
            return;
          }
          if (!disabled) onChange(!checked);
        }}
      >
        <span ref={trackRef} className="squish-switch__track">
          <span ref={thumbRef} className="squish-switch__thumb" aria-hidden="true"
            style={{ transform: `translate3d(${checked ? max : min}px, 0, 0)` }} />
        </span>
      </button>
      {label && <label htmlFor={id} className="squish-switch__label">{label}</label>}
    </span>
  );
}
