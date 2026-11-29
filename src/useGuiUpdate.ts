import { useCallback, useEffect, useRef, useState } from 'react';
import { check, type Update } from '@tauri-apps/plugin-updater';
import { relaunch } from '@tauri-apps/plugin-process';

export type GuiUpdate = { version: string; currentVersion?: string; progress?: number };

export function useGuiUpdate() {
  const [update, setUpdate] = useState<GuiUpdate | null>(null);
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [notice, setNotice] = useState(false);
  const candidate = useRef<Update | null>(null);
  const lock = useRef(false);

  const checkUpdate = useCallback(async (silent = false) => {
    if (lock.current) return;
    lock.current = true;
    setChecking(true);
    setError(null);
    setMessage(null);
    try {
      const result = await check();
      candidate.current = result;
      setUpdate(result ? { version: result.version, currentVersion: result.currentVersion } : null);
      setNotice(!!result);
      if (!result && !silent) setMessage('Установлена последняя версия приложения.');
    } catch (cause) {
      if (!silent) setError(`Не удалось проверить обновления: ${String(cause)}`);
    } finally {
      setChecking(false);
      lock.current = false;
    }
  }, []);

  useEffect(() => { void checkUpdate(true); }, [checkUpdate]);

  const installUpdate = async () => {
    const result = candidate.current;
    if (!result || lock.current) return;
    lock.current = true;
    setInstalling(true);
    setError(null);
    let total: number | undefined;
    let downloaded = 0;
    try {
      await result.downloadAndInstall(event => {
        if (event.event === 'Started') { total = event.data.contentLength; downloaded = 0; }
        if (event.event === 'Progress') downloaded += event.data.chunkLength;
        if (event.event === 'Finished') setUpdate(prev => prev && { ...prev, progress: 100 });
        else if (total) {
          const progress = Math.min(99, Math.round(downloaded / total * 100));
          setUpdate(prev => prev && { ...prev, progress });
        }
      });
      setMessage('Обновление установлено. Перезапуск приложения…');
      await relaunch();
    } catch (cause) {
      setError(`Не удалось установить обновление или перезапустить приложение: ${String(cause)}`);
    } finally {
      setInstalling(false);
      lock.current = false;
    }
  };
  return { update, checking, installing, error, message, notice, setNotice, checkUpdate, installUpdate };
}
