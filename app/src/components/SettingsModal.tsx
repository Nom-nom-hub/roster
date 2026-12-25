import { useEffect, useState, type FormEvent } from 'react';
import type { CompanyState, ServiceStatus, TestResult } from '../types';
import { api } from '../lib/api';
import { formatMoney } from '../lib/format';
import { plainError } from '../lib/errors';
import { STARTERS } from '../lib/starters';
import { useCountUp } from '../hooks';
import { Icon } from './BotFace';
import { Modal } from './Modal';

export function SettingsModal({
  state,
  onState,
  onClose,
  notify,
}: {
  state: CompanyState;
  onState: (state: CompanyState) => void;
  onClose: () => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
}) {
  const s = state.settings;
  const [ownerName, setOwnerName] = useState(state.company.ownerName ?? '');
  const [baseUrl, setBaseUrl] = useState(s.baseUrl);
  const [model, setModel] = useState(s.model);
  const [apiKey, setApiKey] = useState(s.apiKey);
  const [showKey, setShowKey] = useState(false);
  const [cap, setCap] = useState(String(s.spendCapUsd));
  const [priceIn, setPriceIn] = useState(String(s.priceInPerMtok));
  const [priceOut, setPriceOut] = useState(String(s.priceOutPerMtok));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [test, setTest] = useState<TestResult | null>(null);
  const [siteInput, setSiteInput] = useState('');
  const [siteError, setSiteError] = useState<string | null>(null);
  const [siteBusy, setSiteBusy] = useState(false);
  const [freshConfirm, setFreshConfirm] = useState('');
  const [freshBusy, setFreshBusy] = useState(false);
  const [freshError, setFreshError] = useState<string | null>(null);
  const [freshBackup, setFreshBackup] = useState<string | null>(null);
  const [starterBusy, setStarterBusy] = useState<string | null>(null);
  const [starterLine, setStarterLine] = useState<string | null>(null);
  const [starterError, setStarterError] = useState<string | null>(null);
  const [svc, setSvc] = useState<ServiceStatus | null>(null);
  const [svcBusy, setSvcBusy] = useState<string | null>(null);
  const [svcError, setSvcError] = useState<string | null>(null);
  const [backupBusy, setBackupBusy] = useState(false);
  const [backupMessage, setBackupMessage] = useState<string | null>(null);
  const [backupChanged, setBackupChanged] = useState(false);
  const [backupError, setBackupError] = useState<string | null>(null);
  const [restoreFile, setRestoreFile] = useState<string | null>(null);
  const [restoreBusy, setRestoreBusy] = useState(false);
  const [restoreMessage, setRestoreMessage] = useState<string | null>(null);
  const [restoreError, setRestoreError] = useState<string | null>(null);

  const refreshSvc = async () => {
    try {
      setSvc(await api.serviceStatus!());
      setSvcError(null);
    } catch (err) {
      setSvcError(plainError(err));
    }
  };

  useEffect(() => {
    void refreshSvc();
  }, []);

  const runSvc = async (kind: 'start' | 'stop' | 'restart' | 'autostart', work: () => Promise<ServiceStatus>) => {
    if (svcBusy) return;
    setSvcBusy(kind);
    setSvcError(null);
    try {
      const next = await work();
      setSvc(next);
      if (kind === 'stop') {
        window.sessionStorage.setItem('roster-service-manual-stop', '1');
        notify('info', 'The local service stopped. Work resumes when you press Start.');
      } else {
        if (kind !== 'autostart') window.sessionStorage.removeItem('roster-service-manual-stop');
        notify('ok', kind === 'restart' ? 'The local service restarted.' : kind === 'start' ? 'The local service started.' : 'Sign-in start updated.');
      }
    } catch (err) {
      setSvcError(plainError(err));
    } finally {
      setSvcBusy(null);
    }
  };

  const backupDefaultName = () => {
    const now = new Date();
    const month = String(now.getMonth() + 1).padStart(2, '0');
    const day = String(now.getDate()).padStart(2, '0');
    return `roster-backup-${now.getFullYear()}-${month}-${day}.zip`;
  };

  const saveBackup = async () => {
    if (backupBusy || restoreBusy) return;
    setBackupBusy(true);
    setBackupError(null);
    setBackupMessage(null);
    setBackupChanged(false);
    try {
      const destination = await api.chooseBackupDestination(backupDefaultName());
      if (!destination) return;
      const result = await api.saveBackup(destination);
      setBackupMessage(result.message);
      setBackupChanged(result.changedDuringCopy);
      notify(result.changedDuringCopy ? 'info' : 'ok', result.message);
    } catch (err) {
      setBackupError(plainError(err));
    } finally {
      setBackupBusy(false);
    }
  };

  const pickRestore = async () => {
    if (restoreBusy || backupBusy) return;
    setRestoreError(null);
    setRestoreMessage(null);
    try {
      const picked = await api.chooseBackupFile();
      if (picked) setRestoreFile(picked);
    } catch (err) {
      setRestoreError(plainError(err));
    }
  };

  const confirmRestore = async () => {
    if (!restoreFile || restoreBusy) return;
    setRestoreBusy(true);
    setRestoreError(null);
    try {
      const result = await api.restoreBackup(restoreFile);
      onState(result.state);
      setRestoreFile(null);
      setRestoreMessage(result.message);
      setBackupMessage(null);
      notify('ok', result.message);
      await refreshSvc();
    } catch (err) {
      setRestoreError(plainError(err));
    } finally {
      setRestoreBusy(false);
    }
  };

  const runningJobs = state.jobs.filter((job) => !job.archived && job.status === 'doing').length;
  const serviceLine = svc
    ? svc.running
      ? `The local service is running on port ${svc.port}.`
      : `The local service is not running. ${plainError(svc.message, '')}`.trim()
    : 'Checking the local service…';
  const modelLine = `Model: ${s.model.trim() || 'no model chosen yet'}${s.baseUrl.trim() ? ` at ${s.baseUrl.trim()}` : ''}.`;
  const computerLines = [
    serviceLine,
    `Company folder: ${state.company.folder}`,
    modelLine,
    `Hands: ${state.hands.length}`,
    `Jobs running: ${runningJobs}`,
    ...(svc?.lastError ? [`Last error: ${plainError(svc.lastError)}`] : []),
  ];

  const copyDetails = async () => {
    const text = computerLines.join('\n');
    try {
      await navigator.clipboard.writeText(text);
      notify('ok', 'Details copied.');
    } catch {
      try {
        const area = document.createElement('textarea');
        area.value = text;
        document.body.appendChild(area);
        area.select();
        document.execCommand('copy');
        area.remove();
        notify('ok', 'Details copied.');
      } catch {
        setSvcError('Could not copy the details. Select the text and copy it.');
      }
    }
  };

  const openCompanyFolder = async () => {
    try {
      const folder = await api.openDataFolder();
      notify('info', folder ? `Company folder: ${folder}` : 'Opened the company folder.');
    } catch (err) {
      notify('error', plainError(err));
    }
  };

  const applyStarter = async (starterId: string) => {
    if (starterBusy) return;
    setStarterBusy(starterId);
    setStarterLine(null);
    setStarterError(null);
    try {
      const result = await api.applyStarter(starterId);
      onState(result.state);
      setStarterLine(result.message);
      notify('ok', result.message);
    } catch (err) {
      setStarterError(plainError(err, 'Could not add the starter company. Try again.'));
    } finally {
      setStarterBusy(null);
    }
  };

  const startFresh = async () => {
    if (freshBusy) return;
    if (freshConfirm.trim().toLowerCase() !== 'start fresh') {
      setFreshError('Type start fresh to confirm.');
      return;
    }
    setFreshBusy(true);
    setFreshError(null);
    try {
      const result = await api.startFresh(freshConfirm);
      onState(result.state);
      setFreshBackup(result.backupPath);
      setFreshConfirm('');
      notify('ok', `Started fresh. Backup saved at ${result.backupPath}`);
    } catch (err) {
      setFreshError(plainError(err));
    } finally {
      setFreshBusy(false);
    }
  };

  const addSite = async () => {
    if (siteBusy) return;
    if (!siteInput.trim()) {
      setSiteError('Type a site first, for example example.com.');
      return;
    }
    setSiteBusy(true);
    setSiteError(null);
    try {
      const next = await api.allowSite(siteInput);
      onState(next);
      setSiteInput('');
      notify('ok', 'Site allowed for playbook steps');
    } catch (err) {
      setSiteError(plainError(err));
    } finally {
      setSiteBusy(false);
    }
  };

  const removeSite = async (host: string) => {
    if (siteBusy) return;
    setSiteBusy(true);
    setSiteError(null);
    try {
      const next = await api.removeAllowedSite(host);
      onState(next);
      notify('info', `${host} removed from the allowed sites`);
    } catch (err) {
      setSiteError(plainError(err));
    } finally {
      setSiteBusy(false);
    }
  };

  const spent = useCountUp(s.spentUsd);
  const capValue = Number(cap) || 0;
  const pct = capValue > 0 ? Math.min(100, (s.spentUsd / capValue) * 100) : 0;
  const over = s.spentUsd >= s.spendCapUsd;

  useEffect(() => {
    setTest(null);
  }, [baseUrl, model, apiKey]);

  const input = () => ({
    baseUrl: baseUrl.trim(),
    model: model.trim(),
    apiKey: apiKey.trim(),
    spendCapUsd: Number(cap),
    priceInPerMtok: Number(priceIn),
    priceOutPerMtok: Number(priceOut),
    ownerName: ownerName.trim(),
  });

  const local = /localhost|127\.0\.0\.1|0\.0\.0\.0/.test(baseUrl);

  const runTest = async () => {
    if (testing) return;
    setTesting(true);
    setTest(null);
    try {
      const result = await api.testProvider(input());
      setTest(result);
    } catch (err) {
      setTest({ ok: false, message: plainError(err, 'The connection test failed. Check the base URL and model, then try again.'), reply: '', model: model.trim(), latencyMs: 0 });
    } finally {
      setTesting(false);
    }
  };

  const validate = (): string | null => {
    const url = baseUrl.trim();
    if (!url) return 'Enter the model provider base URL.';
    if (!/^https?:\/\//i.test(url)) return 'The base URL must start with http:// or https://.';
    if (!model.trim()) return 'Enter a model name.';
    const capNum = Number(cap);
    if (cap.trim() === '' || !Number.isFinite(capNum) || capNum <= 0) return 'The spend cap must be more than $0.';
    const inNum = Number(priceIn);
    if (priceIn.trim() === '' || !Number.isFinite(inNum) || inNum < 0) return 'The input price cannot be negative.';
    const outNum = Number(priceOut);
    if (priceOut.trim() === '' || !Number.isFinite(outNum) || outNum < 0) return 'The output price cannot be negative.';
    if (ownerName.trim().length > 60) return 'Keep your name to 60 characters or fewer.';
    return null;
  };

  const save = async (event?: FormEvent) => {
    event?.preventDefault();
    if (busy) return;
    const problem = validate();
    if (problem) {
      setError(problem);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const next = await api.saveSettings(input());
      onState(next);
      notify('ok', 'Settings saved');
      onClose();
    } catch (err) {
      setError(plainError(err));
      setBusy(false);
    }
  };

  return (
    <Modal
      title="Settings"
      subtitle="Your local service, your model, your spend cap. Everything is stored on this machine in your company folder."
      onClose={onClose}
      wide
    >
      <form className="settings" onSubmit={save}>
        <div className="settings__service">
          <div className="settings__allow-head">
            <strong>Local service</strong>
            <button type="button" className="btn btn--ghost btn--small" disabled={svcBusy !== null} onClick={() => void refreshSvc()}>
              <Icon name="refresh" size={12} /> Refresh
            </button>
          </div>
          <p className="settings__service-line" role="status">
            <i className={`service-dot ${svc?.running ? 'is-on' : ''}`} aria-hidden="true" />
            {svc ? (svc.running ? `Local service: running, port ${svc.port}` : 'Local service: not running') : 'Local service: checking…'}
            {svc?.running && svc.state ? ` · ${svc.state}` : ''}
            {svc?.running && svc.version ? ` · v${svc.version}` : ''}
          </p>
          <div className="settings__service-actions">
            <button type="button" className="btn btn--light btn--small" disabled={svcBusy !== null || svc?.running !== false} onClick={() => void runSvc('start', () => api.startService!())}>
              {svcBusy === 'start' ? 'Starting…' : 'Start'}
            </button>
            <button type="button" className="btn btn--light btn--small" disabled={svcBusy !== null || !svc?.running} onClick={() => void runSvc('stop', () => api.stopService!())}>
              {svcBusy === 'stop' ? 'Stopping…' : 'Stop'}
            </button>
            <button type="button" className="btn btn--light btn--small" disabled={svcBusy !== null} onClick={() => void runSvc('restart', () => api.restartService!())}>
              {svcBusy === 'restart' ? 'Restarting…' : 'Restart'}
            </button>
          </div>
          {svc?.platform === 'windows' ? (
            <div className="settings__autostart">
              <button
                type="button"
                role="switch"
                aria-checked={Boolean(svc?.autostart)}
                className={`machine-switch ${svc?.autostart ? 'is-on' : ''}`}
                disabled={svcBusy !== null}
                onClick={() => void runSvc('autostart', () => api.setServiceAutostart!(!svc?.autostart))}
              >
                <span className="machine-switch__dot" />
                <span>{svc?.autostart ? 'On' : 'Off'}</span>
              </button>
              <span>Start Roster service when I sign in</span>
            </div>
          ) : null}
          {svc?.ollamaReachable === false && svc.ollamaMessage ? (
            <p className="field__help">{svc.ollamaMessage}</p>
          ) : null}
          {svcError ? (
            <p className="form-note form-note--error" role="alert"><Icon name="alert" size={14} /> {svcError}</p>
          ) : null}
        </div>

        <div className="settings__computer">
          <div className="settings__allow-head">
            <strong>This computer</strong>
          </div>
          <div className="computer-lines" role="status">
            <p>{serviceLine}</p>
            <p>Company folder: <code>{state.company.folder}</code></p>
            <p>{modelLine}</p>
            <p>Hands: {state.hands.length}</p>
            <p>Jobs running: {runningJobs}</p>
            {svc?.lastError ? <p>Last error: {plainError(svc.lastError)}</p> : null}
          </div>
          <div className="settings__service-actions">
            <button type="button" className="btn btn--light btn--small" onClick={() => void copyDetails()}>
              Copy details
            </button>
            <button type="button" className="btn btn--light btn--small" onClick={() => void openCompanyFolder()}>
              <Icon name="folder" size={12} /> Open company folder
            </button>
          </div>
        </div>

        <div className="settings__backup">
          <div className="settings__allow-head">
            <strong>Backup</strong>
            <span className="mini-pill">Whole company</span>
          </div>
          <p className="field__help">
            Saves one zip with the database, every hand&apos;s folder and files, and all records. Safe to run while hands are working; if the company changes during the copy, Roster tells you.
          </p>
          <div className="settings__service-actions">
            <button type="button" className="btn btn--light btn--small" disabled={backupBusy || restoreBusy} onClick={() => void saveBackup()}>
              {backupBusy ? 'Saving…' : 'Save a backup'}
            </button>
          </div>
          {backupError ? (
            <p className="form-note form-note--error" role="alert"><Icon name="alert" size={14} /> {backupError}</p>
          ) : null}
          {backupMessage ? (
            <p className={`form-note ${backupChanged ? 'form-note--error' : 'fresh-backup'}`} role="status">
              <Icon name={backupChanged ? 'alert' : 'check'} size={14} /> {backupMessage}
            </p>
          ) : null}

          <div className="settings__allow-head settings__backup-restore-head">
            <strong>Restore</strong>
          </div>
          <p className="field__help">
            Pick a backup zip, confirm the file name, then Roster replaces the company and reloads it. Your current company is saved as a safety copy next to the company folder first. Your model key stays as it is.
          </p>
          <div className="settings__service-actions">
            <button type="button" className="btn btn--light btn--small" disabled={backupBusy || restoreBusy || Boolean(restoreFile)} onClick={() => void pickRestore()}>
              <Icon name="folder" size={12} /> {restoreBusy ? 'Restoring…' : 'Pick a backup zip'}
            </button>
          </div>
          {restoreFile ? (
            <div className="settings__restore-confirm">
              <p role="status">
                Restore from <strong>{restoreFile.split(/[\\/]/).pop()}</strong>? This replaces the company with the backup. The current company is saved as a safety copy first.
              </p>
              <div className="settings__service-actions">
                <button type="button" className="btn btn--ghost btn--small machine-confirm__danger" disabled={restoreBusy} onClick={() => void confirmRestore()}>
                  <Icon name="refresh" size={12} /> {restoreBusy ? 'Restoring…' : 'Restore company'}
                </button>
                <button
                  type="button"
                  className="btn btn--light btn--small"
                  disabled={restoreBusy}
                  onClick={() => {
                    setRestoreFile(null);
                    setRestoreError(null);
                  }}
                >
                  Cancel
                </button>
              </div>
            </div>
          ) : null}
          {restoreError ? (
            <p className="form-note form-note--error" role="alert"><Icon name="alert" size={14} /> {restoreError}</p>
          ) : null}
          {restoreMessage ? (
            <p className="form-note fresh-backup" role="status">
              <Icon name="check" size={14} /> {restoreMessage}
            </p>
          ) : null}
        </div>

        <div className="settings__spend">
          <div className="settings__spend-top">
            <div>
              <span className="field__label">Spent so far</span>
              <strong className="settings__spend-total">{formatMoney(spent)}</strong>
            </div>
            <span className={`mini-pill ${over ? 'mini-pill--red' : pct > 80 ? 'mini-pill--orange' : 'mini-pill--green'}`}>
              {over ? 'Cap reached' : `of ${formatMoney(s.spendCapUsd)} cap`}
            </span>
          </div>
          <div className="spend-bar" role="progressbar" aria-valuemin={0} aria-valuemax={s.spendCapUsd} aria-valuenow={Math.min(s.spentUsd, s.spendCapUsd)} aria-label="Spend against the cap">
            <i className={over ? 'is-over' : ''} style={{ width: `${pct}%` }} />
          </div>
          <p className="field__help">
            Roster adds each call’s token use at the prices below and stops the team when the cap is reached. Set the prices to match your provider; a local model can use 0.
          </p>
        </div>

        <div className="settings__grid">
          <label className="field">
            <span className="field__label">Your name</span>
            <input
              className="field__input"
              value={ownerName}
              onChange={(e) => setOwnerName(e.target.value)}
              placeholder="For example: Alex Rivera"
              maxLength={60}
              autoComplete="off"
            />
            <span className="field__help">Used once in the hand prompt as “The owner is &lt;name&gt;.” Leave it blank and the hands say “the owner”. The company name stays as it is.</span>
          </label>

          <label className="field">
            <span className="field__label">Provider base URL</span>
            <input
              className="field__input field__input--mono"
              value={baseUrl}
              onChange={(e) => setBaseUrl(e.target.value)}
              placeholder="http://127.0.0.1:11434/v1"
              spellCheck={false}
              autoComplete="off"
            />
            <span className="field__help">
              Any OpenAI-compatible endpoint: OpenAI, OpenRouter, Together, Groq, or a local model such as <code>http://localhost:11434/v1</code> (Ollama) or llama.cpp.
            </span>
          </label>

          <label className="field">
            <span className="field__label">Model</span>
            <input
              className="field__input field__input--mono"
              value={model}
              onChange={(e) => setModel(e.target.value)}
              placeholder="e.g. llama3.2 (pick one from Ollama)"
              spellCheck={false}
              autoComplete="off"
            />
            <span className="field__help">Hands can override this on their own record when you hire them.</span>
          </label>

          <label className="field settings__key">
            <span className="field__label">API key {local ? '(not needed for a local endpoint)' : ''}</span>
            <div className="key-row">
              <input
                className="field__input field__input--mono"
                type={showKey ? 'text' : 'password'}
                value={apiKey}
                onChange={(e) => setApiKey(e.target.value)}
                placeholder={local ? 'Leave empty for a local model' : 'sk-…'}
                spellCheck={false}
                autoComplete="off"
              />
              <button
                type="button"
                className="btn btn--light btn--small key-row__btn"
                onClick={() => setShowKey((v) => !v)}
                aria-label={showKey ? 'Hide API key' : 'Show API key'}
              >
                <Icon name="eye" size={14} /> {showKey ? 'Hide' : 'Show'}
              </button>
            </div>
            <span className="field__help">The key stays in roster.db inside your company folder. It is sent only to the base URL above.</span>
          </label>
        </div>

        <div className="settings__grid settings__grid--three">
          <label className="field">
            <span className="field__label">Spend cap (USD)</span>
            <input className="field__input" inputMode="decimal" value={cap} onChange={(e) => setCap(e.target.value)} placeholder="5.00" />
          </label>
          <label className="field">
            <span className="field__label">Input $ / 1M tokens</span>
            <input className="field__input" inputMode="decimal" value={priceIn} onChange={(e) => setPriceIn(e.target.value)} placeholder="0.15" />
          </label>
          <label className="field">
            <span className="field__label">Output $ / 1M tokens</span>
            <input className="field__input" inputMode="decimal" value={priceOut} onChange={(e) => setPriceOut(e.target.value)} placeholder="0.60" />
          </label>
        </div>

        <div className="settings__allow">
          <div className="settings__allow-head">
            <strong>Allowed sites for playbooks</strong>
            <span className="mini-pill">{(state.allowedSites ?? []).length} {(state.allowedSites ?? []).length === 1 ? 'site' : 'sites'}</span>
          </div>
          <p className="field__help">
            The list ships off. A playbook step that points at a site not listed here refuses to run and asks you to allow it.
          </p>
          {(state.allowedSites ?? []).length === 0 ? (
            <p className="side-empty">No sites allowed yet. Every browser step will be refused until you add its site.</p>
          ) : (
            <ul className="allow-list">
              {(state.allowedSites ?? []).map((site) => (
                <li key={site.host} className="allow-row">
                  <span><Icon name="shield" size={12} /> {site.host}</span>
                  <button type="button" className="btn btn--ghost btn--small" disabled={siteBusy} onClick={() => void removeSite(site.host)} aria-label={`Remove ${site.host}`}>
                    <Icon name="trash" size={12} /> Remove
                  </button>
                </li>
              ))}
            </ul>
          )}
          <div className="allow-add">
            <input
              className="field__input"
              value={siteInput}
              onChange={(e) => { setSiteInput(e.target.value); setSiteError(null); }}
              onKeyDown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  void addSite();
                }
              }}
              placeholder="example.com"
              aria-label="Add an allowed site"
              spellCheck={false}
              autoComplete="off"
            />
            <button type="button" className="btn btn--light btn--small" disabled={siteBusy || !siteInput.trim()} onClick={() => void addSite()}>
              {siteBusy ? '…' : 'Allow site'}
            </button>
          </div>
          {siteError ? (
            <p className="form-note form-note--error" role="alert"><Icon name="alert" size={14} /> {siteError}</p>
          ) : null}
        </div>

        <div className="settings__starter">
          <div className="settings__allow-head">
            <strong>Start from a starter company</strong>
            <span className="mini-pill">Adds, never deletes</span>
          </div>
          <p className="field__help">
            Adds the starter&apos;s hands, channels and open jobs to this company. Your current hands, jobs, chats and records stay. If a hand name is already on the team, the new hand gets a number and the line below says so.
          </p>
          <div className="settings__starter-grid">
            {STARTERS.map((starter) => (
              <button
                key={starter.id}
                type="button"
                className="settings__starter-card"
                disabled={starterBusy !== null}
                onClick={() => void applyStarter(starter.id)}
              >
                <strong>{starterBusy === starter.id ? `Adding ${starter.name}…` : `Add ${starter.name}`}</strong>
                <span>{starter.line}</span>
                <small>{starter.hands.length} hands · {starter.channels.length} channels · {starter.jobs.length} jobs</small>
              </button>
            ))}
          </div>
          {starterLine ? (
            <p className="form-note fresh-backup" role="status">
              <Icon name="check" size={14} /> {starterLine}
            </p>
          ) : null}
          {starterError ? (
            <p className="form-note form-note--error" role="alert">
              <Icon name="alert" size={14} /> {starterError}
            </p>
          ) : null}
        </div>

        <div className="settings__fresh">
          <div className="settings__allow-head">
            <strong>Start fresh</strong>
            <span className="mini-pill">Keeps your model settings</span>
          </div>
          <p className="field__help">
            Clears hands, jobs, chats, messages, records, machines and runs, approvals, audit history and incidents. Keeps the company name and your base URL, model, key, spend cap and prices exactly as they are. A backup zip with the database and every hand folder is written next to the database backup in the company folder, verified, and nothing is cleared unless that backup exists.
          </p>
          <div className="allow-add">
            <input
              className="field__input"
              value={freshConfirm}
              onChange={(e) => { setFreshConfirm(e.target.value); setFreshError(null); }}
              placeholder="Type start fresh"
              aria-label="Type start fresh to confirm"
              spellCheck={false}
              autoComplete="off"
              disabled={freshBusy}
            />
            <button
              type="button"
              className="btn btn--ghost btn--small machine-confirm__danger"
              disabled={freshBusy || freshConfirm.trim().toLowerCase() !== 'start fresh'}
              onClick={() => void startFresh()}
            >
              <Icon name="trash" size={12} /> {freshBusy ? 'Starting fresh…' : 'Start fresh'}
            </button>
          </div>
          {freshError ? (
            <p className="form-note form-note--error" role="alert"><Icon name="alert" size={14} /> {freshError}</p>
          ) : null}
          {freshBackup ? (
            <p className="form-note fresh-backup" role="status">
              <Icon name="check" size={14} /> Started fresh. Backup saved at <code>{freshBackup}</code>
            </p>
          ) : null}
        </div>

        {test ? (
          <p className={`test-result ${test.ok ? 'test-result--ok' : 'test-result--fail'}`} role="status">
            <Icon name={test.ok ? 'check' : 'alert'} size={15} strokeWidth={2.2} />
            <span>
              {test.message}
              {test.ok && test.reply ? <> Reply: “{test.reply}”</> : null}
            </span>
          </p>
        ) : null}
        {error ? (
          <div className="settings__error">
            <p className="form-note form-note--error" role="alert">
              <Icon name="alert" size={14} /> {error}
            </p>
            <button type="button" className="btn btn--light btn--small" onClick={() => void save()} disabled={busy}>
              Retry
            </button>
          </div>
        ) : null}

        <div className="modal__actions modal__actions--split">
          <button type="button" className="btn btn--light" onClick={() => void runTest()} disabled={testing || busy}>
            {testing ? 'Testing…' : 'Test connection'}
          </button>
          <div className="modal__actions-right">
            <button type="button" className="btn btn--ghost" onClick={onClose} disabled={busy}>
              Cancel
            </button>
            <button type="submit" className="btn btn--dark" disabled={busy}>
              {busy ? 'Saving…' : 'Save settings'}
            </button>
          </div>
        </div>
      </form>
    </Modal>
  );
}
