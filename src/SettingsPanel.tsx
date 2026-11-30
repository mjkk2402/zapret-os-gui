import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { KeyboardEvent } from 'react';
import { Server, Trash2, RefreshCw, Globe2, Download, LoaderCircle, RefreshCcw } from 'lucide-react';

type UpdateState = {
  version: string;
  currentVersion?: string;
  progress?: number;
};
type Profile = { id:string; name:string; description:string; strategy_path:string; game_filter:boolean; extra_args:string[] };
type Props = {
  strategy: string;
  strategies: string[];
  profiles: Profile[];
  onProfilesChange: (profiles: Profile[]) => void;
  log: (message: string, kind?: 'ok' | 'warn') => void;
  update: UpdateState | null;
  checkingUpdate: boolean;
  installingUpdate: boolean;
  updateError: string | null;
  updateMessage: string | null;
  onCheckUpdate: () => void;
  onInstallUpdate: () => void;
  backgroundMotion: boolean;
  onBackgroundMotionChange: (enabled: boolean) => void;
};
export default function SettingsPanel({ strategy, strategies, profiles, onProfilesChange, log, update, checkingUpdate, installingUpdate, updateError, updateMessage, onCheckUpdate, onInstallUpdate, backgroundMotion, onBackgroundMotionChange }: Props) {
  const [busy, setBusy] = useState(false);
  const [watchdog, setWatchdog] = useState(false);
  const [watchdogBusy, setWatchdogBusy] = useState(false);
  const [availableStrategies, setAvailableStrategies] = useState(strategies);
  useEffect(() => { void invoke<string[]>('get_strategies').then(setAvailableStrategies).catch(error => log(`\u0421\u0442\u0440\u0430\u0442\u0435\u0433\u0438\u0438: ${String(error)}`, 'warn')); }, []);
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
  const [selectedProfile, setSelectedProfile] = useState(0);
  const [draft, setDraft] = useState<Profile | null>(null);
  useEffect(() => { if (profiles.length && !draft) { setSelectedProfile(0); setDraft({...profiles[0]}); } }, [profiles, draft]);
  const selectProfile = (index: number) => { setSelectedProfile(index); setDraft({...profiles[index]}); };
  const saveProfile = async () => { if (!draft) return; const next=profiles.map((p,i)=>i===selectedProfile?draft:p); try { await invoke('save_profiles',{profiles:next}); onProfilesChange(next); log(`Профиль ${draft.name} сохранён`,'ok'); } catch(error) { log(`Ошибка профиля: ${String(error)}`,'warn'); } };
  const createProfile = () => { const next:Profile={id:`profile-${Date.now()}`,name:'Новый профиль',description:'Пользовательский профиль',strategy_path:availableStrategies[0] ?? '',game_filter:false,extra_args:[]}; const list=[...profiles,next]; onProfilesChange(list); setSelectedProfile(list.length-1); setDraft(next); };
  const deleteProfile = async () => { if (!draft || profiles.length<=1 || !window.confirm(`Удалить профиль «${draft.name}»?`)) return; const list=profiles.filter((_,i)=>i!==selectedProfile); try { await invoke('save_profiles',{profiles:list}); onProfilesChange(list); setSelectedProfile(0); setDraft({...list[0]}); log('Профиль удалён','ok'); } catch(error) { log(`Ошибка удаления: ${String(error)}`,'warn'); } };
  const hotkeys = [{id:'toggle', label:'Запуск / остановка', value:'Ctrl + Alt + Z'}, {id:'window', label:'Показать / скрыть окно', value:'Ctrl + Alt + D'}, {id:'next', label:'Следующий профиль', value:'Ctrl + Alt + S'}];
  const [keys, setKeys] = useState(() => { try { return JSON.parse(localStorage.getItem('zapret-hotkeys') || '{}') as Record<string,string>; } catch { return {}; } });
  const [recording, setRecording] = useState<string | null>(null);
  const record = (id: string, event: KeyboardEvent<HTMLInputElement>) => { event.preventDefault(); const value=[event.ctrlKey?'Ctrl': '', event.altKey?'Alt':'', event.shiftKey?'Shift':'', event.key.length === 1 ? event.key.toUpperCase() : event.key].filter(Boolean).join(' + '); const next={...keys,[id]:value}; setKeys(next); localStorage.setItem('zapret-hotkeys',JSON.stringify(next)); setRecording(null); };
  return <section className="panel settings-panel"><div className="panel-title"><div><Server size={15}/><h2>Системные настройки</h2></div><span>WINDOWS / ADMIN</span></div><p>Операции службы и сети могут требовать запуска от администратора.</p><div className="filter-row"><div className="filter-copy"><b>Авто-перезапуск при сбое</b><small>Если winws упадёт, приложение попытается поднять его снова.</small></div><button type="button" role="switch" aria-label="Авто-перезапуск при сбое" aria-checked={watchdog} disabled={watchdogBusy} onClick={() => void toggleWatchdog()} className={`switch ${watchdog ? 'on' : ''}`}><span/></button><span className="filter-value">{watchdog ? 'ON' : 'OFF'}</span></div><div className="settings-grid">
    <button disabled={busy || !strategy} onClick={() => void run('install_service', { strategy })}><Server size={17}/><b>Установить службу</b><small>Профиль: {strategy || 'не выбран'}</small></button>
    <button disabled={busy} onClick={() => { if (window.confirm('Удалить службу zapret?')) void run('delete_service'); }}><Trash2 size={17}/><b>Удалить службу</b><small>Остановить и удалить</small></button>
    <button disabled={busy} onClick={() => void run('clear_discord_cache')}><Trash2 size={17}/><b>Очистить кэш Discord</b><small>Cache, Code Cache, GPUCache</small></button>
    <button disabled={busy} onClick={() => void run('flush_dns')}><RefreshCw size={17}/><b>Сбросить DNS-кэш</b><small>ipconfig /flushdns</small></button>
    <button disabled={busy} onClick={() => void run('update_ipset')}><Globe2 size={17}/><b>Обновить IPSet</b><small>Загрузить список адресов</small></button>
  </div>
  <div className="filter-row motion-toggle"><div className="filter-copy"><b>Анимация фона</b><small>Лёгкая HUD-сетка с CSS-анимацией</small></div><button type="button" role="switch" aria-checked={backgroundMotion} onClick={()=>onBackgroundMotionChange(!backgroundMotion)} className={`switch ${backgroundMotion?'on':''}`}><span/></button><span className="filter-value">{backgroundMotion?'ON':'OFF'}</span></div><div className="profiles-editor"><div className="panel-title"><div><Server size={15}/><h2>Профили</h2></div><span>CONFIG / PROFILES</span></div><div className="profiles-layout"><div className="profile-list">{profiles.map((profile,index)=><button key={profile.id} className={index===selectedProfile?'active':''} onClick={()=>selectProfile(index)}><b>{profile.name}</b><small>{profile.strategy_path || 'Стратегия не выбрана'}</small></button>)}<button className="profile-create" onClick={createProfile}>＋ Создать новый</button></div>{draft && <div className="profile-form"><label>NAME<input value={draft.name} onChange={e=>setDraft({...draft,name:e.target.value})}/></label><label>DESCRIPTION<textarea value={draft.description} onChange={e=>setDraft({...draft,description:e.target.value})}/></label><label>STRATEGY<select value={draft.strategy_path} onChange={e=>setDraft({...draft,strategy_path:e.target.value})}>{availableStrategies.map(item=><option key={item} value={item}>{item}</option>)}</select></label><label className="profile-check"><input type="checkbox" checked={draft.game_filter} onChange={e=>setDraft({...draft,game_filter:e.target.checked})}/> GAME FILTER</label><label>EXTRA ARGS<textarea value={draft.extra_args.join('\n')} placeholder="Один аргумент на строку" onChange={e=>setDraft({...draft,extra_args:e.target.value.split('\n').map(x=>x.trim()).filter(Boolean)})}/></label><div className="profile-actions"><button onClick={()=>void saveProfile()}>СОХРАНИТЬ</button><button className="danger" onClick={()=>void deleteProfile()} disabled={profiles.length<=1}>УДАЛИТЬ</button></div></div>}</div></div>
  <div className="hotkeys-card"><div className="panel-title"><div><Server size={15}/><h2>Горячие клавиши</h2></div><span>GLOBAL / HOTKEYS</span></div>{hotkeys.map(item => <div className="hotkey-row" key={item.id}><b>{item.label}</b><input readOnly value={recording === item.id ? 'Нажмите комбинацию…' : keys[item.id] || item.value} onFocus={() => setRecording(item.id)} onKeyDown={e => record(item.id,e)} onBlur={() => setRecording(null)} /></div>)}<small>Конфликты системных комбинаций выводятся в консоль приложения.</small></div>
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
