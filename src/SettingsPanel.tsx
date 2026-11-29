import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Server, Trash2, RefreshCw, Globe2, Download, LoaderCircle, RefreshCcw } from 'lucide-react';

type UpdateState = {
  version: string;
  currentVersion?: string;
  progress?: number;
};
type Props = {
  strategy: string;
  log: (message: string, kind?: 'ok' | 'warn') => void;
  update: UpdateState | null;
  checkingUpdate: boolean;
  installingUpdate: boolean;
  updateError: string | null;
  updateMessage: string | null;
  onCheckUpdate: () => void;
  onInstallUpdate: () => void;
};
export default function SettingsPanel({ strategy, log, update, checkingUpdate, installingUpdate, updateError, updateMessage, onCheckUpdate, onInstallUpdate }: Props) {
  const [busy, setBusy] = useState(false);
  const [watchdog, setWatchdog] = useState(false);
  const [watchdogBusy, setWatchdogBusy] = useState(false);
  useEffect(() => { void invoke<boolean>('get_watchdog_enabled').then(setWatchdog).catch(error => log(`Watchdog: ${String(error)}`, 'warn')); }, []);
  const toggleWatchdog = async () => {
    setWatchdogBusy(true);
    try { setWatchdog(await invoke<boolean>('set_watchdog_enabled', { enabled: !watchdog })); }
    catch (error) { log(`Watchdog: ${String(error)}`, 'warn'); }
    finally { setWatchdogBusy(false); }
  };
  const run = async (command: string, args?: Record<string, unknown>) => {
    setBusy(true);
    try { const result = await invoke<unknown>(command, args); log(result == null ? 'Операция завершена.' : `Операция завершена: ${String(result)}`, 'ok'); }
    catch (error) { log(`Ошибка: ${String(error)}`, 'warn'); }
    finally { setBusy(false); }
  };
  return <section className="panel settings-panel"><div className="panel-title"><div><Server size={15}/><h2>Системные настройки</h2></div><span>WINDOWS / ADMIN</span></div><p>Операции службы и сети могут требовать запуска от администратора.</p><div className="filter-row"><div className="filter-copy"><b>Авто-перезапуск при сбое</b><small>Если winws упадёт, приложение попытается поднять его снова.</small></div><button type="button" role="switch" aria-label="Авто-перезапуск при сбое" aria-checked={watchdog} disabled={watchdogBusy} onClick={() => void toggleWatchdog()} className={`switch ${watchdog ? 'on' : ''}`}><span/></button><span className="filter-value">{watchdog ? 'ON' : 'OFF'}</span></div><div className="settings-grid">
    <button disabled={busy || !strategy} onClick={() => void run('install_service', { strategy })}><Server size={17}/><b>Установить службу</b><small>Профиль: {strategy || 'не выбран'}</small></button>
    <button disabled={busy} onClick={() => { if (window.confirm('Удалить службу zapret?')) void run('delete_service'); }}><Trash2 size={17}/><b>Удалить службу</b><small>Остановить и удалить</small></button>
    <button disabled={busy} onClick={() => void run('clear_discord_cache')}><Trash2 size={17}/><b>Очистить кэш Discord</b><small>Cache, Code Cache, GPUCache</small></button>
    <button disabled={busy} onClick={() => void run('flush_dns')}><RefreshCw size={17}/><b>Сбросить DNS-кэш</b><small>ipconfig /flushdns</small></button>
    <button disabled={busy} onClick={() => void run('update_ipset')}><Globe2 size={17}/><b>Обновить IPSet</b><small>Загрузить список адресов</small></button>
  </div>
  <div className={`update-card ${update ? 'update-ready' : ''}`}>
    <div className="update-card-icon">{installingUpdate ? <LoaderCircle className="spin" size={18}/> : <Download size={18}/>}</div>
    <div className="update-card-copy">
      <b>{update ? `Доступна версия ${update.version}` : 'Обновления приложения'}</b>
      <small>{update ? `Текущая версия: ${update.currentVersion ?? 'установлена'}` : 'Проверка новой версии GUI через GitHub Releases'}</small>
      {installingUpdate && <div className="update-progress">{update?.progress !== undefined && <i style={{ width: `${update.progress}%` }}/>}<span>{update?.progress !== undefined ? `${update.progress}% · ` : ''}загрузка и установка</span></div>}
      {updateMessage && <span className="update-message" role="status">{updateMessage}</span>}
      {updateError && <span className="update-error" role="alert">{updateError}</span>}
    </div>
    <button className="update-action" disabled={checkingUpdate || installingUpdate} onClick={update ? onInstallUpdate : onCheckUpdate}>
      {checkingUpdate ? <><LoaderCircle className="spin" size={14}/> Проверка…</> : installingUpdate ? 'Установка…' : update ? <><RefreshCcw size={14}/> Скачать и перезапустить</> : <><RefreshCw size={14}/> Проверить обновления GUI</>}
    </button>
  </div>
  {busy && <p>Выполняется операция…</p>}</section>;
}
