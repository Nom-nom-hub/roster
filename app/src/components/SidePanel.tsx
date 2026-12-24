import { useEffect, useState, type FormEvent } from 'react';
import type { Approval, CompanyState, PositionView, Rule } from '../types';
import { api } from '../lib/api';
import { KIND_LABEL, formatTime, formatWhen } from '../lib/format';
import { BotFace, Icon } from './BotFace';

export function SidePanel({
  state,
  positions,
  onState,
  onOpenBoard,
  notify,
  focusApprovalId,
}: {
  state: CompanyState;
  positions: PositionView[];
  onState: (state: CompanyState) => void;
  onOpenBoard: () => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
  focusApprovalId?: number | null;
}) {
  const pending = state.approvals.filter((a) => a.status === 'pending');
  const decided = state.approvals.filter((a) => a.status !== 'pending');
  const signed = state.approvals.find((a) => a.status === 'approved');
  const activeJobs = state.jobs.filter((j) => !j.archived && (j.status === 'open' || j.status === 'doing' || j.status === 'waiting'));
  const doneJobs = state.jobs.filter((j) => !j.archived && j.status === 'done');

  const [editingId, setEditingId] = useState<number | null>(null);
  const [editText, setEditText] = useState('');
  const [hireName, setHireName] = useState('');
  const [hirePosition, setHirePosition] = useState('');
  const [busyId, setBusyId] = useState<number | null>(null);
  const [approvalError, setApprovalError] = useState<string | null>(null);
  const [showSigned, setShowSigned] = useState(true);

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
      notify('info', approval.status === 'pending' ? 'Pending card deleted.' : 'Removed from approval history.');
    } catch (err) {
      setApprovalError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  useEffect(() => {
    if (focusApprovalId == null) return;
    const el = document.getElementById(`approval-card-${focusApprovalId}`);
    if (!el) return;
    el.scrollIntoView({ block: 'center', behavior: 'smooth' });
    el.classList.add('approval-card--focus');
    const timer = window.setTimeout(() => el.classList.remove('approval-card--focus'), 2400);
    return () => window.clearTimeout(timer);
  }, [focusApprovalId]);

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
        setShowSigned(true);
        if (approval.kind === 'channel' && approval.channel) {
          notify('ok', `Channel #${approval.channel.name} created`);
        } else if (approval.kind === 'hire' && approval.hire) {
          notify('ok', `${approval.hire.name} joined the team · ${approval.hire.title}`);
        } else {
          notify('ok', `Approved: ${approval.title}`);
        }
      } else if (action === 'edit') {
        notify('info', 'Saved your edit. It still waits for sign-off.');
      } else {
        notify('info', 'Discarded. Nothing was sent.');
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
    <aside className="side-panel" aria-label="Company side panel">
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

        {signed && signed.status === 'approved' && showSigned && pending.length === 0 ? (
          <div className="approval-card approval-card--sent">
            <button type="button" className="icon-btn approval-card__dismiss" aria-label="Hide recent sign-off" onClick={() => setShowSigned(false)}>
              <Icon name="close" size={12} />
            </button>
            <div className="approval-card__head">
              <span className="approval-card__label approval-card__label--ok">
                <Icon name="check" size={13} strokeWidth={2.4} /> Signed off
              </span>
              <span className="mini-pill mini-pill--green">{signed.decidedAt ? formatTime(signed.decidedAt) : ''}</span>
            </div>
            <strong className="approval-card__title">{signed.title}</strong>
            <p className="approval-card__desc">
              {KIND_LABEL[signed.kind] ?? signed.kind}
              {signed.recipient ? ` · ${signed.recipient}` : ''} · {signed.handName}
            </p>
            <div className="approval-card__who">
              <span>Approved by</span>
              <b>{signed.decidedBy?.trim() || 'the owner'}</b>
            </div>
            <p className="approval-card__foot">
              <Icon name="shield" size={12} /> Recorded in the sign-off log. Roster sends nothing by itself.
            </p>
          </div>
        ) : null}

        {pending.length === 0 ? (
          <div className="approval-empty">
            <Icon name="lock" size={14} />
            <span>Approvals that need you will appear here. Nothing leaves Roster without your sign-off.</span>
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
                    ) : (
                      <pre className="approval-card__content">{approval.content}</pre>
                    )}
                    <div className="approval-card__actions">
                      <button type="button" className="btn btn--dark btn--small" disabled={busy} onClick={() => void decide(approval, 'approve')}>
                        {busy ? 'Saving…' : approval.kind === 'channel' ? 'Approve channel' : 'Approve'}
                      </button>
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
                    ? 'Approving creates the hand for real. Discard adds nobody.'
                    : approval.kind === 'channel'
                      ? 'Approving creates the channel for the team. Discard creates nothing.'
                      : 'Nothing leaves Roster until you approve.'}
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
          <p className="side-empty">Approved and discarded cards stay here. Decided cards are locked; you can delete them from this list.</p>
        ) : (
          <ul className="history-list">
            {decided.map((approval) => {
              const busy = busyId === approval.id;
              return (
                <li key={approval.id} className="history-row">
                  <div className="history-row__head">
                    <span className={`mini-pill ${approval.status === 'approved' ? 'mini-pill--green' : 'mini-pill--red'}`}>
                      {approval.status === 'approved' ? 'Approved' : 'Discarded'}
                    </span>
                    {approval.hasUpdate ? <i className="update-dot" title="This card has news for its hand" aria-label="New update for the hand" /> : null}
                    <span>{formatWhen(approval.decidedAt ?? approval.createdAt)}</span>
                  </div>
                  <strong>{approval.title}</strong>
                  <p>
                    {KIND_LABEL[approval.kind] ?? approval.kind} · {approval.handName}
                    {approval.decidedBy ? ` · ${approval.decidedBy}` : ''}
                  </p>
                  <button
                    type="button"
                    className="btn btn--ghost btn--small history-row__delete"
                    disabled={busy}
                    onClick={() => void removeDecided(approval)}
                    aria-label={`Delete ${approval.title} from history`}
                  >
                    <Icon name="trash" size={12} /> {busy ? 'Deleting…' : 'Delete'}
                  </button>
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
        <ul className="rule-list">
          {state.rules.map((rule, index) => (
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
                    <small>{rule.source === 'Starter' ? 'Starter rule' : `Added by ${rule.source}`}</small>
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
          ))}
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
