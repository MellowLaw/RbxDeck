import { useCallback, useEffect, useRef, useState } from 'react';
import type { DesktopSnapshot } from '../types/ipc';
import { accountError, desktop } from './tauri';

export function useDesktop() {
  const [snapshot, setSnapshot] = useState<DesktopSnapshot | null>(null);
  const [error, setError] = useState('');
  const sequence = useRef(0);

  const refresh = useCallback(async () => {
    const request = ++sequence.current;
    try {
      const observed = await desktop.snapshot();
      if (request === sequence.current) {
        setSnapshot(observed);
        setError('');
      }
    } catch (failure) {
      if (request === sequence.current) setError(accountError(failure));
    }
  }, []);

  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      if (!document.hidden) await refresh();
      if (active) timer = setTimeout(() => void poll(), 1500);
    }
    void poll();
    return () => {
      active = false;
      sequence.current += 1;
      clearTimeout(timer);
    };
  }, [refresh]);

  return { snapshot, error, refresh };
}
