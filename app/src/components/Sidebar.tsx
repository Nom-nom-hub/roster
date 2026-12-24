import type { CompanyState, Draft, FaceState } from '../types';
import { firstName, initial } from '../lib/format';
import { BotFace, HumanFace, Icon } from './BotFace';

export function Sidebar({
  state,
  view,
  channel,
  drafts,
  newHandId,
  onChat,
  onBoard,
  onSelectChannel,
  onHire,
}: {
  state: CompanyState;
  view: 'chat' | 'board';
  channel: string;
  drafts: Draft[];
  newHandId: number | null;
  onChat: () => void;
  onBoard: () => void;
  onSelectChannel: (channel: string) => void;
  onHire: () => void;
}) {
  const ownerName = state.company.ownerName?.trim() || 'the owner';
  const activeJobs = state.jobs.filter((j) => j.status === 'open' || j.status === 'doing').length;
  const pending = state.approvals.filter((a) => a.status === 'pending').length;

  const faceState = (handId: number): FaceState => {
    const draft = drafts.find((d) => d.handId === handId);
    if (!draft) return 'idle';
    return draft.text ? 'working' : 'thinking';
  };

  return (
    <aside className="rail" aria-label="Company navigation">
      <div className="workspace-switch">
        <span className="workspace-switch__mark" aria-hidden="true">
          {initial(state.company.name)}
        </span>
        <span className="workspace-switch__text">
          <strong>{state.company.name}</strong>
          <small>
            {state.hands.length} {state.hands.length === 1 ? 'hand' : 'hands'} · {activeJobs} {activeJobs === 1 ? 'job' : 'jobs'}
          </small>
        </span>
      </div>

      <nav className="rail-nav" aria-label="Views">
        <button type="button" className={`rail-nav__item ${view === 'chat' ? 'is-active' : ''}`} onClick={onChat} aria-current={view === 'chat' ? 'page' : undefined}>
          <Icon name="chat" size={16} />
          <span>Chat</span>
          {pending + state.approvals.length > 0 && pending > 0 ? <i className="nav-badge nav-badge--accent">{pending}</i> : null}
        </button>
        <button type="button" className={`rail-nav__item ${view === 'board' ? 'is-active' : ''}`} onClick={onBoard} aria-current={view === 'board' ? 'page' : undefined}>
          <Icon name="board" size={16} />
          <span>Job board</span>
          {activeJobs > 0 ? <i className="nav-badge">{activeJobs}</i> : null}
        </button>
      </nav>

      <div className="rail-label">Channels</div>
      <button
        type="button"
        className={`rail-channel ${view === 'chat' && channel === 'general' ? 'is-active' : ''}`}
        onClick={() => onSelectChannel('general')}
        aria-current={view === 'chat' && channel === 'general' ? 'page' : undefined}
      >
        <span className="rail-channel__hash" aria-hidden="true">
          #
        </span>
        <span>general</span>
        <small>{state.hands.length > 1 ? 'team' : ''}</small>
      </button>

      <div className="rail-label rail-label--hands">
        <span>Hands</span>
        <span className="rail-label__count">{state.hands.length}</span>
      </div>

      <ul className="rail-hands">
        {state.hands.length === 0 ? (
          <li className="rail-empty">
            <strong>No hands yet</strong>
            <p>Hire your first hand. It gets a face, a position and its own channel here.</p>
          </li>
        ) : (
          state.hands.map((hand) => {
            const isSelected = view === 'chat' && channel === `hand-${hand.id}`;
            const state_ = faceState(hand.id);
            return (
              <li key={hand.id}>
                <button
                  type="button"
                  className={`rail-hand ${isSelected ? 'is-active' : ''} ${newHandId === hand.id ? 'is-new' : ''}`}
                  onClick={() => onSelectChannel(`hand-${hand.id}`)}
                  aria-current={isSelected ? 'page' : undefined}
                  title={`${hand.name} · ${hand.title}`}
                >
                  <span className="rail-hand__face">
                    <BotFace bot={{ name: hand.name, tone: hand.tone, variant: hand.variant }} size={30} live state={state_} />
                    <i className={`presence ${state_ === 'idle' ? 'presence--on' : 'presence--busy'}`} />
                  </span>
                  <span className="rail-hand__text">
                    <strong>{hand.name}</strong>
                    <small>{state_ === 'thinking' ? 'Thinking…' : state_ === 'working' ? 'Working…' : hand.title}</small>
                  </span>
                </button>
              </li>
            );
          })
        )}
      </ul>

      <button type="button" className="rail-add" onClick={onHire}>
        <Icon name="plus" size={15} /> Hire a hand
      </button>

      <div className="rail-owner">
        <HumanFace size={30} label={ownerName === 'the owner' ? 'O' : ownerName} />
        <span>
          <strong>{ownerName}</strong>
          <small>Owner · you</small>
        </span>
      </div>
    </aside>
  );
}
