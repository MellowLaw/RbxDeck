import { useEffect, useRef, useState } from 'react';

interface Props {
  children: string;
  as?: 'h1' | 'h2' | 'span';
  id?: string;
  className?: string;
  duration?: number;
  scrambleChars?: string;
  radius?: number;
  intro?: boolean;
  clickBurst?: boolean;
}

export function ScrambledText({
  children,
  as: Tag = 'h1',
  id,
  className = '',
  duration = 0.65,
  scrambleChars = '.:/\\-_',
  radius = 85,
  intro = true,
  clickBurst = true,
}: Props) {
  const [rendered, setRendered] = useState(children);
  const rootRef = useRef<HTMLHeadingElement & HTMLSpanElement>(null);
  const rafRef = useRef(0);

  useEffect(() => {
    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    if (!intro || reduce || !children) {
      setRendered(children);
      return;
    }

    const chars = Array.from(children);
    const pool = scrambleChars || '.:';
    const start = performance.now();
    const totalMs = Math.max(200, duration * 1000);
    const delays = chars.map((_, i) => (i / Math.max(1, chars.length)) * totalMs * 0.68 + Math.random() * totalMs * 0.22);

    const tick = (now: number) => {
      const elapsed = now - start;
      let done = true;
      let next = '';
      for (let i = 0; i < chars.length; i += 1) {
        const ch = chars[i];
        if (ch === ' ' || elapsed >= delays[i]) {
          next += ch;
        } else {
          done = false;
          next += pool[Math.floor(Math.random() * pool.length)];
        }
      }
      setRendered(next);
      if (!done) {
        rafRef.current = requestAnimationFrame(tick);
      }
    };

    rafRef.current = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafRef.current);
  }, [children, duration, intro, scrambleChars]);

  function burst() {
    if (!clickBurst) return;
    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    if (reduce) return;
    cancelAnimationFrame(rafRef.current);
    const chars = Array.from(children);
    const pool = scrambleChars || '.:';
    const start = performance.now();
    const totalMs = Math.max(220, duration * 650);
    const tick = (now: number) => {
      const progress = (now - start) / totalMs;
      if (progress >= 1) {
        setRendered(children);
        return;
      }
      const revealCount = Math.floor(progress * chars.length);
      let next = '';
      for (let i = 0; i < chars.length; i += 1) {
        const ch = chars[i];
        next += ch === ' ' || i < revealCount ? ch : pool[Math.floor(Math.random() * pool.length)];
      }
      setRendered(next);
      rafRef.current = requestAnimationFrame(tick);
    };
    rafRef.current = requestAnimationFrame(tick);
  }

  return (
    <Tag
      ref={rootRef}
      id={id}
      className={`scrambled-heading${className ? ` ${className}` : ''}`}
      data-radius={radius}
      onClick={burst}
    >
      <span className="sr-only">{children}</span>
      <span aria-hidden="true">{rendered}</span>
    </Tag>
  );
}
