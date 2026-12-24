import { useEffect, useState, type FormEvent } from 'react';
import type { Approval, CompanyState, PositionView, Rule } from '../types';
import type { LiveDeskItem } from '../lib/liveDesks';
import { api } from '../lib/api';
import { KIND_LABEL, formatTime, formatWhen } from '../lib/format';
import { BotFace, Icon } from './BotFace';
import { LiveDesks } from './LiveDesks';

function factMissing(value: string): boolean {
  const clean = value.trim();
  return !clean || clean.toUpperCase() === 'MISSING' || clean.toUpperCase() === '[MISSING]';
}

/** Where the card belongs: the job, the chat and the recipient it names. */
function ApprovalRefs({ approval }: { approval: Approval }) {
  const job = approval.jobId != null;
  const chat = Boolean(approval.chatChannel);
  if (!job && !chat) return null;
  return (
    <div className="card-refs">
      {job ? (
        <span className="card-ref">
          <b>Job</b> #{approval.jobId} {approval.jobTitle}
        </span>
      ) : null}
      {chat ? (
        <span className="card-ref">
          <b>Chat</b> {approval.chatChannel}
        </span>
      ) : null}
    </div>
  );
}

/** The facts the card uses. A fact the hand did not have is shown as MISSING. */
function ApprovalFacts({ approval }: { approval: Approval }) {
  const facts = approval.facts ?? [];
  if (facts.length === 0) return null;
  return (
    <div className="card-facts">
      <span className="field__label">Facts it uses</span>
      <ul>
        {facts.map((fact, index) => {
          const missing = factMissing(fact.value);
          return (
            <li key={index} className={missing ? 'is-missing' : undefined}>
              <span>{fact.label || 'Fact'}:</span>{' '}
              <b>{missing ? 'MISSING' : fact.value}</b>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/** The exact text in full, scrollable, plus the original when the owner edited it. */
function ApprovalText({ approval }: { approval: Approval }) {
  return (
    <>
      <pre className="approval-card__content" aria-label={`Exact text for ${approval.title}`}>
        {approval.content}
      </pre>
      {approval.originalContent ? (
        <div className="card-original">
          <span className="field__label">Original text before your edit</span>
          <pre>{approval.originalContent}</pre>
        </div>
      ) : null}
    </>
  );
}

export function SidePanel({
  state,
  positions,
  liveDesks,
  liveDesksOpen,
  onOpenMachine,
  onReviewApproval,
  onRefresh,
  onState,
  onOpenBoard,
  onOpenChat,
  notify,
  focusApprovalId,
}: {
  state: CompanyState;
  positions: PositionView[];
  liveDesks: LiveDeskItem[];
  liveDesksOpen: boolean;
  onOpenMachine: (handId: number) => void;
  onReviewApproval: (approvalId: number) => void;
  onRefresh: () => void;
  onState: (state: CompanyState) => void;
  onOpenBoard: () => void;
  onOpenChat?: () => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
  focusApprovalId?: number | null;
}) {
  const pending = state.approvals.filter((a) => a.status === 'pending');
  const decided = state.approvals.filter((a) => a.status !== 'pending');
  const activeJobs = state.jobs.filter((j) => !j.archived && (j.status === 'open' || j.status === 'doing' || j.status === 'waiting'));
  const doneJobs = state.jobs.filter((j) => !j.archived && j.status === 'done');

  const [editingId, setEditingId] = useState<number | null>(null);
  const [editText, setEditText] = useState('');
  const [hireName, setHireName] = useState('');
  const [hirePosition, setHirePosition] = useState('');
  const [busyId, setBusyId] = useState<number | null>(null);
  const [approvalError, setApprovalError] = useState<string | null>(null);
  const [expandedId, setExpandedId] = useState<number | null>(null);
  const [copiedId, setCopiedId] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());

  // Tick once a second so the ten second Undo window counts down honestly.
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);

  const UNDO_MS = 10_000;
  const undoLeft = (approval: Approval): number => {
    if (approval.status === 'pending' || approval.decidedAt == null) return 0;
    // A playbook card already moved its run on, so it cannot be undone here.
    if (approval.kind === 'playbook') return 0;
    return Math.max(0, Math.ceil((approval.decidedAt + UNDO_MS - now) / 1000));
  };

  const removeDecided = async (approval: Approval) => {
    setBusyId(approval.id);
    setApprovalError(null);
    try {
      if (approval.status === 'pending') {
        const ok = window.confirm(`Delete the pending card "${approval.title}"? The hand is not told; the sign-off log keeps the record.`);
        if (!ok) return;
      }
      const next = await api.deleteApproval(approval.id);
      onState(next);
      if (expandedId === approval.id) setExpandedId(null);
      notify('info', approval.status === 'pending' ? 'Pending card deleted.' : 'Removed from approval history.');
    } catch (err) {
      setApprovalError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  useEffect(() => {
    if (focusApprovalId == null) return;
    const target = state.approvals.find((a) => a.id === focusApprovalId);
    if (target && target.status !== 'pending') setExpandedId(focusApprovalId);
    const timer = window.setTimeout(() => {
      const el = document.getElementById(`approval-card-${focusApprovalId}`);
      if (!el) return;
      el.scrollIntoView({ block: 'center', behavior: 'smooth' });
      el.classList.add('approval-card--focus');
      window.setTimeout(() => el.classList.remove('approval-card--focus'), 2400);
    }, 80);
    return () => window.clearTimeout(timer);
    // Only a new focus target should scroll; the card list itself changing must not.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusApprovalId]);

  const copyText = async (approval: Approval) => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(approval.content);
      } else {
        throw new Error('no clipboard');
      }
    } catch {
      const area = document.createElement('textarea');
      area.value = approval.content;
      area.setAttribute('readonly', '');
      area.style.position = 'fixed';
      area.style.opacity = '0';
      document.body.appendChild(area);
      area.select();
      try {
        document.execCommand('copy');
      } catch {
        /* the owner can still select the text in the card */
      }
      document.body.removeChild(area);
    }
    setCopiedId(approval.id);
    window.setTimeout(() => setCopiedId((current) => (current === approval.id ? null : current)), 2000);
  };

  const undoDecision = async (approval: Approval) => {
    setBusyId(approval.id);
    setApprovalError(null);
    try {
      const next = await api.undoApproval(approval.id);
      onState(next);
      setExpandedId((current) => (current === approval.id ? null : current));
      notify('info', `Undone: "${approval.title}" is pending again. Nothing is recorded.`);
    } catch (err) {
      setApprovalError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const markDone = async (approval: Approval) => {
    setBusyId(approval.id);
    setApprovalError(null);
    try {
      const next = await api.markApprovalDone(approval.id);
      onState(next);
      notify('ok', `Marked "${approval.title}" as done by you.`);
    } catch (err) {
      setApprovalError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const [newRule, setNewRule] = useState('');
  const [ruleError, setRuleError] = useState<string | null>(null);
  const [ruleBusy, setRuleBusy] = useState(false);
  const [editingRule, setEditingRule] = useState<number | null>(null);
  const [ruleText, setRuleText] = useState('');

  const decide = async (approval: Approval, action: 'approve' | 'edit' | 'discard', content?: string) => {
    setBusyId(approval.id);
    setApprovalError(null);
    try {
      const next =
        action === 'approve'
          ? await api.approveApproval(approval.id)
          : action === 'edit'
            ? await api.editApproval(approval.id, content ?? '')
            : await api.discardApproval(approval.id);
      onState(next);
      if (action === 'approve') {
        setExpandedId(approval.id);
        if (approval.kind === 'channel' && approval.channel) {
          notify('ok', `Channel #${approval.channel.name} created`);
        } else if (approval.kind === 'hire' && approval.hire) {
          notify('ok', `${approval.hire.name} joined the team · ${approval.hire.title}`);
        } else if (approval.kind === 'playbook') {
          notify('ok', 'Approved. The playbook run continues from that step.');
        } else {
          notify('ok', `Approved by you: ${approval.title}. Roster sends nothing itself.`);
        }
      } else if (action === 'edit') {
        notify('info', 'Saved your edit. It still waits for your decision.');
      } else {
        setExpandedId(approval.id);
        if (approval.kind === 'playbook') notify('info', 'Discarded. The playbook run stopped at that step.');
        else notify('info', 'Discarded. No action was taken.');
      }
      setEditingId(null);
    } catch (err) {
      setApprovalError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const saveHireEdit = async (approval: Approval) => {
    if (!hireName.trim()) {
      setApprovalError('Give the hand a name.');
      return;
    }
    setBusyId(approval.id);
    setApprovalError(null);
    try {
      const next = await api.editHireApproval(approval.id, hireName, hirePosition || undefined);
      onState(next);
      notify('info', 'Saved the hire card. It still waits for sign-off.');
      setEditingId(null);
    } catch (err) {
      setApprovalError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const addRule = async (event: FormEvent) => {
    event.preventDefault();
    if (ruleBusy) return;
    if (!newRule.trim()) {
      setRuleError('Write the rule first.');
      return;
    }
    setRuleBusy(true);
    setRuleError(null);
    try {
      const next = await api.addRule(newRule);
      onState(next);
      setNewRule('');
      notify('ok', 'Rule added to the handbook');
    } catch (err) {
      setRuleError(String(err));
    } finally {
      setRuleBusy(false);
    }
  };

  const saveRule = async (rule: Rule) => {
    if (!ruleText.trim()) {
      setRuleError('A rule cannot be empty. Delete it instead.');
      return;
    }
    setRuleBusy(true);
    setRuleError(null);
    try {
      const next = await api.editRule(rule.id, ruleText);
      onState(next);
      setEditingRule(null);
      notify('ok', 'Rule saved');
    } catch (err) {
      setRuleError(String(err));
    } finally {
      setRuleBusy(false);
    }
  };

  const removeRule = async (rule: Rule) => {
    setRuleBusy(true);
    setRuleError(null);
    try {
      const next = await api.deleteRule(rule.id);
      onState(next);
      notify('info', 'Rule deleted');
    } catch (err) {
      setRuleError(String(err));
    } finally {
      setRuleBusy(false);
    }
  };

  return (
    <aside
      className="side-panel"
      aria-label="Company side panel"
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        if (editingId !== null) {
          event.stopPropagation();
          setEditingId(null);
        } else if (editingRule !== null) {
          event.stopPropagation();
          setEditingRule(null);
          setRuleError(null);
        } else if (expandedId !== null) {
          event.stopPropagation();
          setExpandedId(null);
        }
      }}
    >
      {/* ------------------------------------------------------ live desks */}
      <LiveDesks
        items={liveDesks}
        open={liveDesksOpen}
        onOpenMachine={onOpenMachine}
        onReviewApproval={onReviewApproval}
        onRefresh={onRefresh}
      />

      {/* ------------------------------------------------------------ jobs */}
      <section className="side-section">
        <div className="side-head">
          <strong>Today’s jobs</strong>
          <span className="mini-pill">{activeJobs.length} active</span>
        </div>
        {activeJobs.length === 0 && doneJobs.length === 0 ? (
          <p className="side-empty">No jobs yet. Ask a hand for work in chat, or add one on the board.</p>
        ) : (
          <ul className="side-jobs">
            {activeJobs.slice(0, 4).map((job) => (
              <li key={job.id} className="job-mini">
                <div className="job-mini__top">
                  <BotFace
                    bot={{ name: job.ownerName, tone: job.ownerTone, variant: job.ownerVariant }}
                    size={20}
                    live
                    state={job.status === 'doing' ? 'working' : 'idle'}
                  />
                  <strong>{job.title}</strong>
                </div>
                <div className="job-mini__meta">
                  <span className={`mini-pill ${job.status === 'doing' || job.status === 'waiting' ? 'mini-pill--orange' : ''}`}>
                    {job.status === 'doing' ? 'Doing' : job.status === 'waiting' ? `Waiting on ${job.waitingOn || 'someone'}` : 'Open'}
                  </span>
                  <span>{job.ownerName}</span>
                </div>
              </li>
            ))}
            {activeJobs.length > 4 ? <li className="side-more">+{activeJobs.length - 4} more active on the board</li> : null}
            {doneJobs.length > 0 ? (
              <li className="job-mini job-mini--done">
                <div className="job-mini__top">
                  <span className="check-dot" aria-hidden="true">
                    <Icon name="check" size={11} />
                  </span>
                  <strong>
                    {doneJobs.length} {doneJobs.length === 1 ? 'job' : 'jobs'} done
                  </strong>
                </div>
              </li>
            ) : null}
          </ul>
        )}
        <button type="button" className="link-btn" onClick={onOpenBoard}>
          Open the job board <Icon name="arrow" size={13} />
        </button>
      </section>

      {/* ------------------------------------------------------- approvals */}
      <section className="side-section">
        <div className="side-head">
          <strong>Waiting on you</strong>
          <span className={`mini-pill ${pending.length ? 'mini-pill--orange' : ''}`}>{pending.length} waiting</span>
        </div>

        {pending.length === 0 ? (
          <div className="approval-empty">
            <Icon name="lock" size={14} />
            <span>Approvals that need you will appear here. Nothing leaves Roster without your sign-off.</span>
            {onOpenChat ? (
              <button type="button" className="link-btn side-empty__action" onClick={onOpenChat}>
                Ask a hand in chat <Icon name="arrow" size={13} />
              </button>
            ) : null}
          </div>
        ) : (
          pending.map((approval) => {
            const editing = editingId === approval.id;
            const busy = busyId === approval.id;
            return (
              <div className="approval-card" key={approval.id} id={`approval-card-${approval.id}`}>
                <div className="approval-card__head">
                  <span className="approval-card__label">
                    <Icon name="lock" size={13} /> Needs your sign-off
                    {approval.hasUpdate ? <i className="update-dot" title="This card has news for its hand" aria-label="New update for the hand" /> : null}
                  </span>
                  <span className="mini-pill mini-pill--orange">{KIND_LABEL[approval.kind] ?? approval.kind}</span>
                </div>
                <strong className="approval-card__title">{approval.title}</strong>
                <p className="approval-card__desc">
                  {approval.recipient ? `To ${approval.recipient} · ` : ''}
                  {approval.handName} · {formatWhen(approval.createdAt)}
                </p>
                <ApprovalRefs approval={approval} />
                <ApprovalFacts approval={approval} />

                {editing && approval.kind === 'hire' && approval.hire ? (
                  <>
                    <label className="field approval-card__edit">
                      <span className="field__label">Bot name</span>
                      <input
                        className="field__input"
                        value={hireName}
                        onChange={(e) => setHireName(e.target.value)}
                        maxLength={32}
                        autoFocus
                        aria-label={`Edit name for ${approval.title}`}
                      />
                    </label>
                    <label className="field approval-card__edit">
                      <span className="field__label">Role</span>
                      <select
                        className="field__input"
                        value={hirePosition}
                        onChange={(e) => setHirePosition(e.target.value)}
                        aria-label={`Edit role for ${approval.title}`}
                      >
                        {!positions.some((p) => p.id === (approval.hire?.position ?? '')) ? (
                          <option value={approval.hire?.position ?? ''}>
                            {approval.hire?.title ?? 'Custom role'} · {approval.hire?.dept || 'Custom role'}
                          </option>
                        ) : null}
                        {positions.map((p) => (
                          <option key={p.id} value={p.id}>
                            {p.title} · {p.dept}
                          </option>
                        ))}
                      </select>
                    </label>
                    <div className="approval-card__actions">
                      <button type="button" className="btn btn--dark btn--small" disabled={busy || !hireName.trim()} onClick={() => void saveHireEdit(approval)}>
                        {busy ? 'Saving…' : 'Save edit'}
                      </button>
                      <button type="button" className="btn btn--light btn--small" disabled={busy} onClick={() => setEditingId(null)}>
                        Cancel
                      </button>
                    </div>
                  </>
                ) : editing ? (
                  <>
                    <label className="field approval-card__edit">
                      <span className="field__label">Exact content</span>
                      <textarea
                        className="field__input field__input--area"
                        value={editText}
                        onChange={(e) => setEditText(e.target.value)}
                        rows={6}
                        autoFocus
                        aria-label={`Edit content for ${approval.title}`}
                      />
                    </label>
                    <div className="approval-card__actions">
                      <button type="button" className="btn btn--dark btn--small" disabled={busy || !editText.trim()} onClick={() => void decide(approval, 'edit', editText)}>
                        {busy ? 'Saving…' : 'Save edit'}
                      </button>
                      <button type="button" className="btn btn--light btn--small" disabled={busy} onClick={() => setEditingId(null)}>
                        Cancel
                      </button>
                    </div>
                  </>
                ) : approval.kind === 'hire' && approval.hire ? (
                  <>
                    <div className="hire-card">
                      <div className="hire-card__row">
                        <span>Bot</span>
                        <b>{approval.hire.name}</b>
                      </div>
                      <div className="hire-card__row">
                        <span>Role</span>
                        <b>
                          {approval.hire.title}
                          {approval.hire.dept ? ` · ${approval.hire.dept}` : ''}
                        </b>
                      </div>
                      {(approval.hire.costPerDay ?? 0) > 0 ? (
                        <div className="hire-card__row">
                          <span>Cost per day</span>
                          <b>${(approval.hire.costPerDay ?? 0).toFixed(2)}</b>
                        </div>
                      ) : null}
                      {approval.hire.chiefAgreed ? (
                        <div className="hire-card__chief">
                          <Icon name="check" size={12} strokeWidth={2.4} />
                          <span>Chief of Staff agreed</span>
                        </div>
                      ) : null}
                      <p className="hire-card__why">{approval.hire.why}</p>
                      {approval.hire.interview.length > 0 ? (
                        <div className="hire-card__qa">
                          <span className="field__label">Interview</span>
                          {approval.hire.interview.slice(0, 3).map((qa, index) => (
                            <div className="hire-card__qa-row" key={index}>
                              <p>
                                <b>Q:</b> {qa.question}
                              </p>
                              <p>
                                <b>A:</b> {qa.answer}
                              </p>
                            </div>
                          ))}
                        </div>
                      ) : null}
                    </div>
                    <ApprovalText approval={approval} />
                    <div className="approval-card__actions">
                      <button type="button" className="btn btn--dark btn--small" disabled={busy} onClick={() => void decide(approval, 'approve')}>
                        {busy ? 'Saving…' : 'Approve hire'}
                      </button>
                      <button
                        type="button"
                        className="btn btn--light btn--small"
                        disabled={busy}
                        onClick={() => {
                          setEditingId(approval.id);
                          setHireName(approval.hire?.name ?? '');
                          setHirePosition(approval.hire?.position ?? '');
                          setApprovalError(null);
                        }}
                      >
                        Edit
                      </button>
                      <button type="button" className="btn btn--ghost btn--small" disabled={busy} onClick={() => void decide(approval, 'discard')}>
                        Discard
                      </button>
                      <button type="button" className="btn btn--ghost btn--small approval-card__delete" disabled={busy} onClick={() => void removeDecided(approval)}>
                        <Icon name="trash" size={12} /> Delete
                      </button>
                    </div>
                  </>
                ) : (
                  <>
                    {approval.kind === 'channel' && approval.channel ? (
                      <div className="hire-card channel-card">
                        <div className="hire-card__row">
                          <span>Channel</span>
                          <b>#{approval.channel.name}</b>
                        </div>
                        <div className="hire-card__row">
                          <span>For</span>
                          <b>{approval.channel.purpose || 'Team talk'}</b>
                        </div>
                      </div>
                    ) : null}
                    <ApprovalText approval={approval} />
                    <div className="approval-card__actions">
                      <button type="button" className="btn btn--dark btn--small" disabled={busy} onClick={() => void decide(approval, 'approve')}>
                        {busy ? 'Saving…' : approval.kind === 'channel' ? 'Approve channel' : approval.kind === 'playbook' ? 'Approve step' : 'Approve'}
                      </button>
                      {approval.kind !== 'playbook' ? (
                        <button
                          type="button"
                          className="btn btn--light btn--small"
                          disabled={busy}
                          onClick={() => {
                            setEditingId(approval.id);
                            setEditText(approval.content);
                            setApprovalError(null);
                          }}
                        >
                          Edit
                        </button>
                      ) : null}
                      <button type="button" className="btn btn--ghost btn--small" disabled={busy} onClick={() => void decide(approval, 'discard')}>
                        Discard
                      </button>
                      <button type="button" className="btn btn--ghost btn--small approval-card__delete" disabled={busy} onClick={() => void removeDecided(approval)}>
                        <Icon name="trash" size={12} /> Delete
                      </button>
                    </div>
                  </>
                )}
                <p className="approval-card__foot">
                  <Icon name="shield" size={12} />{' '}
                  {approval.kind === 'hire'
                    ? 'Approving creates the hand for real. Discard adds nobody. Roster sends nothing.'
                    : approval.kind === 'channel'
                      ? 'Approving creates the channel for the team. Discard creates nothing.'
                      : approval.kind === 'playbook'
                        ? 'Approving continues the playbook run from this exact step. Discard stops the run here.'
                        : 'Roster never sends, posts or pays. You approve, then do it yourself and press Mark as done.'}
                </p>
              </div>
            );
          })
        )}
        {approvalError ? (
          <p className="form-note form-note--error" role="alert">
            <Icon name="alert" size={14} /> {approvalError}
          </p>
        ) : null}
      </section>

      {/* ------------------------------------------------ approval history */}
      <section className="side-section">
        <div className="side-head">
          <strong>Approval history</strong>
          <span className="mini-pill">{decided.length}</span>
        </div>
        {decided.length === 0 ? (
          <p className="side-empty">Approved and discarded cards stay here. Open one to read the final text, copy it, mark it done, or undo within ten seconds of a decision.</p>
        ) : (
          <ul className="history-list">
            {decided.map((approval) => {
              const busy = busyId === approval.id;
              const open = expandedId === approval.id;
              const left = undoLeft(approval);
              return (
                <li key={approval.id} className={`history-row ${open ? 'is-open' : ''}`} id={`approval-card-${approval.id}`}>
                  <button
                    type="button"
                    className="history-row__toggle"
                    aria-expanded={open}
                    onClick={() => setExpandedId(open ? null : approval.id)}
                  >
                    <span className="history-row__head">
                      <span className={`mini-pill ${approval.status === 'approved' ? 'mini-pill--green' : 'mini-pill--red'}`}>
                        {approval.status === 'approved' ? 'Approved by you' : 'Discarded by you'}
                      </span>
                      {approval.hasUpdate ? <i className="update-dot" title="This card has news for its hand" aria-label="New update for the hand" /> : null}
                      <span className="history-row__when">{formatWhen(approval.decidedAt ?? approval.createdAt)}</span>
                      <Icon name="chevron" size={13} />
                    </span>
                    <strong>{approval.title}</strong>
                    <p>
                      {KIND_LABEL[approval.kind] ?? approval.kind} · {approval.handName}
                      {approval.decidedBy ? ` · decided by ${approval.decidedBy}` : ''}
                    </p>
                  </button>
                  {open ? (
                    <div className="history-row__body">
                      <ApprovalRefs approval={approval} />
                      <ApprovalFacts approval={approval} />
                      <ApprovalText approval={approval} />
                      <p className="history-row__record">
                        <Icon name="clock" size={12} />{' '}
                        {approval.status === 'approved' ? 'Approved by you' : 'Discarded by you'}
                        {approval.decidedBy ? ` (${approval.decidedBy})` : ''}
                        {approval.decidedAt ? ` · ${formatWhen(approval.decidedAt)}` : ''}
                        {approval.kind === 'hire'
                          ? approval.status === 'approved'
                            ? ' · The hand was created.'
                            : ' · No hand was added.'
                          : approval.kind === 'channel'
                            ? approval.status === 'approved'
                              ? ' · The channel was created.'
                              : ' · No channel was created.'
                            : approval.kind === 'playbook'
                              ? approval.status === 'approved'
                                ? ' · The playbook run continued from that step.'
                                : ' · The playbook run stopped at that step.'
                              : approval.status === 'approved'
                              ? ' · Roster did not send, post or pay anything. You do it yourself.'
                              : ' · No action was taken.'}
                      </p>
                      {approval.doneAt ? <p className="card-done">Done by you · {formatWhen(approval.doneAt)}</p> : null}
                      <div className="approval-card__actions">
                        {approval.status === 'approved' && approval.kind !== 'playbook' ? (
                          <>
                            <button type="button" className="btn btn--light btn--small" disabled={busy} onClick={() => void copyText(approval)}>
                              {copiedId === approval.id ? 'Copied' : 'Copy'}
                            </button>
                            <button
                              type="button" className="btn btn--dark btn--small"
                              disabled={busy || approval.doneAt != null}
                              onClick={() => void markDone(approval)}
                            >
                              {approval.doneAt != null ? 'Done by you' : busy ? 'Saving…' : 'Mark as done'}
                            </button>
                          </>
                        ) : null}
                        {left > 0 ? (
                          <button
                            type="button"
                            className="btn btn--ghost btn--small history-row__undo"
                            disabled={busy}
                            onClick={() => void undoDecision(approval)}
                            title="Undo within ten seconds of the decision. Nothing stays recorded."
                          >
                            Undo ({left}s)
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="btn btn--ghost btn--small approval-card__delete"
                          disabled={busy}
                          onClick={() => void removeDecided(approval)}
                          aria-label={`Delete ${approval.title} from history`}
                        >
                          <Icon name="trash" size={12} /> {busy ? 'Deleting…' : 'Delete'}
                        </button>
                      </div>
                      {left === 0 && approval.kind !== 'playbook' ? <p className="history-row__locked">Locked after ten seconds.</p> : null}
                    </div>
                  ) : null}
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {/* ------------------------------------------------------------- log */}
      <section className="side-section">
        <div className="side-head">
          <strong>Sign-off log</strong>
          <span className="mini-pill">{state.log.length}</span>
        </div>
        {state.log.length === 0 ? (
          <p className="side-empty">Every approval, edit and discard is logged here with who did it and when.</p>
        ) : (
          <ul className="log-list">
            {state.log.slice(0, 6).map((entry) => (
              <li key={entry.id} className="log-row">
                <i className={`log-dot log-dot--${entry.action}`} aria-hidden="true" />
                <div>
                  <p>{entry.detail}</p>
                  <small>
                    <b>{entry.actor}</b> · {entry.action} · {formatWhen(entry.at)}
                  </small>
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* --------------------------------------------------------- handbook */}
      <section className="side-section">
        <div className="side-head">
          <strong>Handbook</strong>
          <span className="mini-pill">{state.rules.length} rules</span>
        </div>
        {state.rules.length === 0 ? (
          <p className="side-empty">No rules yet. Write the first rule below so every hand reads it before it acts.</p>
        ) : null}
        <ul className="rule-list">
          {state.rules.flatMap((rule, index) => {
            const nodes = [];
            if (rule.source === 'How hands talk' && (index === 0 || state.rules[index - 1].source !== 'How hands talk')) {
              nodes.push(
                <li key="talk-head" className="rule-section">
                  How hands talk
                </li>,
              );
            }
            nodes.push(
            <li key={rule.id} className="rule-row">
              {editingRule === rule.id ? (
                <div className="rule-edit">
                  <textarea
                    className="field__input field__input--area"
                    value={ruleText}
                    onChange={(e) => setRuleText(e.target.value)}
                    rows={2}
                    autoFocus
                    aria-label={`Edit rule ${index + 1}`}
                  />
                  <div className="rule-edit__actions">
                    <button type="button" className="btn btn--dark btn--small" disabled={ruleBusy} onClick={() => void saveRule(rule)}>
                      Save
                    </button>
                    <button type="button" className="btn btn--ghost btn--small" disabled={ruleBusy} onClick={() => { setEditingRule(null); setRuleError(null); }}>
                      Cancel
                    </button>
                  </div>
                </div>
              ) : (
                <>
                  <span className="rule-row__num">{index + 1}</span>
                  <div className="rule-row__text">
                    <p>{rule.text}</p>
                    <small>{rule.source === 'Starter' ? 'Starter rule' : rule.source === 'How hands talk' ? 'How hands talk' : `Added by ${rule.source}`}</small>
                  </div>
                  <div className="rule-row__tools">
                    <button
                      type="button"
                      className="icon-btn"
                      aria-label={`Edit rule ${index + 1}`}
                      title="Edit rule"
                      onClick={() => {
                        setEditingRule(rule.id);
                        setRuleText(rule.text);
                        setRuleError(null);
                      }}
                    >
                      <Icon name="edit" size={13} />
                    </button>
                    <button
                      type="button"
                      className="icon-btn icon-btn--danger"
                      aria-label={`Delete rule ${index + 1}`}
                      title="Delete rule"
                      disabled={ruleBusy}
                      onClick={() => void removeRule(rule)}
                    >
                      <Icon name="trash" size={13} />
                    </button>
                  </div>
                </>
              )}
            </li>
            );
            return nodes;
          })}
        </ul>
        <form className="rule-add" onSubmit={addRule}>
          <input
            className="field__input"
            value={newRule}
            onChange={(e) => { setNewRule(e.target.value); setRuleError(null); }}
            placeholder="Add a rule the hands must follow…"
            aria-label="New handbook rule"
            maxLength={280}
          />
          <button type="submit" className="btn btn--light btn--small" disabled={ruleBusy || !newRule.trim()}>
            Add
          </button>
        </form>
        {ruleError ? (
          <p className="form-note form-note--error" role="alert">
            <Icon name="alert" size={14} /> {ruleError}
          </p>
        ) : null}
      </section>

      {/* -------------------------------------------------------- incidents */}
      <section className="side-section">
        <div className="side-head">
          <strong>Incidents</strong>
          <span className={`mini-pill ${state.incidents.length ? 'mini-pill--red' : ''}`}>{state.incidents.length}</span>
        </div>
        {state.incidents.length === 0 ? (
          <p className="side-empty">No incidents. When a hand breaks a rule, it lands here with the rule it broke.</p>
        ) : (
          <ul className="incident-list">
            {state.incidents.slice(0, 8).map((incident) => (
              <li key={incident.id} className="incident-row">
                <div className="incident-row__head">
                  <span className="mini-pill mini-pill--red">Rule broken</span>
                  <span>{formatWhen(incident.at)}</span>
                </div>
                <strong>{incident.handName}</strong>
                <p>{incident.detail}</p>
                {incident.amended && incident.originalDetail ? (
                  <small className="incident-row__original">Original: {incident.originalDetail}</small>
                ) : null}
                <small>Rule: {incident.ruleText}</small>
              </li>
            ))}
          </ul>
        )}
      </section>
    </aside>
  );
}
