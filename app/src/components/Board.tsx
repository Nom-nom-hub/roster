import { useEffect, useRef, useState, type DragEvent, type FormEvent } from 'react';
import type { CompanyState, Job, JobStatus } from '../types';
import { api } from '../lib/api';
import { JOB_COLUMNS, formatTime, formatWhen } from '../lib/format';
import { BotFace, Icon } from './BotFace';
import { Modal } from './Modal';

function todayLocal(): string {
  const now = new Date();
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, '0');
  const d = String(now.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

function isOverdue(job: Job): boolean {
  return Boolean(job.dueDate) && !job.archived && job.status !== 'done' && job.dueDate < todayLocal();
}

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
  const [dueDate, setDueDate] = useState('');
  const [ownerId, setOwnerId] = useState<number | ''>('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [dragging, setDragging] = useState<number | null>(null);
  const [overColumn, setOverColumn] = useState<JobStatus | null>(null);
  const [clearing, setClearing] = useState(false);
  const suppressClick = useRef(false);

  // Job detail editor
  const [detailId, setDetailId] = useState<number | null>(null);
  const [editTitle, setEditTitle] = useState('');
  const [editDetail, setEditDetail] = useState('');
  const [editOwner, setEditOwner] = useState<number | ''>('');
  const [editStatus, setEditStatus] = useState<JobStatus>('open');
  const [editDue, setEditDue] = useState('');
  const [editError, setEditError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [commentText, setCommentText] = useState('');
  const [commentBusy, setCommentBusy] = useState(false);
  const [archiveReason, setArchiveReason] = useState('');
  const [archiveBusy, setArchiveBusy] = useState(false);

  const activeJobs = state.jobs.filter((j) => !j.archived);
  const detailJob = detailId !== null ? state.jobs.find((j) => j.id === detailId) ?? null : null;

  const useEffectFocus = focusJobId;

  useEffect(() => {
    if (useEffectFocus == null) return;
    const el = document.getElementById(`job-card-${useEffectFocus}`);
    if (!el) return;
    el.scrollIntoView({ block: 'center', behavior: 'smooth' });
    el.classList.add('is-focus');
    const timer = window.setTimeout(() => el.classList.remove('is-focus'), 2400);
    return () => window.clearTimeout(timer);
  }, [useEffectFocus]);

  useEffect(() => {
    if (ownerId === '' && state.hands.length > 0) setOwnerId(state.hands[0].id);
    if (ownerId !== '' && !state.hands.some((h) => h.id === ownerId)) {
      setOwnerId(state.hands[0]?.id ?? '');
    }
  }, [state.hands, ownerId]);

  const active = activeJobs.filter((j) => j.status === 'open' || j.status === 'doing').length;
  const doneCount = activeJobs.filter((j) => j.status === 'done').length;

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
      let next = await api.addJob(title, detail, ownerId);
      const added = next.jobs[next.jobs.length - 1];
      if (added && dueDate) {
        next = await api.updateJob(added.id, { dueDate });
      }
      onState(next);
      setTitle('');
      setDetail('');
      setDueDate('');
      setAdding(false);
      notify('ok', 'Job added to Open');
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const clearDone = async () => {
    if (clearing) return;
    setClearing(true);
    try {
      const next = await api.clearDone();
      onState(next);
      notify('ok', 'Done jobs cleared from the board. They stay in the archive.');
    } catch (err) {
      notify('error', String(err));
    } finally {
      setClearing(false);
    }
  };

  const openJob = (job: Job) => {
    setDetailId(job.id);
    setEditTitle(job.title);
    setEditDetail(job.detail);
    setEditOwner(job.ownerId);
    setEditStatus(job.status);
    setEditDue(job.dueDate);
    setEditError(null);
    setCommentText('');
    setArchiveReason('');
    setArchiveBusy(false);
  };

  const closeJob = () => {
    setDetailId(null);
    setEditError(null);
    setEditError(null);
  };

  const saveJob = async (event: FormEvent) => {
    event.preventDefault();
    if (!detailJob || saving) return;
    if (!editTitle.trim()) {
      setEditError('Give the job a title.');
      return;
    }
    if (editOwner === '') {
      setEditError('Pick the one hand that owns this job.');
      return;
    }
    setSaving(true);
    setEditError(null);
    try {
      const next = await api.updateJob(detailJob.id, {
        title: editTitle,
        detail: editDetail,
        ownerId: editOwner,
        status: editStatus,
        dueDate: editDue,
      });
      onState(next);
      notify('ok', `Job #${detailJob.id} saved`);
      setDetailId(null);
    } catch (err) {
      setEditError(String(err));
    } finally {
      setSaving(false);
    }
  };

  const addComment = async (event: FormEvent) => {
    event.preventDefault();
    if (!detailJob || commentBusy) return;
    if (!commentText.trim()) {
      setEditError('Write a comment first.');
      return;
    }
    setCommentBusy(true);
    setEditError(null);
    try {
      const next = await api.addJobComment(detailJob.id, commentText);
      onState(next);
      setCommentText('');
    } catch (err) {
      setEditError(String(err));
    } finally {
      setCommentBusy(false);
    }
  };

  const archiveJob = async () => {
    if (!detailJob || archiveBusy) return;
    if (!archiveReason.trim()) {
      setEditError('Give a reason for archiving this job.');
      return;
    }
    setArchiveBusy(true);
    setEditError(null);
    try {
      const next = await api.archiveJob(detailJob.id, archiveReason);
      onState(next);
      notify('ok', `Job #${detailJob.id} archived`);
      setDetailId(null);
    } catch (err) {
      setEditError(String(err));
      setArchiveBusy(false);
    }
  };

  const onDragStart = (event: DragEvent<HTMLElement>, job: Job) => {
    setDragging(job.id);
    suppressClick.current = true;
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
            {activeJobs.length} {activeJobs.length === 1 ? 'job' : 'jobs'} · {active} active · every job has one owner
          </span>
        </div>
        {state.hands.length > 0 ? (
          <div className="board-head__actions">
            <button
              type="button"
              className="btn btn--ghost btn--small"
              disabled={clearing || doneCount === 0}
              title={doneCount === 0 ? 'No done jobs to clear' : 'Archive every job in Done'}
              onClick={() => void clearDone()}
            >
              <Icon name="check" size={13} /> {clearing ? 'Clearing…' : 'Clear done'}
            </button>
            <button type="button" className="btn btn--dark btn--small" onClick={() => { setAdding((v) => !v); setError(null); }}>
              <Icon name={adding ? 'close' : 'plus'} size={14} /> {adding ? 'Close' : 'New job'}
            </button>
          </div>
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
              <div className="job-form__row">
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
                <label className="field job-form__owner">
                  <span className="field__label">Due date (optional)</span>
                  <input className="field__input" type="date" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
                </label>
              </div>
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
                <span className="job-form__hint">Hands can add, edit and comment on jobs from chat too.</span>
              </div>
            </form>
          ) : null}

          <div className="board">
            {JOB_COLUMNS.map((col) => {
              const jobs = activeJobs.filter((j) => j.status === col.id);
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
                      jobs.map((job) => {
                        const overdue = isOverdue(job);
                        return (
                          <article
                            key={job.id}
                            id={`job-card-${job.id}`}
                            className={`job-card ${dragging === job.id ? 'is-dragging' : ''} ${job.status === 'done' ? 'job-card--done' : ''} ${overdue ? 'job-card--overdue' : ''}`}
                            draggable
                            onDragStart={(e) => onDragStart(e, job)}
                            onDragEnd={() => { setDragging(null); setOverColumn(null); window.setTimeout(() => { suppressClick.current = false; }, 80); }}
                            onClick={(e) => {
                              const target = e.target as HTMLElement;
                              if (suppressClick.current || dragging !== null || target.closest('select, button, input, textarea')) return;
                              openJob(job);
                            }}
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
                            {job.status === 'done' ? (
                              <span className="job-card__when">Updated {formatWhen(job.updatedAt)}</span>
                            ) : null}
                            <div className="job-card__meta">
                              {job.dueDate ? (
                                <span className={`job-card__due ${overdue ? 'job-card__due--overdue' : ''}`}>
                                  <Icon name="clock" size={11} /> {overdue ? 'Overdue · ' : 'Due '}
                                  {job.dueDate}
                                </span>
                              ) : (
                                <span className="job-card__when">Updated {formatWhen(job.updatedAt)}</span>
                              )}
                              {job.comments.length > 0 ? (
                                <span className="job-card__comments">
                                  <Icon name="chat" size={11} /> {job.comments.length}
                                </span>
                              ) : null}
                              <button
                                type="button"
                                className="icon-btn job-card__edit"
                                aria-label={`Open job ${job.id}: ${job.title}`}
                                title="Open job"
                                onClick={() => openJob(job)}
                              >
                                <Icon name="edit" size={12} />
                              </button>
                            </div>
                          </article>
                        );
                      })
                    )}
                  </div>
                </div>
              );
            })}
          </div>
          <p className="board-foot">
            Drag a card to another column, or use the column menu. Click a card to edit it, set a due date, comment or archive it.
          </p>
        </>
      )}

      {detailJob ? (
        <Modal
          title={`Job #${detailJob.id}`}
          subtitle={`${detailJob.ownerName} · ${detailJob.ownerTitle || 'Hand'} · ${formatWhen(detailJob.createdAt)}`}
          onClose={closeJob}
          wide
        >
          <form className="job-detail" onSubmit={saveJob}>
            <label className="field">
              <span className="field__label">Title</span>
              <input className="field__input" value={editTitle} onChange={(e) => setEditTitle(e.target.value)} maxLength={140} />
            </label>
            <div className="job-detail__grid">
              <label className="field">
                <span className="field__label">Owner</span>
                <select className="field__input" value={editOwner} onChange={(e) => setEditOwner(Number(e.target.value))}>
                  {state.hands.map((h) => (
                    <option key={h.id} value={h.id}>
                      {h.name} · {h.title}
                    </option>
                  ))}
                </select>
              </label>
              <label className="field">
                <span className="field__label">Status</span>
                <select className="field__input" value={editStatus} onChange={(e) => setEditStatus(e.target.value as JobStatus)}>
                  {JOB_COLUMNS.map((c) => (
                    <option key={c.id} value={c.id}>
                      {c.label}
                    </option>
                  ))}
                </select>
              </label>
              <label className="field">
                <span className="field__label">Due date</span>
                <input className="field__input" type="date" value={editDue} onChange={(e) => setEditDue(e.target.value)} />
              </label>
            </div>
            <label className="field">
              <span className="field__label">Detail</span>
              <textarea
                className="field__input field__input--area"
                value={editDetail}
                onChange={(e) => setEditDetail(e.target.value)}
                rows={6}
                maxLength={4000}
                placeholder="What does done look like?"
              />
            </label>

            {editError ? (
              <p className="form-note form-note--error" role="alert">
                <Icon name="alert" size={14} /> {editError}
              </p>
            ) : null}

            <div className="modal__actions modal__actions--split">
              {detailDueOverdue(detailJob, editDue) ? (
                <span className="job-detail__warn">
                  <Icon name="alert" size={13} /> This job is overdue.
                </span>
              ) : (
                <span />
              )}
              <div className="modal__actions-right">
                <button type="button" className="btn btn--ghost" onClick={closeJob} disabled={saving}>
                  Cancel
                </button>
                <button type="submit" className="btn btn--dark" disabled={saving || !editTitle.trim()}>
                  {saving ? 'Saving…' : 'Save job'}
                </button>
              </div>
            </div>
          </form>

          <div className="job-comments">
            <div className="job-comments__head">
              <strong>Comments</strong>
              <span className="mini-pill">{detailJob.comments.length}</span>
            </div>
            {detailJob.comments.length === 0 ? (
              <p className="side-empty">No comments yet. Add context, a decision or a handoff note for this job.</p>
            ) : (
              <ul className="job-comments__list">
                {detailJob.comments.map((comment) => (
                  <li key={comment.id} className="job-comment">
                    <div className="job-comment__meta">
                      <strong>{comment.author}</strong>
                      <span>{formatTime(comment.createdAt)}</span>
                    </div>
                    <p>{comment.content}</p>
                  </li>
                ))}
              </ul>
            )}
            <form className="job-comment__form" onSubmit={addComment}>
              <input
                className="field__input"
                value={commentText}
                onChange={(e) => setCommentText(e.target.value)}
                placeholder="Add a comment…"
                aria-label="New comment"
                maxLength={1000}
              />
              <button type="submit" className="btn btn--light btn--small" disabled={commentBusy || !commentText.trim()}>
                {commentBusy ? 'Posting…' : 'Comment'}
              </button>
            </form>
          </div>

          <div className="job-archive">
            <div>
              <strong>Archive this job</strong>
              <p>Archived jobs leave the board and the hand prompt. They stay in the company database with the reason.</p>
            </div>
            <div className="job-archive__row">
              <input
                className="field__input"
                value={archiveReason}
                onChange={(e) => setArchiveReason(e.target.value)}
                placeholder="Reason for archiving…"
                aria-label="Archive reason"
                maxLength={200}
              />
              <button
                type="button"
                className="btn btn--ghost btn--small"
                disabled={archiveBusy || !archiveReason.trim()}
                onClick={() => void archiveJob()}
              >
                <Icon name="trash" size={12} /> {archiveBusy ? 'Archiving…' : 'Archive'}
              </button>
            </div>
          </div>
        </Modal>
      ) : null}
    </section>
  );
}

function detailDueOverdue(job: Job, due: string): boolean {
  return Boolean(job.dueDate || due) && !job.archived && job.status !== 'done' && (due || job.dueDate) < todayLocal();
}
