import { useEffect, useState, type DragEvent, type FormEvent } from 'react';
import type { CompanyState, Job, JobStatus } from '../types';
import { api } from '../lib/api';
import { JOB_COLUMNS, formatWhen } from '../lib/format';
import { BotFace, Icon } from './BotFace';

export function Board({
  state,
  onState,
  onOpenHire,
  notify,
  focusJobId,
}: {
  state: CompanyState;
  onState: (state: CompanyState) => void;
  onOpenHire: () => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
  focusJobId?: number | null;
}) {
  const [adding, setAdding] = useState(false);
  const [title, setTitle] = useState('');
  const [detail, setDetail] = useState('');
  const [ownerId, setOwnerId] = useState<number | ''>('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [dragging, setDragging] = useState<number | null>(null);
  const [overColumn, setOverColumn] = useState<JobStatus | null>(null);

  useEffect(() => {
    if (focusJobId == null) return;
    const el = document.getElementById(`job-card-${focusJobId}`);
    if (!el) return;
    el.scrollIntoView({ block: 'center', behavior: 'smooth' });
    el.classList.add('is-focus');
    const timer = window.setTimeout(() => el.classList.remove('is-focus'), 2400);
    return () => window.clearTimeout(timer);
  }, [focusJobId]);

  useEffect(() => {
    if (ownerId === '' && state.hands.length > 0) setOwnerId(state.hands[0].id);
    if (ownerId !== '' && !state.hands.some((h) => h.id === ownerId)) {
      setOwnerId(state.hands[0]?.id ?? '');
    }
  }, [state.hands, ownerId]);

  const active = state.jobs.filter((j) => j.status === 'open' || j.status === 'doing').length;

  const move = async (job: Job, status: JobStatus) => {
    if (job.status === status) return;
    try {
      const next = await api.moveJob(job.id, status);
      onState(next);
    } catch (err) {
      notify('error', String(err));
    }
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (!title.trim()) {
      setError('Give the job a title.');
      return;
    }
    if (ownerId === '') {
      setError('Pick the one hand that owns this job.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const next = await api.addJob(title, detail, ownerId);
      onState(next);
      setTitle('');
      setDetail('');
      setAdding(false);
      notify('ok', 'Job added to Open');
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const onDragStart = (event: DragEvent<HTMLElement>, job: Job) => {
    setDragging(job.id);
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('text/plain', String(job.id));
  };
  const onDrop = (event: DragEvent<HTMLDivElement>, status: JobStatus) => {
    event.preventDefault();
    const raw = event.dataTransfer.getData('text/plain');
    const id = Number(raw) || dragging;
    setOverColumn(null);
    setDragging(null);
    const job = state.jobs.find((j) => j.id === id);
    if (job) void move(job, status);
  };

  return (
    <section className="main-pane board-pane" aria-label="Job board">
      <header className="channel-head">
        <div className="channel-head__text">
          <strong>Job board</strong>
          <span>
            Work the team agrees on · {state.jobs.length} {state.jobs.length === 1 ? 'job' : 'jobs'} · {active} active · every job has one owner
          </span>
        </div>
        {state.hands.length > 0 ? (
          <button type="button" className="btn btn--dark btn--small" onClick={() => { setAdding((v) => !v); setError(null); }}>
            <Icon name={adding ? 'close' : 'plus'} size={14} /> {adding ? 'Close' : 'New job'}
          </button>
        ) : null}
      </header>

      {state.hands.length === 0 ? (
        <div className="empty-feed empty-feed--board">
          <div className="empty-feed__faces" aria-hidden="true">
            <Icon name="board" size={30} />
          </div>
          <strong>A job needs one owner</strong>
          <p>Hire a hand first. Then you and the team can add jobs here, drag them across the board and mark them done.</p>
          <button type="button" className="btn btn--dark" onClick={onOpenHire}>
            <Icon name="plus" size={15} /> Hire a hand
          </button>
        </div>
      ) : (
        <>
          {adding ? (
            <form className="job-form" onSubmit={submit}>
              <div className="job-form__row">
                <label className="field">
                  <span className="field__label">Job title</span>
                  <input
                    className="field__input"
                    value={title}
                    onChange={(e) => { setTitle(e.target.value); setError(null); }}
                    placeholder="For example: Send the Northwind reminder"
                    maxLength={140}
                    autoFocus
                  />
                </label>
                <label className="field job-form__owner">
                  <span className="field__label">One owner</span>
                  <select className="field__input" value={ownerId} onChange={(e) => setOwnerId(Number(e.target.value))}>
                    {state.hands.map((h) => (
                      <option key={h.id} value={h.id}>
                        {h.name} · {h.title}
                      </option>
                    ))}
                  </select>
                </label>
              </div>
              <label className="field">
                <span className="field__label">Detail (optional)</span>
                <input
                  className="field__input"
                  value={detail}
                  onChange={(e) => setDetail(e.target.value)}
                  placeholder="What does done look like?"
                  maxLength={400}
                />
              </label>
              {error ? (
                <p className="form-note form-note--error" role="alert">
                  <Icon name="alert" size={14} /> {error}
                </p>
              ) : null}
              <div className="job-form__actions">
                <button type="submit" className="btn btn--dark btn--small" disabled={busy || !title.trim()}>
                  {busy ? 'Adding…' : 'Add job to Open'}
                </button>
                <button type="button" className="btn btn--ghost btn--small" onClick={() => { setAdding(false); setError(null); }}>
                  Cancel
                </button>
                <span className="job-form__hint">Hands can add and move jobs from chat too.</span>
              </div>
            </form>
          ) : null}

          <div className="board">
            {JOB_COLUMNS.map((col) => {
              const jobs = state.jobs.filter((j) => j.status === col.id);
              const isOver = overColumn === col.id;
              return (
                <div
                  key={col.id}
                  className={`board-col board-col--${col.id} ${isOver ? 'is-over' : ''} ${dragging !== null ? 'is-dragging' : ''}`}
                  onDragOver={(event) => {
                    if (dragging === null) return;
                    event.preventDefault();
                    event.dataTransfer.dropEffect = 'move';
                    if (overColumn !== col.id) setOverColumn(col.id);
                  }}
                  onDragLeave={(event) => {
                    if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
                    if (overColumn === col.id) setOverColumn(null);
                  }}
                  onDrop={(event) => onDrop(event, col.id)}
                >
                  <div className="board-col__head">
                    <span className={`board-dot board-dot--${col.id}`} aria-hidden="true" />
                    <strong>{col.label}</strong>
                    <i className="board-col__count">{jobs.length}</i>
                  </div>
                  <p className="board-col__hint">{col.hint}</p>
                  <div className="board-col__list">
                    {jobs.length === 0 ? (
                      <div className="board-empty">{isOver ? `Drop here to move to ${col.label}` : 'No jobs here yet'}</div>
                    ) : (
                      jobs.map((job) => (
                        <article
                          key={job.id}
                          id={`job-card-${job.id}`}
                          className={`job-card ${dragging === job.id ? 'is-dragging' : ''} ${job.status === 'done' ? 'job-card--done' : ''}`}
                          draggable
                          onDragStart={(e) => onDragStart(e, job)}
                          onDragEnd={() => { setDragging(null); setOverColumn(null); }}
                        >
                          <div className="job-card__top">
                            <BotFace
                              bot={{ name: job.ownerName, tone: job.ownerTone, variant: job.ownerVariant }}
                              size={22}
                              live
                              state={job.status === 'doing' ? 'working' : job.status === 'done' ? 'happy' : 'idle'}
                            />
                            <strong>{job.title}</strong>
                            {job.status === 'done' ? (
                              <span className="check-dot" aria-hidden="true">
                                <Icon name="check" size={11} />
                              </span>
                            ) : null}
                          </div>
                          {job.detail ? <p className="job-card__detail">{job.detail}</p> : null}
                          <div className="job-card__foot">
                            <span className="job-card__owner">
                              {job.ownerName}
                              {job.ownerTitle ? ` · ${job.ownerTitle}` : ''} · #{job.id}
                            </span>
                            <select
                              className="job-card__move"
                              value={job.status}
                              aria-label={`Column for job ${job.id}: ${job.title}`}
                              onChange={(e) => void move(job, e.target.value as JobStatus)}
                            >
                              {JOB_COLUMNS.map((c) => (
                                <option key={c.id} value={c.id}>
                                  {c.label}
                                </option>
                              ))}
                            </select>
                          </div>
                          <span className="job-card__when">Updated {formatWhen(job.updatedAt)}</span>
                        </article>
                      ))
                    )}
                  </div>
                </div>
              );
            })}
          </div>
          <p className="board-foot">
            Drag a card to another column, or use the column menu on a card. Changes save to your company folder right away.
          </p>
        </>
      )}
    </section>
  );
}
