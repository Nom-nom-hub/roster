import { useEffect, useState, type FormEvent } from 'react';
import type { CompanyState, Job } from '../types';
import { api } from '../lib/api';
import { plainError } from '../lib/errors';
import { Icon } from './BotFace';

function whenText(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
}

/**
 * The schedule editor inside a job's detail panel: run one of the job owner's
 * playbooks every N hours or once a day at a local time. It shows the next run
 * and the last result, and says when a catch-up run was late.
 */
export function JobScheduleEditor({
  state,
  job,
  onState,
  notify,
}: {
  state: CompanyState;
  job: Job;
  onState: (state: CompanyState) => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
}) {
  const playbooks = (state.playbooks ?? []).filter((p) => p.handId === job.ownerId);
  const schedule = job.schedule ?? null;
  const [playbookId, setPlaybookId] = useState<number | ''>('');
  const [kind, setKind] = useState<'hours' | 'daily'>('hours');
  const [everyHours, setEveryHours] = useState('24');
  const [atTime, setAtTime] = useState('09:00');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (schedule) {
      setPlaybookId(schedule.playbookId);
      setKind(schedule.kind);
      setEveryHours(String(schedule.everyHours || 24));
      setAtTime(schedule.atTime || '09:00');
    } else {
      setPlaybookId(playbooks[0]?.id ?? '');
      setKind('hours');
      setEveryHours('24');
      setAtTime('09:00');
    }
    setError(null);
    // Reset the form only when the job changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [job.id]);

  useEffect(() => {
    if (playbookId === '' && playbooks.length > 0) setPlaybookId(playbooks[0].id);
  }, [playbooks, playbookId]);

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (playbookId === '') {
      setError(playbooks.length === 0 ? `Hire ${job.ownerName} a playbook first in its workspace.` : 'Pick a playbook for this job.');
      return;
    }
    const hours = Number(everyHours);
    if (kind === 'hours' && (!Number.isFinite(hours) || hours < 1 || hours > 168)) {
      setError('Run every 1 to 168 hours.');
      return;
    }
    if (kind === 'daily' && !/^\d{1,2}:\d{2}$/.test(atTime.trim())) {
      setError('Use a time like 09:30.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const tzOffsetMin = -new Date().getTimezoneOffset();
      const next = await api.saveJobSchedule(job.id, Number(playbookId), kind, Math.round(hours), atTime.trim(), tzOffsetMin);
      onState(next);
      notify('ok', 'Schedule saved');
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const next = await api.deleteJobSchedule(job.id);
      onState(next);
      notify('info', 'Schedule removed');
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="job-schedule">
      <div className="job-comments__head">
        <strong>Schedule</strong>
        {schedule ? (
          <span className={`mini-pill ${schedule.lastStatus === 'done' ? 'mini-pill--green' : schedule.lastStatus ? 'mini-pill--red' : ''}`}>
            {schedule.lastStatus ? `Last run: ${schedule.lastStatus}` : 'Set'}
          </span>
        ) : (
          <span className="mini-pill">Not set</span>
        )}
      </div>
      {schedule ? (
        <div className="job-schedule__now">
          <p>
            <b>{schedule.playbookName}</b>{' '}
            {schedule.kind === 'hours' ? `every ${schedule.everyHours} hours` : `once a day at ${schedule.atTime}`}
          </p>
          <p>Next run: <b>{whenText(schedule.nextRunAt)}</b> <small>(local time)</small></p>
          {schedule.lastRunAt ? (
            <p className={`job-schedule__last ${schedule.lastResult.startsWith('Ran late.') ? 'is-late' : ''}`}>
              Last run {whenText(schedule.lastRunAt)}: {schedule.lastResult || schedule.lastStatus}
            </p>
          ) : (
            <p className="job-schedule__last">No run yet.</p>
          )}
          {schedule.lastResult.startsWith('Ran late.') ? <p className="job-schedule__late">The app was closed at the run time, so it caught up once and ran late.</p> : null}
        </div>
      ) : (
        <p className="side-empty">No schedule yet. A schedule runs one of {job.ownerName}'s playbooks and writes the result here on the job.</p>
      )}
      {playbooks.length === 0 ? (
        <p className="field__help">This hand has no playbook yet. Open its workspace to make one.</p>
      ) : (
        <form className="job-schedule__form" onSubmit={save}>
          <div className="job-detail__grid">
            <label className="field">
              <span className="field__label">Playbook</span>
              <select className="field__input" value={playbookId} onChange={(e) => setPlaybookId(Number(e.target.value))}>
                {playbooks.map((p) => (
                  <option key={p.id} value={p.id}>{p.name}</option>
                ))}
              </select>
            </label>
            <label className="field">
              <span className="field__label">Repeat</span>
              <select className="field__input" value={kind} onChange={(e) => setKind(e.target.value as 'hours' | 'daily')}>
                <option value="hours">Every N hours</option>
                <option value="daily">Once a day</option>
              </select>
            </label>
            {kind === 'hours' ? (
              <label className="field">
                <span className="field__label">Every (hours)</span>
                <input className="field__input" type="number" min={1} max={168} value={everyHours} onChange={(e) => setEveryHours(e.target.value)} />
              </label>
            ) : (
              <label className="field">
                <span className="field__label">At (local time)</span>
                <input className="field__input" type="time" value={atTime} onChange={(e) => setAtTime(e.target.value)} />
              </label>
            )}
          </div>
          {error ? (
            <p className="form-note form-note--error" role="alert"><Icon name="alert" size={14} /> {error}</p>
          ) : null}
          <div className="job-schedule__actions">
            <button type="submit" className="btn btn--dark btn--small" disabled={busy}>{busy ? 'Saving…' : schedule ? 'Save schedule' : 'Set schedule'}</button>
            {schedule ? (
              <button type="button" className="btn btn--ghost btn--small" disabled={busy} onClick={() => void remove()}>
                <Icon name="trash" size={12} /> Remove schedule
              </button>
            ) : null}
          </div>
        </form>
      )}
    </div>
  );
}
