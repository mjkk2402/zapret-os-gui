import { useState } from 'react';
import { Check, Circle, X } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';

type DiagResult = { dns_ok: boolean; dns_error: string | null; tcp_ok: boolean; tcp_error: string | null; tls_ok: boolean; tls_error: string | null; verdict: string };

const presets = [
  { name: 'YouTube', host: 'youtube.com', port: '443' },
  { name: 'Discord', host: 'discord.com', port: '443' },
  { name: 'Google', host: 'google.com', port: '443' },
  { name: 'Telegram', host: 'web.telegram.org', port: '443' },
  { name: 'Spotify', host: 'open.spotify.com', port: '443' },
];

export default function DiagnosticsPanel({ onError }: { onError: (s: string) => void }) {
  const [host, setHost] = useState('discord.com');
  const [port, setPort] = useState('443');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<DiagResult | null>(null);
  const [moduleState, setModuleState] = useState<'READY' | 'SCANNING' | 'ERROR'>('READY');
  const run = (targetHost: string, targetPort: string) => {
    setBusy(true); setResult(null); setError(null); setModuleState('SCANNING');
    void invoke<DiagResult>('diagnose_chain', { host: targetHost, port: Number(targetPort) })
      .then(value => { setResult(value); setModuleState('READY'); })
      .catch(e => { const message = `Диагностика: ${String(e)}`; setError(message); setModuleState('ERROR'); onError(message); })
      .finally(() => setBusy(false));
  };
  const rows = result ? [
    { name: 'DNS', ok: result.dns_ok, error: result.dns_error, skipped: false },
    { name: 'TCP', ok: result.tcp_ok, error: result.tcp_error, skipped: !result.dns_ok },
    { name: 'TLS/HTTP', ok: result.tls_ok, error: result.tls_error, skipped: !result.dns_ok || !result.tcp_ok },
  ] : [];
  const statusLabel = (row: typeof rows[number]) => row.skipped ? 'ОЖИДАНИЕ' : row.ok ? 'УСПЕШНО' : 'ОШИБКА';
  return <section className="panel diagnostics-panel">
    <div className="diagnostic-topbar"><span>DIAGNOSTIC MODULE // CHAIN CHECK</span><b className={`diag-state diag-${moduleState.toLowerCase()}`}><i />{moduleState}</b></div>
    <div className="diagnostic-body">
      <div className="panel-title diagnostic-title"><div><h2>ДИАГНОСТИКА ЦЕПОЧКИ</h2></div><span>DNS → TCP → TLS/HTTP</span></div>
      <p className="diagnostic-intro">Проверка доступности узла по последовательным сетевым этапам.</p>
      <div className="diagnostic-presets" role="group" aria-label="Быстрый выбор сервиса">
        {presets.map(preset => <button key={preset.name} type="button" className="diagnostic-preset" aria-pressed={host === preset.host && port === preset.port} disabled={busy} onClick={() => { setHost(preset.host); setPort(preset.port); run(preset.host, preset.port); }}>{preset.name}</button>)}
      </div>
      <div className="diagnostic-form"><label>HOST<input aria-label="Узел" value={host} onChange={e => setHost(e.target.value)} placeholder="host.example" /></label><label>PORT<input aria-label="Порт" value={port} onChange={e => setPort(e.target.value)} inputMode="numeric" /></label><button className="scan-button" onClick={() => run(host, port)} disabled={busy}>{busy ? 'ПРОВЕРКА…' : 'ПРОВЕРИТЬ'}</button></div>
      {error && <p className="diagnostic-error" role="alert">{error}</p>}
      {result && <><div className="diagnostic-result">{rows.map(row => <div className={`diagnostic-row ${row.skipped ? 'pending' : row.ok ? 'success' : 'failure'}`} key={row.name}><span className="diagnostic-icon">{row.skipped ? <Circle size={13}/> : row.ok ? <Check size={14}/> : <X size={14}/>}</span><b>{row.name}</b><strong>{statusLabel(row)}</strong><small>{row.skipped ? row.error ?? 'Этап ожидает предыдущую проверку' : row.error ?? (row.ok ? 'Соединение подтверждено' : 'Соединение отклонено')}</small></div>)}</div><div className={`diagnostic-verdict ${result.tls_ok ? 'success' : 'failure'}`}><span>VERDICT //</span><b>{result.verdict}</b></div></>}
    </div>
  </section>;
}
