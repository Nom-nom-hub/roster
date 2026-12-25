import { useMemo, useState } from 'react';
import type { CompanyState, OrgHand } from '../types';
import { formatWhen } from '../lib/format';
import { liveDeskItems, type LiveDeskItem } from '../lib/liveDesks';
import { BotFace, HumanFace, Icon } from './BotFace';

/**
 * The company org chart, built only from the real hands and the real hire
 * history: owner at the top, the Chief of Staff under it, departments under
 * that, and every hand under its department. Clicking a hand opens its card.
 */
export function OrgChart({
  state,
  onHire,
  onOpenMachine,
  onOpenChat,
}: {
  state: CompanyState;
  onHire: () => void;
  onOpenMachine: (handId: number) => void;
  onOpenChat: (handId: number) => void;
}) {
  const org = state.org ?? null;
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const desks = useMemo(() => {
    const map = new Map<number, LiveDeskItem>();
    for (const item of liveDeskItems(state, [])) map.set(item.hand.id, item);
    return map;
  }, [state]);

  if (!org || org.handCount === 0) {
    return (
      <main className="main-pane org-page" aria-label="Org chart">
        <header className="audit-head">
          <div>
            <h1>Org chart</h1>
            <p className="audit-sub">The real tree of the company: owner, Chief of Staff, departments and every hand.</p>
          </div>
        </header>
        <div className="audit-empty">
          <Icon name="tree" size={22} />
          <strong>No hands yet</strong>
          <p>Hire a hand first. It appears here under its department, with its role, its machine and its records.</p>
          <button type="button" className="btn btn--dark btn--small" onClick={onHire}>
            <Icon name="plus" size={12} /> Hire a hand
          </button>
        </div>
      </main>
    );
  }

  const selected: OrgHand | null = org.hands.find((h) => h.id === selectedId) ?? null;
  const selectedDesk = selected ? desks.get(selected.id) ?? null : null;
  const ownerName = org.ownerName;

  const handButton = (hand: OrgHand) => {
    const desk = desks.get(hand.id);
    const status = desk?.status ?? 'quiet';
    return (
      <button
        key={hand.id}
        type="button"
        className={`org-hand tone-${hand.tone} ${selectedId === hand.id ? 'is-selected' : ''}`}
        onClick={() => setSelectedId(hand.id)}
        aria-pressed={selectedId === hand.id}
      >
        <BotFace bot={{ name: hand.name, tone: hand.tone, variant: hand.variant }} size={34} live={status !== 'quiet'} state={status === 'working' ? 'working' : status === 'waiting' ? 'thinking' : 'idle'} />
        <span className="org-hand__text">
          <strong>{hand.name}</strong>
          <small>{hand.title}</small>
          <em>{hand.joinedLine}</em>
          <span className={`org-hand__state org-hand__state--${status}`} title={desk?.jobLine}>
            <i className={`live-status-dot live-status-dot--${status}`} aria-hidden="true" />
            {desk?.statusLabel ?? 'Quiet'} · {desk?.job ? `Job #${desk.job.id} ${desk.job.title}` : 'No job yet'}
          </span>
        </span>
      </button>
    );
  };

  return (
    <main className="main-pane org-page" aria-label="Org chart">
      <header className="audit-head">
        <div>
          <h1>Org chart</h1>
          <p className="audit-sub">{org.companyName} · {org.handCount} {org.handCount === 1 ? 'hand' : 'hands'} · built from the real team and hire history.</p>
        </div>
        <button type="button" className="btn btn--dark btn--small" onClick={onHire}>
          <Icon name="plus" size={12} /> Hire a hand
        </button>
      </header>

      <div className="org-layout">
        <div className="org-tree">
          <div className="org-owner">
            <HumanFace size={36} label={ownerName === 'the owner' ? 'O' : ownerName} />
            <span>
              <strong>{ownerName}</strong>
              <small>Owner</small>
            </span>
          </div>
          <div className="org-connector" aria-hidden="true" />

          {org.chief ? (
            <>
              <div className="org-chief">
                <span className="org-dept__label">Leadership</span>
                {handButton(org.chief)}
              </div>
              <div className="org-connector" aria-hidden="true" />
            </>
          ) : (
            <p className="org-note">No Chief of Staff yet. Hire one and it sits here, right under the owner.</p>
          )}

          {org.departments.length === 0 ? (
            <p className="org-note">No departments yet. Hire a hand to start one.</p>
          ) : (
            <div className="org-depts">
              {org.departments.map((dept) => (
                <section key={dept.name} className="org-dept" aria-label={`${dept.name} department`}>
                  <span className="org-dept__label">{dept.name}</span>
                  <div className="org-dept__hands">
                    {dept.hands.map(handButton)}
                  </div>
                </section>
              ))}
            </div>
          )}
        </div>

        <aside className="org-card" aria-label={selected ? `${selected.name} card` : 'Hand card'}>
          {selected ? (
            <>
              <div className={`org-card__head tone-${selected.tone}`}>
                <BotFace bot={{ name: selected.name, tone: selected.tone, variant: selected.variant }} size={46} live />
                <div>
                  <strong>{selected.name}</strong>
                  <span>{selected.title} · {selected.dept}</span>
                  <small>{selected.joinedLine} · joined {formatWhen(selected.joinedAt)}</small>
                  <small className={`org-card__state org-hand__state--${selectedDesk?.status ?? 'quiet'}`}>
                    <i className={`live-status-dot live-status-dot--${selectedDesk?.status ?? 'quiet'}`} aria-hidden="true" />
                    {selectedDesk?.statusLabel ?? 'Quiet'} · {selectedDesk?.jobLine ?? 'No job yet'}
                  </small>
                </div>
              </div>

              <section className="org-card__section">
                <h3>Duties</h3>
                <ul className="org-duties">
                  {selected.duties.map((duty, i) => (
                    <li key={i}>{duty}</li>
                  ))}
                </ul>
              </section>

              <section className="org-card__section">
                <h3>Working on</h3>
                {selected.workingOn.length === 0 ? (
                  <p className="org-muted">Nothing in progress right now.</p>
                ) : (
                  <ul className="org-duties">
                    {selected.workingOn.map((line, i) => (
                      <li key={i}>{line}</li>
                    ))}
                  </ul>
                )}
              </section>

              <section className="org-card__section">
                <h3>Machine</h3>
                <div className="org-machine">
                  <code>{selected.machine.folderName || 'no folder yet'}</code>
                  <span className={`mini-pill ${selected.machine.enabled ? 'mini-pill--green' : ''}`}>
                    {selected.machine.hasMachine ? (selected.machine.enabled ? 'On' : 'Off') : 'No machine yet'}
                  </span>
                </div>
                <p className="org-muted">
                  {selected.machine.hasMachine
                    ? selected.machine.exists
                      ? `${selected.machine.browserState} · ${selected.machine.files} ${selected.machine.files === 1 ? 'file' : 'files'}`
                      : 'The folder was deleted outside Roster.'
                    : 'This hand has no machine yet.'}
                </p>
                <div className="org-card__actions">
                  <button type="button" className="btn btn--light btn--small" onClick={() => onOpenMachine(selected.id)}>
                    <Icon name="server" size={12} /> View machine
                  </button>
                  <button type="button" className="btn btn--ghost btn--small" onClick={() => onOpenChat(selected.id)}>
                    <Icon name="chat" size={12} /> Open chat
                  </button>
                </div>
              </section>

              <section className="org-card__section">
                <h3>Records</h3>
                <dl className="org-records">
                  <div><dt>Jobs</dt><dd>{selected.records.jobs}</dd></div>
                  <div><dt>Done</dt><dd>{selected.records.jobsDone}</dd></div>
                  <div><dt>Job notes</dt><dd>{selected.records.comments}</dd></div>
                  <div><dt>Cards</dt><dd>{selected.records.cards}</dd></div>
                  <div><dt>Messages</dt><dd>{selected.records.messages}</dd></div>
                  <div><dt>Playbooks</dt><dd>{selected.records.playbooks}</dd></div>
                  <div><dt>Runs</dt><dd>{selected.records.runs}</dd></div>
                  <div><dt>Audit rows</dt><dd>{selected.records.audit}</dd></div>
                </dl>
              </section>
            </>
          ) : (
            <div className="org-card__empty">
              <Icon name="tree" size={22} />
              <strong>Click a hand</strong>
              <p>Pick any hand on the tree to see its role, duties, what it is working on, its machine and its records.</p>
            </div>
          )}
        </aside>
      </div>
    </main>
  );
}
