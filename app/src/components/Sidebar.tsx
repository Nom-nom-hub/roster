import { useEffect, useRef, useState, type FormEvent } from 'react';
import type { CompanyState, Draft, FaceState } from '../types';
import { api } from '../lib/api';
import { initial } from '../lib/format';
import { plainError as plainErrorText } from '../lib/errors';
import { BotFace, HumanFace, Icon } from './BotFace';

export function Sidebar({
  state,
  view,
  channel,
  drafts,
  newHandId,
  onChat,
  onBoard,
  onWorkspace,
  onOrg,
  onMachines,
  onRecords,
  onAudit,
  onHandbook,
  onBuild,
  onSelectChannel,
  onHire,
  onState,
  notify,
}: {
  state: CompanyState;
  view: 'chat' | 'board' | 'audit' | 'records' | 'workspace' | 'org' | 'machines' | 'build';
  channel: string;
  drafts: Draft[];
  newHandId: number | null;
  onChat: () => void;
  onBoard: () => void;
  onWorkspace: () => void;
  onOrg: () => void;
  onMachines: () => void;
  onRecords: () => void;
  onAudit: () => void;
  onHandbook: () => void;
  onBuild: () => void;
  onSelectChannel: (channel: string) => void;
  onHire: () => void;
  onState: (state: CompanyState) => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
}) {
  const ownerName = state.company.ownerName?.trim() || 'the owner';
  const activeJobs = state.jobs.filter((j) => !j.archived && (j.status === 'open' || j.status === 'doing' || j.status === 'waiting')).length;
  const pending = state.approvals.filter((a) => a.status === 'pending').length;
  const recordCount =
    (state.sales?.contacts.length ?? 0) +
    (state.sales?.deals.length ?? 0) +
    (state.support?.tickets.length ?? 0) +
    (state.support?.refunds.length ?? 0) +
    (state.finance?.spend.length ?? 0) +
    (state.finance?.invoices.length ?? 0) +
    (state.ops?.suppliers.length ?? 0) +
    (state.ops?.orders.length ?? 0) +
    (state.ops?.schedules.length ?? 0);

  const [adding, setAdding] = useState(false);
  const [newName, setNewName] = useState('');
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameText, setRenameText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const railRef = useRef<HTMLElement>(null);

  const channels = [...(state.channels ?? [])].sort((a, b) => a.position - b.position || a.createdAt - b.createdAt || a.id.localeCompare(b.id));
  const customChannels = channels.filter((c) => c.kind === 'channel' && c.id !== 'general');
  const general = channels.find((c) => c.id === 'general');
  const handChats = channels.filter((c) => c.kind === 'hand');

  const plainError = (err: unknown) => plainErrorText(err);

  useEffect(() => {
    if (!menuFor) return;
    const onPointer = (event: MouseEvent) => {
      if (!railRef.current?.contains(event.target as Node)) setMenuFor(null);
    };
    document.addEventListener('mousedown', onPointer);
    const menus = Array.from(railRef.current?.querySelectorAll<HTMLElement>('[data-menu]') ?? []);
    const active = menus.find((menu) => menu.dataset.menu === menuFor);
    active?.querySelector<HTMLButtonElement>('[role="menuitem"]:not(:disabled)')?.focus();
    return () => document.removeEventListener('mousedown', onPointer);
  }, [menuFor]);

  const closeMenu = (id?: string) => {
    setMenuFor(null);
    if (id) {
      window.setTimeout(() => {
        railRef.current?.querySelector<HTMLButtonElement>(`[data-menu-toggle="${id}"]`)?.focus();
      }, 0);
    }
  };

  const openMenu = (id: string) => {
    if (menuFor === id) {
      setMenuFor(null);
      return;
    }
    setMenuFor(id);
  };

  const faceState = (handId: number): FaceState => {
    const draft = drafts.find((d) => d.handId === handId);
    if (!draft) return 'idle';
    return draft.text ? 'working' : 'thinking';
  };

  const addChannel = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || !newName.trim()) return;
    setBusy(true);
    setError(null);
    try {
      const next = await api.addChannel(newName);
      onState(next);
      const added = next.channels.find((c) => c.name.toLowerCase() === newName.trim().replace(/^#+/, '').trim().toLowerCase());
      setNewName('');
      setAdding(false);
      if (added) onSelectChannel(added.id);
      notify('ok', 'Channel added');
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  const saveRename = async (id: string) => {
    if (busy || !renameText.trim()) return;
    setBusy(true);
    setError(null);
    try {
      const next = await api.renameChannel(id, renameText);
      onState(next);
      setRenamingId(null);
      setRenameText('');
      notify('ok', 'Channel renamed');
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  const removeChannel = async (id: string, name: string) => {
    if (busy) return;
    setMenuFor(null);
    const ok = window.confirm(`Delete channel #${name}? The messages in it are removed.`);
    if (!ok) return;
    setBusy(true);
    setError(null);
    try {
      const next = await api.deleteChannel(id);
      onState(next);
      if (channel === id) onSelectChannel('general');
      notify('info', `Channel #${name} deleted`);
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  const clearChat = async (id: string, name: string) => {
    if (busy) return;
    setMenuFor(null);
    const ok = window.confirm(`Clear chat with ${name}? The messages in it are removed. No hand is woken.`);
    if (!ok) return;
    setBusy(true);
    setError(null);
    try {
      const next = await api.clearChat(id);
      onState(next);
      notify('info', 'Chat cleared. No hand was woken.');
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  const removeChat = async (id: string, name: string, kind: string) => {
    if (busy) return;
    setMenuFor(null);
    const keeps = kind === 'hand' ? 'The hands stay.' : 'The hand stays.';
    const ok = window.confirm(`Delete chat ${name}? The messages in it are removed. ${keeps}`);
    if (!ok) return;
    setBusy(true);
    setError(null);
    try {
      const next = await api.deleteChat(id);
      onState(next);
      if (channel === id) onSelectChannel('general');
      notify('info', `Chat ${name} deleted`);
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  const openHand = async (handId: number) => {
    const id = `hand-${handId}`;
    if (channels.some((c) => c.id === id)) {
      onSelectChannel(id);
      return;
    }
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const next = await api.startHandChat(handId);
      onState(next);
      onSelectChannel(id);
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  const moveChannel = async (id: string, direction: -1 | 1) => {
    if (busy) return;
    const ids = customChannels.map((c) => c.id);
    const index = ids.indexOf(id);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= ids.length) return;
    [ids[index], ids[target]] = [ids[target], ids[index]];
    // Keep every existing channel in the order: general, custom channels, then direct and hand chats.
    const fullOrder = ['general', ...ids, ...channels.filter((c) => c.kind !== 'channel').map((c) => c.id)];
    const complete = [...fullOrder, ...channels.map((c) => c.id).filter((cid) => !fullOrder.includes(cid))];
    setBusy(true);
    setError(null);
    try {
      const next = await api.reorderChannels(complete);
      onState(next);
    } catch (err) {
      setError(plainError(err));
    } finally {
      setBusy(false);
    }
  };

  const menuItems = (id: string, label: string) => {
    const idx = customChannels.findIndex((c) => c.id === id);
    return (
    <div className="rail-menu" role="menu" aria-label={label} data-menu={id}>
      {idx >= 0 ? (
        <>
          <button
            type="button"
            role="menuitem"
            className="rail-menu__item"
            disabled={busy || idx === 0}
            onClick={() => { setMenuFor(null); void moveChannel(id, -1); }}
          >
            Move up
          </button>
          <button
            type="button"
            role="menuitem"
            className="rail-menu__item"
            disabled={busy || idx === customChannels.length - 1}
            onClick={() => { setMenuFor(null); void moveChannel(id, 1); }}
          >
            Move down
          </button>
        </>
      ) : null}
      <button
        type="button"
        role="menuitem"
        className="rail-menu__item"
        onClick={() => {
          setMenuFor(null);
          setRenamingId(id);
          setRenameText(channels.find((c) => c.id === id)?.name ?? '');
          setError(null);
        }}
      >
        Rename
      </button>
      <button
        type="button"
        role="menuitem"
        className="rail-menu__item rail-menu__item--danger"
        onClick={() => {
          const target = channels.find((c) => c.id === id);
          if (target) void removeChannel(id, target.name);
        }}
      >
        Delete
      </button>
    </div>
    );
  };

  const toggleButton = (id: string, label: string) => (
    <button
      type="button"
      className="rail-menu-btn"
      data-menu-toggle={id}
      title={`Actions for ${label}`}
      aria-label={`Actions for ${label}`}
      aria-haspopup="menu"
      aria-expanded={menuFor === id}
      onClick={(e) => {
        e.stopPropagation();
        openMenu(id);
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && menuFor === id) {
          e.stopPropagation();
          closeMenu(id);
        }
      }}
    >
      <span aria-hidden="true">⋯</span>
    </button>
  );

  return (
    <aside
      className="rail"
      aria-label="Company navigation"
      ref={railRef}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        if (menuFor !== null) {
          event.stopPropagation();
          closeMenu(menuFor);
          return;
        }
        if (adding || renamingId !== null) {
          event.stopPropagation();
          setAdding(false);
          setNewName('');
          setRenamingId(null);
          setRenameText('');
          setError(null);
        }
      }}
    >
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
          {pending > 0 ? <i className="nav-badge nav-badge--accent">{pending}</i> : null}
        </button>
        <button type="button" className={`rail-nav__item ${view === 'board' ? 'is-active' : ''}`} onClick={onBoard} aria-current={view === 'board' ? 'page' : undefined}>
          <Icon name="board" size={16} />
          <span>Job board</span>
          {activeJobs > 0 ? <i className="nav-badge">{activeJobs}</i> : null}
        </button>
        <button type="button" className={`rail-nav__item ${view === 'workspace' ? 'is-active' : ''}`} onClick={onWorkspace} aria-current={view === 'workspace' ? 'page' : undefined}>
          <Icon name="eye" size={16} />
          <span>Workspace</span>
          {(state.playbooks?.length ?? 0) > 0 ? <i className="nav-badge">{state.playbooks!.length}</i> : null}
        </button>
        <button type="button" className={`rail-nav__item ${view === 'org' ? 'is-active' : ''}`} onClick={onOrg} aria-current={view === 'org' ? 'page' : undefined}>
          <Icon name="tree" size={16} />
          <span>Org chart</span>
        </button>
        <button type="button" className={`rail-nav__item ${view === 'machines' ? 'is-active' : ''}`} onClick={onMachines} aria-current={view === 'machines' ? 'page' : undefined}>
          <Icon name="server" size={16} />
          <span>Machines</span>
          {state.hands.length > 0 ? <i className="nav-badge">{state.hands.length}</i> : null}
        </button>
        <button type="button" className={`rail-nav__item ${view === 'records' ? 'is-active' : ''}`} onClick={onRecords} aria-current={view === 'records' ? 'page' : undefined}>
          <Icon name="folder" size={16} />
          <span>Records</span>
          {recordCount > 0 ? <i className="nav-badge">{recordCount}</i> : null}
        </button>
        <button type="button" className={`rail-nav__item ${view === 'audit' ? 'is-active' : ''}`} onClick={onAudit} aria-current={view === 'audit' ? 'page' : undefined}>
          <Icon name="shield" size={16} />
          <span>Audit</span>
          {(state.audit?.length ?? 0) > 0 ? <i className="nav-badge">{state.audit.length}</i> : null}
        </button>
        <button type="button" className="rail-nav__item" onClick={onHandbook} title="Open the handbook in the side panel">
          <Icon name="book" size={16} />
          <span>Handbook</span>
          <i className="nav-badge">{state.rules.length}</i>
        </button>
        <button type="button" className={`rail-nav__item ${view === 'build' ? 'is-active' : ''}`} onClick={onBuild} aria-current={view === 'build' ? 'page' : undefined}>
          <Icon name="check" size={16} />
          <span>What this build does</span>
        </button>
      </nav>

      <div className="rail-label rail-label--channels">
        <span>Channels</span>
        <button
          type="button"
          className="rail-mini-btn"
          title="Add a channel"
          aria-label="Add a channel"
          onClick={() => { setAdding((v) => !v); setError(null); }}
        >
          <Icon name={adding ? 'close' : 'plus'} size={12} />
        </button>
      </div>

      {adding ? (
        <form className="rail-add-channel" onSubmit={addChannel}>
          <input
            className="field__input field__input--tiny"
            value={newName}
            onChange={(e) => { setNewName(e.target.value); setError(null); }}
            placeholder="channel-name"
            aria-label="New channel name"
            maxLength={40}
            autoFocus
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.stopPropagation();
                setAdding(false);
                setNewName('');
                setError(null);
              }
            }}
          />
          <button type="submit" className="btn btn--dark btn--small" disabled={busy || !newName.trim()}>
            {busy ? '…' : 'Add'}
          </button>
        </form>
      ) : null}
      {error ? <p className="rail-error" role="alert">{error}</p> : null}

      <div className="rail-channels">
        {[general ?? { id: 'general', name: 'general', kind: 'channel', handIds: [], position: 0, createdAt: 0 }, ...customChannels].map((c) => {
          const isActive = view === 'chat' && channel === c.id;
          const renaming = renamingId === c.id;
          const label = `#${c.name}`;
          return (
            <div key={c.id} className={`rail-channel-row ${isActive ? 'is-active' : ''}`}>
              {renaming ? (
                <form className="rail-rename" onSubmit={(e) => { e.preventDefault(); void saveRename(c.id); }}>
                  <input
                    className="field__input field__input--tiny"
                    value={renameText}
                    onChange={(e) => { setRenameText(e.target.value); setError(null); }}
                    aria-label={`New name for ${c.name}`}
                    maxLength={40}
                    autoFocus
                    onKeyDown={(e) => {
                      if (e.key === 'Escape') {
                        e.stopPropagation();
                        setRenamingId(null);
                        setRenameText('');
                      }
                    }}
                  />
                  <button type="submit" className="btn btn--dark btn--small" disabled={busy || !renameText.trim()}>Save</button>
                  <button type="button" className="btn btn--ghost btn--small" disabled={busy} onClick={() => { setRenamingId(null); setRenameText(''); }}>Cancel</button>
                </form>
              ) : (
                <>
                  <button
                    type="button"
                    className={`rail-channel ${isActive ? 'is-active' : ''}`}
                    onClick={() => onSelectChannel(c.id)}
                    aria-current={isActive ? 'page' : undefined}
                  >
                    <span className="rail-channel__hash" aria-hidden="true">#</span>
                    <span className="rail-channel__name">{c.name}</span>
                    {c.id === 'general' ? <small>{state.hands.length > 1 ? 'team' : ''}</small> : null}
                  </button>
                  {toggleButton(c.id, label)}
                  {menuFor === c.id ? menuItems(c.id, `Actions for ${label}`) : null}
                </>
              )}
            </div>
          );
        })}
      </div>

      {handChats.length > 0 ? (
        <>
          <div className="rail-label rail-label--hands">
            <span>Hand chats</span>
            <span className="rail-label__count">{handChats.length}</span>
          </div>
          <div className="rail-channels">
            {handChats.map((c) => {
              const isActive = view === 'chat' && channel === c.id;
              return (
                <div key={c.id} className={`rail-channel-row ${isActive ? 'is-active' : ''}`}>
                  <button
                    type="button"
                    className={`rail-channel ${isActive ? 'is-active' : ''}`}
                    onClick={() => onSelectChannel(c.id)}
                    aria-current={isActive ? 'page' : undefined}
                    title="Direct chat between two hands. You can read every line."
                  >
                    <span className="rail-channel__hash" aria-hidden="true">
                      <Icon name="lock" size={11} />
                    </span>
                    <span className="rail-channel__name">{c.name}</span>
                    <small>read</small>
                  </button>
                  {toggleButton(`dm:${c.id}`, c.name)}
                  {menuFor === `dm:${c.id}` ? (
                    <div className="rail-menu" role="menu" aria-label={`Actions for chat ${c.name}`} data-menu={`dm:${c.id}`}>
                      <button type="button" role="menuitem" className="rail-menu__item" onClick={() => { setMenuFor(null); void clearChat(c.id, c.name); }}>Clear chat</button>
                      <button type="button" role="menuitem" className="rail-menu__item rail-menu__item--danger" onClick={() => { setMenuFor(null); void removeChat(c.id, c.name, c.kind); }}>Delete chat</button>
                    </div>
                  ) : null}
                </div>
              );
            })}
          </div>
        </>
      ) : null}

      <div className="rail-label rail-label--hands">
        <span>Hands · direct chat</span>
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
            const chatId = `hand-${hand.id}`;
            const chat = channels.find((c) => c.id === chatId);
            return (
              <li key={hand.id} className="rail-hand-row">
                <button
                  type="button"
                  className={`rail-hand ${isSelected ? 'is-active' : ''} ${newHandId === hand.id ? 'is-new' : ''}`}
                  onClick={() => void openHand(hand.id)}
                  aria-current={isSelected ? 'page' : undefined}
                  title={`${hand.name} · ${hand.title} · open a direct chat`}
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
                {chat ? toggleButton(chatId, `chat with ${hand.name}`) : null}
                {chat && menuFor === chatId ? (
                  <div className="rail-menu" role="menu" aria-label={`Actions for chat with ${hand.name}`} data-menu={chatId}>
                    <button type="button" role="menuitem" className="rail-menu__item" onClick={() => { setMenuFor(null); void clearChat(chatId, hand.name); }}>Clear chat</button>
                    <button type="button" role="menuitem" className="rail-menu__item rail-menu__item--danger" onClick={() => { setMenuFor(null); void removeChat(chatId, hand.name, chat.kind); }}>Delete chat</button>
                  </div>
                ) : null}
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
