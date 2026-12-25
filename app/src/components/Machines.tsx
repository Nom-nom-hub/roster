import { useEffect, useState } from 'react';
import type { CompanyState, MachineInspect, MachineView } from '../types';
import { api } from '../lib/api';
import { formatBytes, formatWhen } from '../lib/format';
import { plainError } from '../lib/errors';
import { BotFace, Icon } from './BotFace';

/**
 * One machine card per hand. Every number comes from the hand's real folder
 * on disk: Open folder, Inspect, Reset and the on/off switch all do real work.
 */
export function Machines({
  state,
  onState,
  notify,
  onOpenWorkspace,
  focusHandId,
}: {
  state: CompanyState;
  onState: (state: CompanyState) => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
  onOpenWorkspace: (handId: number) => void;
  focusHandId?: number | null;
}) {
  const [busyId, setBusyId] = useState<number | null>(null);
  const [confirmId, setConfirmId] = useState<number | null>(null);
  const [inspectId, setInspectId] = useState<number | null>(null);
  const [inspect, setInspect] = useState<MachineInspect | null>(null);
  const [inspectError, setInspectError] = useState<string | null>(null);

  const machines = state.machines ?? [];
  const hands = state.hands ?? [];

  useEffect(() => {
    if (focusHandId == null) return;
    const el = document.getElementById(`machine-card-${focusHandId}`);
    if (!el) return;
    el.scrollIntoView({ block: 'center', behavior: 'smooth' });
    el.classList.add('is-focused');
    const timer = window.setTimeout(() => el.classList.remove('is-focused'), 2400);
    return () => window.clearTimeout(timer);
  }, [focusHandId, hands.length, machines.length]);

  if (hands.length === 0) {
    return (
      <main className="main-pane machines-page" aria-label="Machines">
        <header className="audit-head">
          <div>
            <h1>Machines</h1>
            <p className="audit-sub">One machine per hand: its own folder on disk, its numbers, its files and its on/off switch.</p>
          </div>
        </header>
        <div className="audit-empty">
          <Icon name="server" size={22} />
          <strong>No machines yet</strong>
          <p>Hire a hand first. Each hand gets its own folder under the app data folder when it is hired.</p>
        </div>
      </main>
    );
  }

  const run = async (handId: number, work: () => Promise<void>) => {
    if (busyId !== null) return;
    setBusyId(handId);
    try {
      await work();
    } catch (err) {
      notify('error', plainError(err));
    } finally {
      setBusyId(null);
    }
  };

  const openFolder = (m: MachineView) =>
    run(m.handId, async () => {
      const path = await api.openMachineFolder(m.handId);
      notify('info', `Opened ${path}`);
    });

  const loadInspect = (handId: number) =>
    run(handId, async () => {
      setInspectError(null);
      try {
        const data = await api.inspectMachine(handId);
        setInspect(data);
        setInspectId(handId);
      } catch (err) {
        setInspect(null);
        setInspectId(handId);
        setInspectError(plainError(err));
      }
    });

  const toggleInspect = (handId: number) => {
    if (inspectId === handId) {
      setInspectId(null);
      setInspect(null);
      setInspectError(null);
    } else {
      void loadInspect(handId);
    }
  };

  const recreate = (m: MachineView) =>
    run(m.handId, async () => {
      const next = await api.createMachine(m.handId);
      onState(next);
      notify('ok', m.hasMachine ? `Machine folder ${m.folderName} recreated` : `Machine created at ${m.folderName}`);
    });

  const reset = (m: MachineView) =>
    run(m.handId, async () => {
      const next = await api.resetMachine(m.handId);
      onState(next);
      setConfirmId(null);
      if (inspectId === m.handId) {
        setInspect(null);
        setInspectId(null);
      }
      notify('info', `Machine ${m.folderName} reset: folder cleared and run history removed`);
    });

  const toggleEnabled = (m: MachineView) =>
    run(m.handId, async () => {
      const next = await api.setMachineEnabled(m.handId, !m.enabled);
      onState(next);
      notify('info', m.enabled ? `${m.handName}'s machine is off. Running playbooks were stopped.` : `${m.handName}'s machine is on`);
    });

  const retry = () =>
    run(0, async () => {
      const next = await api.loadState();
      onState(next);
    });

  return (
    <main className="main-pane machines-page" aria-label="Machines">
      <header className="audit-head">
        <div>
          <h1>Machines</h1>
          <p className="audit-sub">One machine per hand: its own folder on disk, its numbers, its files and its on/off switch.</p>
        </div>
        <button type="button" className="btn btn--light btn--small" onClick={() => void retry()}>
          <Icon name="refresh" size={12} /> Refresh
        </button>
      </header>

      <div className="machine-grid">
        {hands.map((hand) => {
          const m = machines.find((x) => x.handId === hand.id);
          if (!m) return null;
          const busy = busyId === hand.id;
          return (
            <section key={hand.id} id={`machine-card-${hand.id}`} className={`machine-card ${m.enabled ? '' : 'is-off'} ${!m.exists ? 'is-missing' : ''}`} aria-label={`${hand.name}'s machine`}>
              <div className="machine-card__head">
                <BotFace bot={{ name: hand.name, tone: hand.tone, variant: hand.variant }} size={32} live />
                <div className="machine-card__title">
                  <strong>{hand.name}</strong>
                  <code className="machine-folder">{m.folderName}</code>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={m.enabled}
                  aria-label={`${hand.name}'s machine ${m.enabled ? 'on' : 'off'}`}
                  className={`machine-switch ${m.enabled ? 'is-on' : ''}`}
                  disabled={busy || !m.hasMachine}
                  onClick={() => void toggleEnabled(m)}
                  title={m.enabled ? 'Turn the machine off' : 'Turn the machine on'}
                >
                  <span className="machine-switch__dot" />
                  <span>{m.enabled ? 'On' : 'Off'}</span>
                </button>
              </div>

              {!m.hasMachine ? (
                <div className="machine-honest">
                  <strong>No machine yet</strong>
                  <p>This hand was hired before machines existed, or its machine row was removed. Create its folder now.</p>
                  <button type="button" className="btn btn--dark btn--small" disabled={busy} onClick={() => void recreate(m)}>
                    <Icon name="plus" size={12} /> Create machine
                  </button>
                </div>
              ) : !m.exists ? (
                <div className="machine-honest machine-honest--warn" role="status">
                  <strong>The folder was deleted outside Roster</strong>
                  <p>{m.error || `The folder ${m.folderName} is missing on disk.`}</p>
                  <button type="button" className="btn btn--dark btn--small" disabled={busy} onClick={() => void recreate(m)}>
                    <Icon name="refresh" size={12} /> Recreate
                  </button>
                </div>
              ) : m.error ? (
                <div className="machine-honest machine-honest--warn" role="alert">
                  <strong>Could not read the folder</strong>
                  <p>{m.error}</p>
                  <button type="button" className="btn btn--dark btn--small" disabled={busy} onClick={() => void retry()}>
                    <Icon name="refresh" size={12} /> Retry
                  </button>
                </div>
              ) : (
                <dl className="machine-stats">
                  <div><dt>Space used</dt><dd>{formatBytes(m.bytes)}</dd></div>
                  <div><dt>Files</dt><dd>{m.files}</dd></div>
                  <div><dt>Browser state</dt><dd className="machine-state">{m.browserState}</dd></div>
                  <div><dt>Power</dt><dd>{m.enabled ? 'On' : 'Off'}</dd></div>
                </dl>
              )}

              {m.hasMachine && m.exists ? (
                <div className="machine-files" aria-label={`Files on ${hand.name}'s machine`}>
                  <div className="machine-files__head">
                    <span>Files on this machine</span>
                    <span>{m.files === 0 ? 'Empty' : `${m.files} ${m.files === 1 ? 'file' : 'files'}`}</span>
                  </div>
                  {(m.fileList ?? []).length === 0 ? (
                    <p className="machine-files__empty">No files yet. Files a hand writes or saves in chat appear here.</p>
                  ) : (
                    <ul className="machine-files__list">
                      {(m.fileList ?? []).map((f) => (
                        <li key={f.name}>
                          <code title={f.name}>{f.name}</code>
                          <span>{formatBytes(f.size)}</span>
                          <time dateTime={new Date(f.modifiedAt).toISOString()}>{formatWhen(f.modifiedAt)}</time>
                        </li>
                      ))}
                      {m.files > (m.fileList ?? []).length ? (
                        <li className="machine-files__more">+{m.files - (m.fileList ?? []).length} more on disk; use Open folder or Inspect.</li>
                      ) : null}
                    </ul>
                  )}
                </div>
              ) : null}

              {m.hasMachine && m.exists ? (
                <p className="machine-path" title={m.path}>{m.path}</p>
              ) : null}

              <div className="machine-actions">
                <button type="button" className="btn btn--light btn--small" disabled={busy || !m.hasMachine || !m.exists} onClick={() => void openFolder(m)}>
                  <Icon name="folder" size={12} /> Open folder
                </button>
                <button type="button" className="btn btn--light btn--small" disabled={busy || !m.hasMachine} onClick={() => toggleInspect(hand.id)} aria-expanded={inspectId === hand.id}>
                  <Icon name="eye" size={12} /> {inspectId === hand.id ? 'Hide' : 'Inspect'}
                </button>
                <button type="button" className="btn btn--ghost btn--small" disabled={busy || !m.hasMachine} onClick={() => setConfirmId(hand.id)}>
                  <Icon name="trash" size={12} /> Reset
                </button>
                <button type="button" className="btn btn--ghost btn--small" disabled={busy} onClick={() => onOpenWorkspace(hand.id)}>
                  <Icon name="eye" size={12} /> Workspace
                </button>
              </div>

              {confirmId === hand.id ? (
                <div className="machine-confirm" role="alertdialog" aria-label={`Reset ${m.folderName}`}>
                  <p>
                    <strong>Reset {m.folderName}?</strong> This clears the folder on disk and deletes {hand.name}'s run history for this machine. It cannot be undone.
                  </p>
                  <div className="machine-confirm__actions">
                    <button type="button" className="btn btn--ghost btn--small" disabled={busy} onClick={() => setConfirmId(null)}>Cancel</button>
                    <button type="button" className="btn btn--light btn--small machine-confirm__danger" disabled={busy} onClick={() => void reset(m)}>
                      {busy ? 'Resetting…' : 'Reset machine'}
                    </button>
                  </div>
                </div>
              ) : null}
            </section>
          );
        })}
      </div>

      {inspectId !== null ? (() => {
        const hand = hands.find((h) => h.id === inspectId);
        return (
          <section className="machine-inspect" aria-label={`Inspect ${hand?.name ?? ''}'s machine`}>
            <div className="ws-panel-head">
              <div>
                <strong>Inspect · {hand?.name}</strong>
                <p>Files in the folder with their size and when they changed, plus this hand's last runs.</p>
              </div>
              <button type="button" className="btn btn--ghost btn--small" onClick={() => { setInspectId(null); setInspect(null); setInspectError(null); }}>
                Close
              </button>
            </div>
            {inspectError ? (
              <div className="machine-honest machine-honest--warn" role="alert">
                <strong>Could not inspect the folder</strong>
                <p>{inspectError}</p>
                <button type="button" className="btn btn--dark btn--small" disabled={busyId !== null} onClick={() => void loadInspect(inspectId)}>
                  <Icon name="refresh" size={12} /> Retry
                </button>
              </div>
            ) : !inspect ? (
              <p className="side-empty">Reading the folder…</p>
            ) : (
              <div className="machine-inspect__grid">
                <div>
                  <h3>Files · {inspect.files.length}</h3>
                  {inspect.files.length === 0 ? (
                    <p className="side-empty">This folder is empty. Step screenshots and hand files appear here.</p>
                  ) : (
                    <table className="machine-table">
                      <thead>
                        <tr><th>File</th><th>Size</th><th>Changed</th></tr>
                      </thead>
                      <tbody>
                        {inspect.files.map((f) => (
                          <tr key={f.name}>
                            <td><code>{f.name}</code></td>
                            <td>{formatBytes(f.size)}</td>
                            <td>{formatWhen(f.modifiedAt)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  )}
                </div>
                <div>
                  <h3>Last runs · {inspect.runs.length}</h3>
                  {inspect.runs.length === 0 ? (
                    <p className="side-empty">No runs yet for {hand?.name}.</p>
                  ) : (
                    <ul className="ws-run-list">
                      {inspect.runs.map((r) => (
                        <li key={r.id} className={`ws-run ws-run--${r.status}`}>
                          <div className="ws-run__top">
                            <strong>{r.playbookName}</strong>
                            <span className={`mini-pill ws-status ws-status--${r.status}`}>{r.status}</span>
                            <small>{formatWhen(r.startedAt)}</small>
                          </div>
                          <p>{r.result || 'No result recorded.'}</p>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              </div>
            )}
          </section>
        );
      })() : null}
    </main>
  );
}
