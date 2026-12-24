import { useMemo, useState, type FormEvent } from 'react';
import type { CompanyState, DryRunReport, Job, Playbook, PlaybookRun, PlaybookStep, StepKind } from '../types';
import { api } from '../lib/api';
import { formatWhen } from '../lib/format';
import { BotFace, Icon } from './BotFace';

const STEP_KINDS: Array<{ id: StepKind; label: string; targetLabel: string; valueLabel: string; targetPlaceholder: string; valuePlaceholder: string }> = [
  { id: 'open_site', label: 'Open a site', targetLabel: 'Site address', valueLabel: '', targetPlaceholder: 'https://example.com/orders', valuePlaceholder: '' },
  { id: 'read_text', label: 'Read the page text', targetLabel: 'Note (optional)', valueLabel: '', targetPlaceholder: 'What to look for', valuePlaceholder: '' },
  { id: 'fill_field', label: 'Fill a field', targetLabel: 'Field name', valueLabel: 'Text to type', targetPlaceholder: 'Search', valuePlaceholder: 'today' },
  { id: 'click_button', label: 'Click a button', targetLabel: 'Button name', valueLabel: '', targetPlaceholder: 'Submit order', valuePlaceholder: '' },
  { id: 'wait_for', label: 'Wait for text', targetLabel: 'Text to wait for', valueLabel: 'Seconds (optional)', targetPlaceholder: 'Order total', valuePlaceholder: '15' },
  { id: 'read_number', label: 'Read a number', targetLabel: 'What to read', valueLabel: '', targetPlaceholder: 'Overdue count', valuePlaceholder: '' },
  { id: 'write_record', label: 'Write a record', targetLabel: 'Record text', valueLabel: '', targetPlaceholder: 'Orders checked at noon', valuePlaceholder: '' },
];

const kindLabel = (kind: string) => STEP_KINDS.find((k) => k.id === kind)?.label ?? kind;

const FAIL_STATUS: Record<string, string> = {
  running: 'Running',
  paused: 'Paused for approval',
  done: 'Done',
  failed: 'Failed',
  refused: 'Refused',
  stopped: 'Stopped',
};

function blankStep(kind: StepKind = 'open_site'): PlaybookStep {
  return { id: '', title: '', kind, target: '', value: '', askFirst: false };
}

function timeText(ms: number | null | undefined): string {
  if (!ms) return '';
  const date = new Date(ms);
  return date.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
}

export function Workspace({
  state,
  handId,
  onSelectHand,
  onState,
  notify,
  webviewEnabled,
  webviewError,
  onOpenChat,
}: {
  state: CompanyState;
  handId: number | null;
  onSelectHand: (handId: number) => void;
  onState: (state: CompanyState) => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
  webviewEnabled: boolean;
  webviewError?: string | null;
  onOpenChat: (handId: number) => void;
}) {
  const hands = state.hands;
  const hand = hands.find((h) => h.id === handId) ?? hands[0] ?? null;
  const activeHandId = hand?.id ?? null;

  const playbooks = useMemo(
    () => (state.playbooks ?? []).filter((p) => p.handId === activeHandId),
    [state.playbooks, activeHandId],
  );
  const handJobs = useMemo(
    () => state.jobs.filter((j) => j.ownerId === activeHandId && !j.archived),
    [state.jobs, activeHandId],
  );
  const handRuns = useMemo(
    () => (state.playbookRuns ?? []).filter((r) => r.handId === activeHandId).sort((a, b) => b.id - a.id),
    [state.playbookRuns, activeHandId],
  );
  const latest = handRuns[0] ?? null;
  const activeRun = handRuns.find((r) => r.status === 'running' || r.status === 'paused') ?? latest;
  const machine = (state.machines ?? []).find((m) => m.handId === activeHandId);
  const handOff = machine ? machine.hasMachine && !machine.enabled : false;

  const [editingId, setEditingId] = useState<number | 'new' | null>(null);
  const [name, setName] = useState('');
  const [steps, setSteps] = useState<PlaybookStep[]>([blankStep()]);
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [runJobId, setRunJobId] = useState<number | ''>('');
  const [dryReport, setDryReport] = useState<DryRunReport | null>(null);
  const [shot, setShot] = useState<{ runId: number; index: number; data: string } | null>(null);
  const [shotError, setShotError] = useState<string | null>(null);
  const [shotLoading, setShotLoading] = useState<string | null>(null);

  if (!hand) {
    return (
      <main className="main-pane workspace-page" aria-label="Workspace">
        <div className="audit-empty">
          <Icon name="board" size={18} />
          <strong>No hands yet</strong>
          <p>Hire a hand first. Its workspace gets a browser frame, its playbooks and its job list.</p>
        </div>
      </main>
    );
  }

  const allowed = (host: string) => (state.allowedSites ?? []).some((s) => s.host === host);

  const startNew = () => {
    setEditingId('new');
    setName('');
    setSteps([blankStep()]);
    setFormError(null);
  };

  const startEdit = (playbook: Playbook) => {
    setEditingId(playbook.id);
    setName(playbook.name);
    setSteps(playbook.steps.map((s) => ({ ...s })));
    setFormError(null);
  };

  const patchStep = (index: number, patch: Partial<PlaybookStep>) => {
    setSteps((list) => list.map((s, i) => (i === index ? { ...s, ...patch } : s)));
  };

  const moveStep = (index: number, direction: -1 | 1) => {
    const target = index + direction;
    if (target < 0 || target >= steps.length) return;
    setSteps((list) => {
      const next = [...list];
      [next[index], next[target]] = [next[target], next[index]];
      return next;
    });
  };

  const savePlaybook = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (!name.trim()) {
      setFormError('Give the playbook a name.');
      return;
    }
    if (steps.length === 0) {
      setFormError('Add at least one step to the playbook.');
      return;
    }
    for (let i = 0; i < steps.length; i += 1) {
      if (!steps[i].title.trim()) {
        setFormError(`Give step ${i + 1} a short name.`);
        return;
      }
      const def = STEP_KINDS.find((k) => k.id === steps[i].kind);
      const optionalTarget = steps[i].kind === 'read_text';
      if (steps[i].target.trim() === '' && !optionalTarget && !(steps[i].kind === 'write_record' && steps[i].value.trim())) {
        setFormError(`Step ${i + 1} needs ${def ? def.targetLabel.toLowerCase() : 'a target'}.`);
        return;
      }
      if (steps[i].kind === 'wait_for' && steps[i].value.trim() !== '' && !/^\d+$/.test(steps[i].value.trim())) {
        setFormError(`Step ${i + 1} needs a wait in whole seconds, like 15.`);
        return;
      }
      if (steps[i].kind === 'open_site' && !/^https?:\/\//i.test(steps[i].target.trim())) {
        setFormError(`Step ${i + 1} needs a full site address that starts with http:// or https://.`);
        return;
      }
      if (steps[i].kind === 'fill_field' && !steps[i].value.trim()) {
        setFormError(`Step ${i + 1} needs the text to type.`);
        return;
      }
    }
    setBusy(true);
    setFormError(null);
    try {
      const clean = steps.map((s, i) => ({
        ...s,
        id: s.id || `step-${i + 1}`,
        title: s.title.trim(),
        target: s.target.trim(),
        value: s.value.trim(),
      }));
      const next = editingId === 'new' || editingId === null
        ? await api.createPlaybook(hand.id, name.trim(), clean)
        : await api.updatePlaybook(editingId, name.trim(), clean);
      onState(next);
      setEditingId(null);
      notify('ok', editingId === 'new' ? 'Playbook saved' : 'Playbook updated');
    } catch (err) {
      setFormError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const removePlaybook = async (playbook: Playbook) => {
    if (busy) return;
    if (!window.confirm(`Delete playbook "${playbook.name}"? Its steps and schedule are removed.`)) return;
    setBusy(true);
    try {
      const next = await api.deletePlaybook(playbook.id);
      onState(next);
      if (editingId === playbook.id) setEditingId(null);
      notify('info', `Playbook "${playbook.name}" deleted`);
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusy(false);
    }
  };

  const dryRunNow = async (playbookId: number, jobId?: number | null) => {
    if (busy) return;
    setBusy(true);
    try {
      const report = await api.dryRunPlaybook(playbookId, jobId ?? null);
      setDryReport(report);
      notify(report.ok ? 'ok' : 'info', report.summary);
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusy(false);
    }
  };

  const runNow = async (playbookId: number, jobId?: number | null) => {
    if (busy) return;
    setBusy(true);
    try {
      const next = await api.runPlaybook(playbookId, jobId ?? null);
      onState(next);
      const run = (next.playbookRuns ?? []).filter((r) => r.playbookId === playbookId).sort((a, b) => b.id - a.id)[0];
      if (run) {
        if (run.status === 'paused') notify('info', `Paused at step ${run.currentStep + 1}. Approve the card to continue.`);
        else if (run.status === 'done') notify('ok', `Playbook "${run.playbookName}" finished`);
        else notify('error', run.result || 'The run stopped.');
      }
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusy(false);
    }
  };

  const discardRun = async (runId: number) => {
    try {
      const next = await api.stopRun(runId);
      onState(next);
      notify('info', 'Discard sent. The run stops at once.');
    } catch (err) {
      notify('error', String(err));
    }
  };

  const allowHost = async (host: string, playbookId: number, jobId?: number | null) => {
    if (busy) return;
    setBusy(true);
    try {
      const next = await api.allowSite(host);
      onState(next);
      notify('ok', `${host} allowed. Run the playbook again.`);
      void playbookId;
      void jobId;
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusy(false);
    }
  };

  const url = activeRun?.currentUrl?.trim() ?? '';
  const latestCard = state.approvals.find((a) => a.kind === 'playbook' && a.status === 'pending' && a.playbookRunId === activeRun?.id);
  const viewingShot = activeRun && shot && shot.runId === activeRun.id ? shot : null;

  const openShot = async (run: PlaybookRun, rel: string, index: number) => {
    if (!rel) return;
    setShotError(null);
    setShotLoading(`${run.id}-${index}`);
    try {
      const data = await api.readScreenshot(hand.id, rel);
      setShot({ runId: run.id, index, data });
    } catch (err) {
      setShot(null);
      setShotError(String(err));
    } finally {
      setShotLoading(null);
    }
  };

  const turnMachineOn = async () => {
    if (busy) return;
    setBusy(true);
    try {
      const next = await api.setMachineEnabled(hand.id, true);
      onState(next);
      notify('ok', `${hand.name}'s machine is on`);
    } catch (err) {
      notify('error', String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="main-pane workspace-page" aria-label="Workspace">
      <header className="audit-head workspace-head">
        <div>
          <h1>Workspace</h1>
          <p className="audit-sub">Each hand's own machine: the browser surface it drives, its current task, its last steps and its playbooks.</p>
        </div>
        <div className="workspace-tabs" role="tablist" aria-label="Hand workspace">
          {hands.map((h) => (
            <button
              key={h.id}
              type="button"
              role="tab"
              aria-selected={h.id === hand.id}
              className={`workspace-tab tone-${h.tone} ${h.id === hand.id ? 'is-active' : ''}`}
              onClick={() => { onSelectHand(h.id); setEditingId(null); }}
            >
              <BotFace bot={{ name: h.name, tone: h.tone, variant: h.variant }} size={22} live />
              <span>
                <strong>{h.name}</strong>
                <small>{h.title}</small>
              </span>
            </button>
          ))}
        </div>
      </header>

      <div className="workspace-grid">
        <section className="workspace-machine" aria-label={`${hand.name}'s machine`}>
          <div className="workspace-machine__head">
            <strong>{hand.name}'s machine</strong>
            <button type="button" className="btn btn--ghost btn--small" onClick={() => onOpenChat(hand.id)}>
              <Icon name="chat" size={12} /> Open chat
            </button>
          </div>

          <div className="ws-frame" role="region" aria-label="Browser surface">
            <div className="ws-frame__bar">
              <span className="ws-frame__dots" aria-hidden="true"><i /><i /><i /></span>
              <div className="ws-frame__url" role="status" title={url || 'No page open'}>
                {url ? <Icon name="lock" size={11} /> : null}
                <span>{url || 'about:blank'}</span>
              </div>
              <span className={`mini-pill ${handOff ? '' : url || viewingShot ? 'mini-pill--green' : ''}`}>
                {handOff ? 'Off' : viewingShot ? 'Screenshot' : url ? 'Live' : 'Idle'}
              </span>
            </div>
            <div className="ws-frame__view">
              {handOff ? (
                <div className="ws-frame__waiting ws-frame__waiting--off" role="status">
                  <Icon name="server" size={22} />
                  <strong>{hand.name}'s machine is off</strong>
                  <p>Turn the machine on in Machines to run playbooks and open pages for {hand.name}.</p>
                  <button type="button" className="btn btn--dark btn--small" disabled={busy} onClick={() => void turnMachineOn()}>
                    Turn machine on
                  </button>
                </div>
              ) : viewingShot ? (
                <div className="ws-shot">
                  <img src={viewingShot.data} alt={`Screenshot of step ${viewingShot.index + 1}`} className="ws-shot__img" />
                  <div className="ws-shot__bar">
                    <span>Step {viewingShot.index + 1} screenshot</span>
                    <button type="button" className="btn btn--ghost btn--small" onClick={() => setShot(null)}>Close</button>
                  </div>
                </div>
              ) : webviewEnabled && !webviewError && url ? (
                <iframe key={url} className="ws-frame__iframe" src={url} title={`${hand.name}'s browser view`} sandbox="allow-same-origin allow-forms allow-scripts" referrerPolicy="no-referrer" />
              ) : webviewError ? (
                <div className="ws-frame__waiting" role="status">
                  <Icon name="eye" size={22} />
                  <strong>The embedded web view could not start</strong>
                  <p>{webviewError}</p>
                  <small>Browser steps fail with a plain message until the web view starts. Nothing pretends to browse.</small>
                </div>
              ) : (
                <div className="ws-frame__waiting" role="status">
                  <Icon name="eye" size={22} />
                  <strong>Waiting for a page</strong>
                  <p>{`${hand.name} has not opened a page yet. The URL bar shows the page when a step really opens one.`}</p>
                  <small>When a browser step opens a site, the live page loads here.</small>
                </div>
              )}
            </div>
          </div>

          <div className="ws-task">
            <div className="ws-task__head">
              <strong>Current task</strong>
              {activeRun ? (
                <span className={`mini-pill ws-status ws-status--${activeRun.status}`}>
                  {FAIL_STATUS[activeRun.status] ?? activeRun.status}
                  {activeRun.late ? ' · ran late' : ''}
                </span>
              ) : (
                <span className="mini-pill">Idle</span>
              )}
              {activeRun && activeRun.status === 'running' ? (
                <button type="button" className="btn btn--light btn--small ws-discard" onClick={() => void discardRun(activeRun.id)}>
                  Discard run
                </button>
              ) : null}
            </div>
            {activeRun ? (
              <>
                <p className="ws-task__name">
                  {activeRun.playbookName}
                  <small>
                    step {Math.min(activeRun.currentStep + 1, Math.max(1, activeRun.totalSteps))} of {activeRun.totalSteps} · started {timeText(activeRun.startedAt)}
                    {activeRun.trigger !== 'manual' ? ` · ${activeRun.trigger === 'catchup' ? 'caught up' : 'scheduled'}` : ''}
                  </small>
                </p>
                {activeRun.result ? <p className={`ws-result ${activeRun.status === 'failed' || activeRun.status === 'refused' ? 'is-bad' : ''}`}>{activeRun.result}</p> : null}
                {activeRun.failedStep && activeRun.status === 'failed' ? <p className="ws-failed">Failed step: <b>{activeRun.failedStep}</b></p> : null}
                {activeRun.needsAllowHost && activeRun.status === 'refused' ? (
                  <div className="ws-allow">
                    <span className="ws-allow__text"><b>{activeRun.needsAllowHost}</b> is not on the allowed sites list.</span>
                    <button type="button" className="btn btn--dark btn--small ws-allow__btn" disabled={busy} onClick={() => void allowHost(activeRun.needsAllowHost as string, activeRun.playbookId, activeRun.jobId)}>
                      Allow this site
                    </button>
                  </div>
                ) : null}
                {latestCard ? (
                  <p className="ws-paused-note">
                    <Icon name="shield" size={13} /> Waiting for your approval on card #{latestCard.id}. It is in the side panel.
                  </p>
                ) : null}
              </>
            ) : (
              <p className="side-empty">No task yet. Run a playbook below and its steps show here.</p>
            )}
          </div>

          <div className="ws-steps">
            <div className="ws-task__head">
              <strong>Last steps</strong>
              {activeRun ? <span className="mini-pill">{activeRun.steps.length}</span> : null}
            </div>
            {shotError ? (
              <p className="form-note form-note--error" role="alert"><Icon name="alert" size={13} /> {shotError}</p>
            ) : null}
            {activeRun && activeRun.steps.length > 0 ? (
              <ol className="ws-step-list">
                {activeRun.steps.map((s, i) => {
                  const shotPath = s.screenshot ?? '';
                  const selected = viewingShot?.index === i;
                  const body = (
                    <>
                      <span className="ws-step__dot" aria-hidden="true" />
                      <span className="ws-step__body">
                        <b>{i + 1}. {s.title}</b>
                        <small>{kindLabel(s.kind)} · {s.status}{s.detail ? ` — ${s.detail}` : ''}</small>
                        {s.url ? <small className="ws-step__url" title={s.url}>{s.url}</small> : null}
                        {shotPath ? (
                          <small className="ws-step__shot">
                            <Icon name="eye" size={11} /> {shotLoading === `${activeRun.id}-${i}` ? 'Loading screenshot…' : 'Click to view screenshot'}
                          </small>
                        ) : null}
                      </span>
                    </>
                  );
                  return (
                    <li key={`${s.index}-${i}`} className={`ws-step ws-step--${s.status} ${shotPath ? 'ws-step--clickable' : ''} ${selected ? 'is-selected' : ''}`}>
                      {shotPath ? (
                        <button type="button" className="ws-step__btn" onClick={() => void openShot(activeRun, shotPath, i)} aria-pressed={selected}>
                          {body}
                        </button>
                      ) : (
                        body
                      )}
                    </li>
                  );
                })}
              </ol>
            ) : (
              <p className="side-empty">Steps appear here as the hand runs them, one by one.</p>
            )}
          </div>

          <div className="ws-steps">
            <div className="ws-task__head">
              <strong>{hand.name}'s jobs</strong>
              <span className="mini-pill">{handJobs.length}</span>
            </div>
            {handJobs.length === 0 ? (
              <p className="side-empty">No open jobs for {hand.name} yet. Add one on the Job board.</p>
            ) : (
              <ul className="ws-job-list">
                {handJobs.map((job: Job) => (
                  <li key={job.id}>
                    <span className={`mini-pill ws-job-status ws-job-status--${job.status}`}>{job.status}</span>
                    <span className="ws-job-title">#{job.id} {job.title}</span>
                    {job.schedule ? <small>next {timeText(job.schedule.nextRunAt)}</small> : null}
                  </li>
                ))}
              </ul>
            )}
          </div>
        </section>

        <section className="workspace-playbooks" aria-label="Playbooks">
          <div className="ws-panel-head">
            <div>
              <strong>Playbooks</strong>
              <p>Teach once, then repeat. Each step is real: a failing step stops the run and says which one.</p>
            </div>
            <button type="button" className="btn btn--dark btn--small" onClick={startNew} disabled={busy}>
              <Icon name="plus" size={12} /> New playbook
            </button>
          </div>

          {playbooks.length === 0 ? (
            <p className="side-empty">No playbooks for {hand.name} yet. Create one with the steps this hand repeats.</p>
          ) : (
            <ul className="ws-playbook-list">
              {playbooks.map((pb) => {
                const runs = handRuns.filter((r) => r.playbookId === pb.id);
                const lastRun = runs[0];
                const firstHost = hostOfFirstSite(pb);
                const disabledReason = firstHost !== '' && !allowed(firstHost);
                return (
                  <li key={pb.id} className={`ws-playbook ${editingId === pb.id ? 'is-editing' : ''}`}>
                    <div className="ws-playbook__top">
                      <div>
                        <strong>{pb.name}</strong>
                        <small>{pb.steps.length} {pb.steps.length === 1 ? 'step' : 'steps'} · {pb.steps.filter((s) => s.askFirst).length} ask first{lastRun ? ` · last: ${FAIL_STATUS[lastRun.status] ?? lastRun.status}` : ''}</small>
                      </div>
                      <div className="ws-playbook__actions">
                        <button type="button" className="btn btn--dark btn--small" disabled={busy} onClick={() => void runNow(pb.id, runJobId === '' ? handJobs[0]?.id ?? null : Number(runJobId))}>
                          <Icon name="spark" size={12} /> Run
                        </button>
                        <button type="button" className="btn btn--light btn--small" disabled={busy} onClick={() => void dryRunNow(pb.id, runJobId === '' ? handJobs[0]?.id ?? null : Number(runJobId))}>
                          Dry run
                        </button>
                        <button type="button" className="btn btn--light btn--small" disabled={busy} onClick={() => startEdit(pb)}>Edit</button>
                        <button type="button" className="btn btn--ghost btn--small" disabled={busy} onClick={() => void removePlaybook(pb)} aria-label={`Delete playbook ${pb.name}`}>
                          <Icon name="trash" size={12} />
                        </button>
                      </div>
                    </div>
                    <ol className="ws-playbook__steps">
                      {pb.steps.map((s, i) => (
                        <li key={s.id || i}>
                          <b>{i + 1}. {s.title}</b>
                          <small>
                            {kindLabel(s.kind)}
                            {s.kind === 'open_site' || s.kind === 'fill_field' || s.kind === 'click_button' || s.kind === 'wait_for' || s.kind === 'read_number' ? ` · ${s.target}` : ''}
                            {s.kind === 'fill_field' ? ` · “${s.value}”` : ''}
                            {s.kind === 'wait_for' && s.value ? ` · ${s.value}s` : ''}
                            {s.askFirst ? ' · ask first' : ''}
                          </small>
                        </li>
                      ))}
                    </ol>
                    {disabledReason ? (
                      <p className="ws-playbook__note"><Icon name="shield" size={12} /> {firstHost} is not on the allowed sites list. A run will refuse at that step and ask you to allow it.</p>
                    ) : null}
                    {lastRun && lastRun.status !== 'done' && lastRun.result ? (
                      <p className={`ws-playbook__last ${lastRun.status === 'failed' || lastRun.status === 'refused' ? 'is-bad' : ''}`}>{lastRun.result}</p>
                    ) : null}
                    {dryReport && dryReport.playbookId === pb.id ? (
                      <div className={`ws-dry-run ${dryReport.ok ? 'is-ok' : 'is-blocked'}`}>
                        <p>{dryReport.summary}</p>
                        <ol>
                          {dryReport.steps.map((s) => (
                            <li key={s.index} className={s.ready ? '' : 'is-bad'}>{s.title}: {s.note}</li>
                          ))}
                        </ol>
                      </div>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          )}

          {handJobs.length > 0 && playbooks.length > 0 ? (
            <label className="field ws-run-job">
              <span className="field__label">Job for a manual run</span>
              <select className="field__input" value={runJobId} onChange={(e) => setRunJobId(e.target.value === '' ? '' : Number(e.target.value))}>
                <option value="">No job (just run the steps)</option>
                {handJobs.map((job) => (
                  <option key={job.id} value={job.id}>#{job.id} {job.title}</option>
                ))}
              </select>
              <span className="field__help">“Write a record” and scheduled runs need a job.</span>
            </label>
          ) : null}

          {editingId !== null ? (
            <form className="ws-editor" onSubmit={savePlaybook}>
              <div className="ws-editor__head">
                <strong>{editingId === 'new' ? 'New playbook' : 'Edit playbook'}</strong>
                <button type="button" className="btn btn--ghost btn--small" onClick={() => { setEditingId(null); setFormError(null); }}>Close</button>
              </div>
              <label className="field">
                <span className="field__label">Playbook name</span>
                <input className="field__input" value={name} onChange={(e) => setName(e.target.value)} placeholder="For example: Daily order check" maxLength={80} autoFocus />
              </label>
              <div className="ws-editor__steps">
                {steps.map((step, index) => {
                  const def = STEP_KINDS.find((k) => k.id === step.kind) ?? STEP_KINDS[0];
                  return (
                    <div className="ws-editor-step" key={index}>
                      <div className="ws-editor-step__top">
                        <span className="mini-pill">Step {index + 1}</span>
                        <div className="ws-editor-step__tools">
                          <button type="button" className="rail-mini-btn" title="Move up" aria-label={`Move step ${index + 1} up`} disabled={index === 0} onClick={() => moveStep(index, -1)}>↑</button>
                          <button type="button" className="rail-mini-btn" title="Move down" aria-label={`Move step ${index + 1} down`} disabled={index === steps.length - 1} onClick={() => moveStep(index, 1)}>↓</button>
                          <button type="button" className="rail-mini-btn rail-mini-btn--danger" title="Delete step" aria-label={`Delete step ${index + 1}`} onClick={() => setSteps((list) => list.filter((_, i) => i !== index))}>
                            <Icon name="trash" size={11} />
                          </button>
                        </div>
                      </div>
                      <div className="ws-editor-step__grid">
                        <label className="field">
                          <span className="field__label">Step name</span>
                          <input className="field__input" value={step.title} onChange={(e) => patchStep(index, { title: e.target.value })} placeholder="For example: Open the order page" maxLength={80} />
                        </label>
                        <label className="field">
                          <span className="field__label">What it does</span>
                          <select className="field__input" value={step.kind} onChange={(e) => patchStep(index, { kind: e.target.value as StepKind, target: '', value: '' })}>
                            {STEP_KINDS.map((k) => (
                              <option key={k.id} value={k.id}>{k.label}</option>
                            ))}
                          </select>
                        </label>
                        <label className="field">
                          <span className="field__label">{def.targetLabel}</span>
                          <input className="field__input" value={step.target} onChange={(e) => patchStep(index, { target: e.target.value })} placeholder={def.targetPlaceholder} />
                        </label>
                        {def.valueLabel ? (
                          <label className="field">
                            <span className="field__label">{def.valueLabel}</span>
                            <input className="field__input" value={step.value} onChange={(e) => patchStep(index, { value: e.target.value })} placeholder={def.valuePlaceholder} />
                          </label>
                        ) : null}
                      </div>
                      <label className="ws-ask-first">
                        <input type="checkbox" checked={step.askFirst} onChange={(e) => patchStep(index, { askFirst: e.target.checked })} />
                        <span><b>Ask first</b> — pause the run and ask you before this step runs</span>
                      </label>
                    </div>
                  );
                })}
              </div>
              <button type="button" className="btn btn--light btn--small" onClick={() => setSteps((list) => [...list, blankStep()])}>
                <Icon name="plus" size={12} /> Add step
              </button>
              {formError ? (
                <p className="form-note form-note--error" role="alert"><Icon name="alert" size={14} /> {formError}</p>
              ) : null}
              <div className="modal__actions modal__actions--split">
                <span />
                <div className="modal__actions-right">
                  <button type="button" className="btn btn--ghost" onClick={() => { setEditingId(null); setFormError(null); }} disabled={busy}>Cancel</button>
                  <button type="submit" className="btn btn--dark" disabled={busy}>{busy ? 'Saving…' : 'Save playbook'}</button>
                </div>
              </div>
            </form>
          ) : null}

          <div className="ws-panel-head ws-runs-head">
            <div>
              <strong>Run history</strong>
              <p>Every run, pause, refusal and result, newest first.</p>
            </div>
          </div>
          {handRuns.length === 0 ? (
            <p className="side-empty">No runs yet. Press Run on a playbook.</p>
          ) : (
            <ul className="ws-run-list">
              {handRuns.slice(0, 8).map((run: PlaybookRun) => (
                <li key={run.id} className={`ws-run ws-run--${run.status}`}>
                  <div className="ws-run__top">
                    <strong>{run.playbookName}</strong>
                    <span className={`mini-pill ws-status ws-status--${run.status}`}>
                      {FAIL_STATUS[run.status] ?? run.status}{run.late ? ' · late' : ''}
                    </span>
                    <small>{timeText(run.startedAt)}</small>
                  </div>
                  <p>{run.result || (run.status === 'running' ? 'Running…' : '')}</p>
                  {run.failedStep && run.status === 'failed' ? <p className="ws-failed">Step: <b>{run.failedStep}</b></p> : null}
                  {run.needsAllowHost && run.status === 'refused' ? (
                    <div className="ws-allow">
                      <span className="ws-allow__text"><b>{run.needsAllowHost}</b> is not on the allowed sites list.</span>
                      <button type="button" className="btn btn--dark btn--small ws-allow__btn" disabled={busy} onClick={() => void allowHost(run.needsAllowHost as string, run.playbookId, run.jobId)}>
                        Allow this site
                      </button>
                    </div>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    </main>
  );
}

function hostOfFirstSite(playbook: Playbook): string {
  const step = playbook.steps.find((s) => s.kind === 'open_site');
  if (!step) return '';
  try {
    return new URL(step.target).hostname.toLowerCase();
  } catch {
    return step.target.replace(/^https?:\/\//i, '').split(/[/:]/)[0].toLowerCase();
  }
}
