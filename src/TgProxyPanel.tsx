import { useCallback, useEffect, useRef, useState } from 'react';
import { ExternalLink, Radio, RefreshCw, Server, ShieldCheck, Square, Wifi } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import './TgProxyPanel.css';

export type TgProxyStatus = { running: boolean; host: string; port: number | null; secret: string | null; link: string | null };
// Compatibility with backend builds that still serialize this field as `active`.
type BackendStatus = Omit<TgProxyStatus, 'running'> & { running?: boolean; active?: boolean };

type TgProxyPanelProps = {
  /** Receives backend errors so the parent can append them to the application log. */
  onError?: (message: string) => void;
  /** Port shown before the backend reports a status. */
  initialPort?: number;
};

const DEFAULT_PORT = 1443;

export default function TgProxyPanel({ onError, initialPort = DEFAULT_PORT }: TgProxyPanelProps) {
  const [status, setStatus] = useState<TgProxyStatus>({ running: false, host: '127.0.0.1', port: null, secret: null, link: null });
  const [port, setPort] = useState(String(initialPort));
  const [busy, setBusy] = useState(false);
  const [checking, setChecking] = useState(true);
  const [statusKnown, setStatusKnown] = useState(false);
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  const reportError = useCallback((error: unknown) => {
    onErrorRef.current?.(`Ошибка Telegram MTProto WS-прокси: ${String(error)}`);
  }, []);

  const refreshStatus = useCallback(async () => {
    setChecking(true);
    try {
      const next = await invoke<BackendStatus>('get_tg_proxy_status');
      setStatus({ running: next.running ?? next.active ?? false, host: next.host, port: next.port, secret: next.secret, link: next.link });
      setStatusKnown(true);
      if (next.port !== null) setPort(String(next.port));
    } catch (error) {
      setStatusKnown(false);
      reportError(error);
    } finally {
      setChecking(false);
    }
  }, [reportError]);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  const parsedPort = Number(port);
  const validPort = Number.isInteger(parsedPort) && parsedPort >= 1 && parsedPort <= 65535;

  const run = async (command: 'start_tg_proxy' | 'stop_tg_proxy', args?: Record<string, unknown>) => {
    setBusy(true);
    try {
      await invoke(command, args);
      await refreshStatus();
    } catch (error) {
      reportError(error);
    } finally {
      setBusy(false);
    }
  };

  const openLink = async () => {
    if (!status.running || !status.port || !status.secret) return;
    const link = `tg://proxy?server=127.0.0.1&port=${status.port}&secret=${status.secret}`;
    if (status.link !== link) { reportError('Ссылка прокси не совпадает с параметрами сервера'); return; }
    setBusy(true);
    try {
      await invoke('open_tg_proxy_link');
    } catch (error) {
      reportError(error);
    } finally {
      setBusy(false);
    }
  };

  const activePort = status.port;

  return (
    <section className={`panel tg-proxy-panel ${status.running ? 'is-active' : ''}`} aria-labelledby="tg-proxy-title">
      <div className="panel-title">
        <div><Server size={15} /><h2 id="tg-proxy-title">Telegram Proxy</h2></div>
        <span>NETWORK / TG</span>
      </div>
      <div className="tg-proxy-body">
        <div className="tg-proxy-intro">
          <div className="tg-proxy-icon"><Radio size={20} /></div>
          <div>
            <div className="tg-proxy-state"><i />{checking ? 'ПРОВЕРКА СОСТОЯНИЯ' : !statusKnown ? 'СТАТУС НЕИЗВЕСТЕН' : status.running ? 'ПРОКСИ АКТИВЕН' : 'ПРОКСИ ОТКЛЮЧЕН'}</div>
            <p>MTPROTO WS · локальный прокси для Telegram</p>
          </div>
        </div>
        <div className="tg-proxy-controls">
          <label className="tg-proxy-port">
            <span>ПОРТ</span>
            <input aria-label="Порт Telegram-прокси" inputMode="numeric" type="number" min="1" max="65535" value={port} disabled={status.running || busy} onChange={event => setPort(event.target.value)} />
          </label>
          {!status.running ? (
            <button className="tg-proxy-action start" disabled={busy || checking || !statusKnown || !validPort} onClick={() => void run('start_tg_proxy', { port: parsedPort })}>
              <ShieldCheck size={15} /> Запустить
            </button>
          ) : (
            <button className="tg-proxy-action stop" disabled={busy || checking || !statusKnown} onClick={() => void run('stop_tg_proxy')}>
              <Square size={14} /> Остановить
            </button>
          )}
          <button className="tg-proxy-icon-button" title="Обновить статус" aria-label="Обновить статус" disabled={busy || checking} onClick={() => void refreshStatus()}><RefreshCw size={15} className={checking ? 'is-spinning' : ''} /></button>
          <button className="tg-proxy-link" disabled={busy || checking || !statusKnown || !status.running || !status.secret || !status.link} onClick={() => void openLink()}><ExternalLink size={14} /> Подключить Telegram</button>
        </div>
      </div>
      {status.running && status.secret && <div className="tg-proxy-secret"><span>SECRET</span><code>{status.secret}</code></div>}
      <div className="tg-proxy-foot"><span><i /> {!statusKnown ? 'Статус недоступен' : status.running ? `${status.host}:${activePort ?? '—'}` : 'Ожидание команды'}</span><span><Wifi size={12} /> TELEGRAM</span></div>
    </section>
  );
}
