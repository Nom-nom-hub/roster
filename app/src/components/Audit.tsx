import { useMemo, useState } from 'react';
import type { AuditEntry, CompanyState } from '../types';
import { formatShortDay, formatTime, formatWhen } from '../lib/format';
import { Icon } from './BotFace';

const KIND_OPTIONS: Array<{ id: string; label: string }> = [
  { id: 'all', label: 'All kinds' },
  { id: 'card', label: 'Cards' },
  { id: 'message', label: 'Hand messages' },
  { id: 'job', label: 'Jobs' },
  { id: 'rule', label: 'Rules' },
  { id: 'channel', label: 'Channels' },
  { id: 'record', label: 'Records' },
  { id: 'playbook', label: 'Playbooks' },
  { id: 'machine', label: 'Machines' },
];

const RECORD_REF_LABEL: Record<string, string> = {
  contact: 'Contact',
  deal: 'Deal',
  ticket: 'Ticket',
  refund: 'Refund',
  spend: 'Spend',
  invoice: 'Invoice',
  supplier: 'Supplier',
  order: 'Order',
  schedule: 'Schedule',
  blocker: 'Blocker',
};

export function isRecordRefKind(refKind: string): boolean {
  return Object.prototype.hasOwnProperty.call(RECORD_REF_LABEL, refKind);
}

function refLabel(entry: AuditEntry): string {
  switch (entry.refKind) {
    case 'card':
      return `Card #${entry.refId}`;
    case 'job':
      return `Job #${entry.refId}`;
    case 'chat':
      return `Chat ${entry.refId}`;
    case 'rule':
      return `Rule #${entry.refId}`;
    case 'channel':
      return `Channel #${entry.refId}`;
    case 'hand':
      return `Workspace #${entry.refId}`;
    case 'settings':
      return 'Allowed sites';
    default: {
      if (isRecordRefKind(entry.refKind)) {
        const label = RECORD_REF_LABEL[entry.refKind];
        return entry.refId ? `${label} #${entry.refId}` : label;
      }
      return entry.refKind ? `${entry.refKind} ${entry.refId}` : '';
    }
  }
}

function actionLabel(action: string): string {
  return action.replace(/_/g, ' ');
}

/**
 * The read-only audit trail: every card raised, decided, edited or undone,
 * every hand message that posted, every job, rule and channel action, newest
 * first. There is nothing to edit here on purpose.
 */
export function Audit({ state, onOpenRef, onOpenChat }: { state: CompanyState; onOpenRef: (entry: AuditEntry) => void; onOpenChat?: () => void }) {
  const [handFilter, setHandFilter] = useState('all');
  const [kindFilter, setKindFilter] = useState('all');
  const ownerName = state.company.ownerName?.trim() || 'the owner';

  const rows = useMemo(() => {
    const all = [...(state.audit ?? [])].sort((a, b) => b.at - a.at || b.id - a.id);
    return all.filter((entry) => {
      if (kindFilter !== 'all' && entry.kind !== kindFilter) return false;
      if (handFilter === 'all') return true;
      if (handFilter === 'owner') return entry.handId == null;
      const id = Number(handFilter.replace(/^hand:/, ''));
      return entry.handId === id;
    });
  }, [state.audit, handFilter, kindFilter]);

  return (
    <main className="main-pane audit-page" aria-label="Audit">
      <header className="audit-head">
        <div>
          <h1>Audit</h1>
          <p className="audit-sub">
            Read only. Every card, hand message, job, rule, channel, record and playbook action, newest first. Pick a row to open the item.
          </p>
        </div>
        <div className="audit-filters" role="search" aria-label="Filter the audit trail">
          <label className="audit-filter">
            <span className="field__label">Hand</span>
            <select
              className="field__input field__input--tiny"
              value={handFilter}
              onChange={(e) => setHandFilter(e.target.value)}
              aria-label="Filter audit by hand"
            >
              <option value="all">All hands</option>
              {state.hands.map((hand) => (
                <option key={hand.id} value={`hand:${hand.id}`}>
                  {hand.name}
                </option>
              ))}
              <option value="owner">{ownerName} &amp; others</option>
            </select>
          </label>
          <label className="audit-filter">
            <span className="field__label">Kind</span>
            <select
              className="field__input field__input--tiny"
              value={kindFilter}
              onChange={(e) => setKindFilter(e.target.value)}
              aria-label="Filter audit by kind"
            >
              {KIND_OPTIONS.map((kind) => (
                <option key={kind.id} value={kind.id}>
                  {kind.label}
                </option>
              ))}
            </select>
          </label>
          <span className="mini-pill audit-count" role="status">
            {rows.length} {rows.length === 1 ? 'row' : 'rows'}
          </span>
        </div>
      </header>

      {rows.length === 0 ? (
        <div className="audit-empty">
          <Icon name="shield" size={18} />
          <strong>{state.audit && state.audit.length > 0 ? 'No audit rows match.' : 'The audit trail is empty.'}</strong>
          <p>
            {state.audit && state.audit.length > 0
              ? 'Try another hand or kind filter.'
              : 'Cards, hand messages, jobs, rules and channels appear here as they happen.'}
          </p>
          {state.audit && state.audit.length > 0 ? (
            <button
              type="button"
              className="btn btn--light btn--small"
              onClick={() => {
                setHandFilter('all');
                setKindFilter('all');
              }}
            >
              Clear filters
            </button>
          ) : onOpenChat ? (
            <button type="button" className="btn btn--dark btn--small" onClick={onOpenChat}>
              Open chat
            </button>
          ) : null}
        </div>
      ) : (
        <ul className="audit-list">
          {rows.map((entry) => (
            <li key={entry.id}>
              <button
                type="button"
                className="audit-row"
                onClick={() => onOpenRef(entry)}
                title="Open this item"
                aria-label={`${entry.actor} ${actionLabel(entry.action)}: ${entry.summary}. Open ${refLabel(entry)}`}
              >
                <span className="audit-row__time" title={`${formatShortDay(entry.at)} ${formatTime(entry.at)}`}>
                  <b>{formatTime(entry.at)}</b>
                  <small>{formatWhen(entry.at)}</small>
                </span>
                <span className="audit-row__main">
                  <span className="audit-row__top">
                    <strong className="audit-row__actor">{entry.actor}</strong>
                    <span className={`audit-chip audit-chip--${entry.kind}`}>{kindLabel(entry.kind)}</span>
                    <span className="audit-row__action">{actionLabel(entry.action)}</span>
                  </span>
                  <span className="audit-row__summary">{entry.summary}</span>
                </span>
                <span className="audit-row__ref">
                  <span className="mini-pill">{refLabel(entry)}</span>
                  <Icon name="arrow" size={13} />
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </main>
  );
}

function kindLabel(kind: string): string {
  switch (kind) {
    case 'card':
      return 'Card';
    case 'message':
      return 'Message';
    case 'job':
      return 'Job';
    case 'rule':
      return 'Rule';
    case 'channel':
      return 'Channel';
    case 'record':
      return 'Record';
    case 'playbook':
      return 'Playbook';
    default:
      return kind;
  }
}
