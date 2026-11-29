import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Server, Trash2, RefreshCw, Globe2 } from 'lucide-react';

type Props = { strategy: string; log: (message: string, kind?: 'ok' | 'warn') => void };
export default function SettingsPanel({ strategy, log }: Props) {
  const [busy, setBusy] = useState(false);
  const run = async (command: string, args?: Record<string, unknown>) => {
    setBusy(true);
    try { const result = await invoke<unknown>(command, args); log(result == null ? 'Операция завершена.' : `Операция завершена: ${String(result)}`, 'ok'); }
    catch (error) { log(`Ошибка: ${String(error)}`, 'warn'); }
    finally { setBusy(false); }
  };
  return <section className="panel settings-panel"><div className="panel-title"><div><Server size={15}/><h2>Системные настройки</h2></div><span>WINDOWS / ADMIN</span></div><p>Операции службы и сети могут требовать запуска от администратора.</p><div className="settings-grid">
    <button disabled={busy || !strategy} onClick={() => void run('install_service', { strategy })}><Server size={17}/><b>Установить службу</b><small>Профиль: {strategy || 'не выбран'}</small></button>
    <button disabled={busy} onClick={() => { if (window.confirm('Удалить службу zapret?')) void run('delete_service'); }}><Trash2 size={17}/><b>Удалить службу</b><small>Остановить и удалить</small></button>
    <button disabled={busy} onClick={() => void run('clear_discord_cache')}><Trash2 size={17}/><b>Очистить кэш Discord</b><small>Cache, Code Cache, GPUCache</small></button>
    <button disabled={busy} onClick={() => void run('flush_dns')}><RefreshCw size={17}/><b>Сбросить DNS-кэш</b><small>ipconfig /flushdns</small></button>
    <button disabled={busy} onClick={() => void run('update_ipset')}><Globe2 size={17}/><b>Обновить IPSet</b><small>Загрузить список адресов</small></button>
  </div>{busy && <p>Выполняется операция…</p>}</section>;
}
