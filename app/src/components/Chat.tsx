import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import type { ChatError, CompanyState, Draft, Hand, Message, SiteRequest, ToolChip } from '../types';
import { api } from '../lib/api';
import { firstName, formatDay, formatTime } from '../lib/format';
import { plainError } from '../lib/errors';
import { HandMarkdown } from '../lib/markdown';
import { useReducedMotion } from '../hooks';
import { BotFace, HumanFace, Icon, TypingDots } from './BotFace';

export interface ActiveRequest {
  id: string;
  channel: string;
}

const FAILURE_LINES = [
  'I could not finish that. Try again.',
  'I could not answer because the model is unreachable. Try again.',
  'I could not answer because the model sent an empty reply. Try again.',
  'I could not answer because the model did not reply in time. Try again.',
];

function isFailureLine(text: string): boolean {
  return FAILURE_LINES.includes(text.trim());
}

function isLocal(url: string): boolean {
  const lower = url.toLowerCase();
  return lower.includes('localhost') || lower.includes('127.0.0.1') || lower.includes('0.0.0.0');
}

function handHandles(hand: Hand): string[] {
  const full = hand.name.toLowerCase().replace(/\s+/g, '');
  const first = hand.name.split(/\s+/)[0]?.toLowerCase() ?? '';
  return [first, full, hand.position.toLowerCase(), hand.title.toLowerCase().replace(/\s+/g, '')];
}

function mentionedIn(hands: Hand[], text: string): Hand[] {
  const tokens = text
    .split(/\s+/)
    .filter((t) => t.startsWith('@'))
    .map((t) => t.replace(/^@+/, '').replace(/[^a-zA-Z0-9_-]+$/g, '').toLowerCase())
    .filter(Boolean);
  const picked: Hand[] = [];
  for (const token of tokens) {
    if (picked.some((p) => handHandles(p).includes(token))) continue;
    const found = hands.find((h) => handHandles(h).includes(token));
    if (found) picked.push(found);
  }
  return picked;
}

function isGroupAddress(text: string): boolean {
  const lower = text.toLowerCase();
  return ['everyone', 'everybody', 'you two', 'you all', 'all hands', 'whole team', 'introduce yourselves', 'introduce yourself', 'team?'].some((p) =>
    lower.includes(p),
  );
}

export function Chat({
  state,
  channel,
  drafts,
  errors,
  activeRequests,
  onSend,
  onStop,
  onState,
  notify,
  onOpenBoard,
  onOpenApproval,
  onOpenWorkspace,
  onOpenHire,
  onOpenSettings,
  onDismissError,
  siteRequests,
  onSiteHandled,
}: {
  state: CompanyState;
  channel: string;
  siteRequests: SiteRequest[];
  onSiteHandled: (requestId: string) => void;
  drafts: Draft[];
  errors: ChatError[];
  activeRequests: ActiveRequest[];
  onSend: (text: string, recipients?: number[]) => void;
  onStop: (channel: string) => void;
  onState: (state: CompanyState) => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
  onOpenBoard: (jobId?: number) => void;
  onOpenApproval: (approvalId: number) => void;
  onOpenWorkspace: (handId: number) => void;
  onOpenHire: () => void;
  onOpenSettings: () => void;
  onDismissError: (id: string) => void;
}) {
  const reduced = useReducedMotion();
  const [text, setText] = useState('');
  const [recipients, setRecipients] = useState<number[]>([]);
  const [clearing, setClearing] = useState(false);
  const [allowingId, setAllowingId] = useState<string | null>(null);
  const [steerNote, setSteerNote] = useState('');
  const feedRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const lastSentRef = useRef('');

  const handId = channel.startsWith('hand-') ? Number(channel.slice(5)) : null;
  const hand: Hand | undefined = handId !== null ? state.hands.find((h) => h.id === handId) : undefined;
  const channelRecord = state.channels?.find((c) => c.id === channel);
  const isHandDm = channelRecord?.kind === 'hand' || channel.startsWith('dm-');
  const isDirectHand = handId !== null;
  const isRoom = !isHandDm && !isDirectHand;
  const channelMessages = useMemo(() => state.messages.filter((m) => m.channel === channel), [state.messages, channel]);
  const channelDrafts = drafts.filter((d) => d.channel === channel);
  const channelErrors = errors.filter((e) => e.channel === channel);
  const channelSites = siteRequests.filter((r) => r.channel === channel);
  const activeHere = activeRequests.filter((r) => r.channel === channel);
  const streaming = activeHere.length > 0;
  const currentDraft = channelDrafts.length > 0 ? channelDrafts[channelDrafts.length - 1] : null;
  const queuedHere = channelDrafts.some((d) => d.queued);
  const currentHandName = currentDraft?.handName ?? (hand ? hand.name : '');
  const noKey = !state.settings.apiKey.trim() && !isLocal(state.settings.baseUrl);
  const title =
    channel === 'general'
      ? '# general'
      : isHandDm
        ? `# ${channelRecord?.name ?? 'hand chat'}`
        : hand
          ? `# ${firstName(hand.name)}`
          : channelRecord
            ? `# ${channelRecord.name}`
            : '# channel';
  const subtitle =
    channel === 'general'
      ? state.hands.length === 0
        ? 'The whole company answers here once you hire a hand'
        : `The whole company · ${state.hands.length} ${state.hands.length === 1 ? 'hand' : 'hands'}`
      : isHandDm
        ? 'Direct chat between hands · the owner can read every line'
        : hand
          ? `${hand.title} · ${hand.name}`
          : channelRecord
            ? `Channel · pick who answers with the recipient chips`
            : 'This hand is no longer on the team';

  // Reset the composer text and recipient picks when switching channels so a message cannot land in the wrong place.
  useEffect(() => {
    setText('');
    setRecipients([]);
    setSteerNote('');
  }, [channel]);

  // Clear the steering note once the turn ends.
  useEffect(() => {
    if (!streaming) setSteerNote('');
  }, [streaming]);

  // Follow new messages, streaming text and errors down the feed.
  const scrollKey = `${channel}|${channelMessages.length}|${channelDrafts.map((d) => d.text.length + d.tools.length).join(',')}|${channelErrors.length}`;
  useEffect(() => {
    const feed = feedRef.current;
    if (!feed) return;
    feed.scrollTo({ top: feed.scrollHeight, behavior: reduced ? 'auto' : 'smooth' });
  }, [scrollKey, reduced]);

  const grow = () => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 148)}px`;
  };

  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    const trimmed = text.trim();
    if (!trimmed || isHandDm || (isRoom && state.hands.length === 0)) return;
    const wasBusy = streaming;
    const busyHand = currentHandName;
    lastSentRef.current = trimmed;
    onSend(trimmed, isDirectHand ? undefined : recipients.length > 0 ? recipients : undefined);
    setText('');
    if (wasBusy) {
      setSteerNote(`Sent. ${busyHand ? firstName(busyHand) : 'The hand'} will read it at the next step.`);
    }
    requestAnimationFrame(() => {
      if (inputRef.current) {
        inputRef.current.style.height = 'auto';
        inputRef.current.focus();
      }
    });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
      if (event.metaKey || event.ctrlKey || !event.altKey) {
        event.preventDefault();
        submit();
      }
    }
  };

  const insertMention = (target: Hand) => {
    const token = `@${firstName(target.name)}`;
    setText((prev) => {
      if (prev.toLowerCase().includes(token.toLowerCase())) return prev;
      const trimmedEnd = prev.replace(/\s+$/, '');
      return trimmedEnd ? `${trimmedEnd} ${token} ` : `${token} `;
    });
    requestAnimationFrame(() => {
      inputRef.current?.focus();
      grow();
    });
  };

  const fillPrompt = (prompt: string) => {
    setText(prompt);
    requestAnimationFrame(() => {
      inputRef.current?.focus();
      grow();
    });
  };

  const toggleRecipient = (id: number) => {
    setRecipients((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
  };
  const allSelected = state.hands.length > 0 && state.hands.every((h) => recipients.includes(h.id));
  const toggleEveryone = () => {
    setRecipients(allSelected ? [] : state.hands.map((h) => h.id));
  };

  const allowSiteRequest = async (req: SiteRequest) => {
    if (allowingId) return;
    setAllowingId(req.requestId);
    try {
      const next = await api.allowPageSite(req.handId, req.channel, req.url);
      onState(next);
      onSiteHandled(req.requestId);
      notify('ok', `${req.host} allowed and opened by ${req.handName}`);
    } catch (err) {
      notify('error', plainError(err));
    } finally {
      setAllowingId(null);
    }
  };

  const clearChat = async () => {
    if (clearing) return;
    const ok = window.confirm('Clear this chat? The messages in it are removed. No hand is woken.');
    if (!ok) return;
    setClearing(true);
    try {
      const next = await api.clearChat(channel);
      onState(next);
      notify('info', 'Chat cleared. No hand was woken.');
    } catch (err) {
      notify('error', plainError(err));
    } finally {
      setClearing(false);
    }
  };

  const mentionable: Hand[] = isRoom ? state.hands : hand ? [hand] : [];
  const mentionedHands = isRoom ? mentionedIn(state.hands, text) : hand ? [hand] : [];
  const recipientHands = state.hands.filter((h) => recipients.includes(h.id));
  const selectedHands = isRoom
    ? [...recipientHands, ...mentionedHands.filter((m) => !recipientHands.some((r) => r.id === m.id))]
    : mentionedHands;
  const groupTalk = isRoom && isGroupAddress(text);
  const targetLabel = isRoom
    ? allSelected && recipients.length > 0
      ? 'Everyone here'
      : groupTalk
        ? 'Everyone here'
        : selectedHands.length > 0
          ? selectedHands.map((h) => h.name).join(', ')
          : state.hands.length > 0
            ? 'The room · the Chief of Staff answers by default'
            : 'No hands yet'
    : hand
      ? `${hand.name} · ${hand.title}`
      : 'This channel is empty';

  const placeholder = isHandDm
    ? 'Read-only: direct chat between hands'
    : streaming
      ? 'Type while they answer. They read it at their next step…'
      : channel === 'general'
        ? state.hands.length > 1
          ? 'Message # general… Use @name, the recipient chips or @everyone'
          : 'Message # general…'
        : hand
          ? `Message ${firstName(hand.name)}…`
          : channelRecord
            ? `Message # ${channelRecord.name}… Pick who answers below`
            : 'Message this channel…';

  // A failed turn leaves the owner's message in place. Offer one Retry button
  // on the plain failure line so the same message can be sent again.
  const retryTextByFailure = new Map<number, string>();
  let lastOwnerText = '';
  for (const message of channelMessages) {
    if (message.role === 'user') lastOwnerText = message.content;
    else if (isFailureLine(message.content) && lastOwnerText) retryTextByFailure.set(message.id, lastOwnerText);
  }
  const retryFor = (message: Message) => {
    const retryText = retryTextByFailure.get(message.id);
    if (!retryText) return undefined;
    return () => onSend(retryText, isDirectHand ? undefined : recipients.length > 0 ? recipients : undefined);
  };

  let lastDay = '';
  let prevMessage: Message | null = null;
  const rendered: Array<{ day?: string; message?: Message; groupStart?: boolean; showTime?: boolean }> = [];
  for (const message of channelMessages) {
    const day = formatDay(message.createdAt);
    if (day !== lastDay) {
      rendered.push({ day });
      lastDay = day;
      prevMessage = null;
    }
    const sameHand =
      prevMessage !== null &&
      prevMessage.role === 'hand' &&
      message.role === 'hand' &&
      prevMessage.handId === message.handId &&
      prevMessage.author === message.author;
    const gap = prevMessage ? message.createdAt - prevMessage.createdAt : 0;
    const groupStart = !sameHand;
    const showTime = groupStart || gap > 5 * 60 * 1000;
    rendered.push({ message, groupStart, showTime });
    prevMessage = message;
  }

  return (
    <section className="main-pane chat-pane" aria-label={`Channel ${title}`}>
      <header className="channel-head">
        <div className="channel-head__text">
          <strong>{title}</strong>
          <span>{subtitle}</span>
        </div>
        <div className="channel-head__actions">
          {streaming ? (
            <span className="chat-progress" role="status">
              <i className="chat-progress__dot" aria-hidden="true" />
              {queuedHere
                ? `${currentHandName ? firstName(currentHandName) : 'The hand'} is busy. Your message is queued.`
                : currentHandName
                  ? `${firstName(currentHandName)} is answering…`
                  : 'A hand is answering…'}
            </span>
          ) : null}
          {hand ? (
            <button
              type="button"
              className="btn btn--light btn--small"
              onClick={() => onOpenWorkspace(hand.id)}
              title={`Open ${hand.name}'s workspace`}
            >
              <Icon name="eye" size={12} /> Workspace
            </button>
          ) : null}
          {!isHandDm ? (
            <button
              type="button"
              className="btn btn--ghost btn--small"
              onClick={() => void clearChat()}
              disabled={clearing || channelMessages.length === 0}
              title="Empty the visible chat. No hand is woken."
            >
              <Icon name="trash" size={12} /> {clearing ? 'Clearing…' : 'Clear chat'}
            </button>
          ) : null}
        </div>
        {channel === 'general' ? (
          <div className="channel-head__faces" aria-hidden="true">
            {state.hands.slice(0, 3).map((h) => (
              <BotFace key={h.id} bot={{ name: h.name, tone: h.tone, variant: h.variant }} size={22} live />
            ))}
            {state.hands.length > 3 ? <span>+{state.hands.length - 3}</span> : null}
          </div>
        ) : hand ? (
          <div className={`channel-head__faces tone-${hand.tone}`} aria-hidden="true">
            <BotFace bot={{ name: hand.name, tone: hand.tone, variant: hand.variant }} size={24} live />
            <span>{hand.title}</span>
          </div>
        ) : isHandDm ? (
          <div className="channel-head__faces" aria-hidden="true">
            <Icon name="lock" size={14} />
            <span>Read only</span>
          </div>
        ) : null}
      </header>

      {noKey && state.hands.length > 0 && !isHandDm ? (
        <div className="inline-banner" role="status">
          <Icon name="alert" size={15} />
          <span>
            No model key yet. The hands cannot answer until you add a key in Settings.{' '}
            {isLocal(state.settings.baseUrl) ? '' : 'A local endpoint does not need one.'}
          </span>
          <button type="button" className="btn btn--light btn--small" onClick={onOpenSettings}>
            Open Settings
          </button>
        </div>
      ) : null}

      <div className="chat-feed" ref={feedRef} role="log" aria-live="polite" aria-relevant="additions text">
        {channelMessages.length === 0 && channelDrafts.length === 0 && channelErrors.length === 0 ? (
          <div className="empty-feed">
            {channel === 'general' ? (
              <>
                <div className="empty-feed__faces" aria-hidden="true">
                  {(state.hands.length ? state.hands.slice(0, 4) : []).map((h) => (
                    <BotFace key={h.id} bot={{ name: h.name, tone: h.tone, variant: h.variant }} size={40} live />
                  ))}
                </div>
                {state.hands.length === 0 ? (
                  <>
                    <strong>No hands yet</strong>
                    <p>Hire your first hand. It gets a face, a position, its own channel and a place on the board. Then ask for work here.</p>
                    <button type="button" className="btn btn--dark" onClick={onOpenHire}>
                      <Icon name="plus" size={15} /> Hire a hand
                    </button>
                  </>
                ) : (
                  <>
                    <strong>A room for the whole team</strong>
                    <p>
                      Ask the team for something, or pick hands with the recipient chips or @name. Hands can name each other too, so the room keeps talking
                      until the work is answered.
                    </p>
                    <div className="empty-feed__roster">
                      {state.hands.map((h) => (
                        <button
                          key={h.id}
                          type="button"
                          className={`empty-feed__hand tone-${h.tone}`}
                          onClick={() => insertMention(h)}
                        >
                          <BotFace bot={{ name: h.name, tone: h.tone, variant: h.variant }} size={24} live />
                          <span>
                            <b>{h.name}</b>
                            <small>{h.title}</small>
                          </span>
                        </button>
                      ))}
                    </div>
                    <div className="empty-feed__prompts">
                      <button type="button" className="prompt-chip" onClick={() => fillPrompt('Introduce yourselves.')}>
                        Introduce yourselves
                      </button>
                      <button type="button" className="prompt-chip" onClick={() => fillPrompt('Work your board.')}>
                        Work your board
                      </button>
                    </div>
                  </>
                )}
              </>
            ) : isHandDm ? (
              <div className="empty-feed__single">
                <Icon name="lock" size={28} />
                <strong>Direct chat between hands</strong>
                <p>This is a real chat record between two hands. The owner can read every line, so no secrets belong here.</p>
              </div>
            ) : hand ? (
              <div className={`empty-feed__single tone-${hand.tone}`}>
                <BotFace bot={{ name: hand.name, tone: hand.tone, variant: hand.variant }} size={56} live />
                <strong>{hand.name} is ready</strong>
                <p>
                  {hand.title} · hired {formatDay(hand.hiredAt)}. Ask for work, and {firstName(hand.name)} answers here, adds jobs to the board and asks for your sign-off before anything leaves Roster.
                </p>
                <ul className="empty-feed__duties">
                  {hand.duties.slice(0, 3).map((duty) => (
                    <li key={duty}>{duty}</li>
                  ))}
                </ul>
                <div className="empty-feed__prompts">
                  <button type="button" className="prompt-chip" onClick={() => fillPrompt('What should I work on first?')}>
                    Ask for work
                  </button>
                </div>
              </div>
            ) : channelRecord ? (
              <div className="empty-feed__single">
                <span className="rail-channel__hash" aria-hidden="true">#</span>
                <strong>#{channelRecord.name} is empty</strong>
                <p>Pick one or more hands with the recipient chips below, or use @Name or @everyone. Each addressed hand answers in order.</p>
                <div className="empty-feed__prompts">
                  <button type="button" className="prompt-chip" onClick={() => fillPrompt('Work your board.')}>
                    Work your board
                  </button>
                </div>
              </div>
            ) : (
              <>
                <strong>This hand is gone</strong>
                <p>Pick another channel on the left, or open the job board.</p>
                <button type="button" className="btn btn--light" onClick={() => onOpenBoard()}>
                  Open the job board
                </button>
              </>
            )}
          </div>
        ) : null}

        {rendered.map((item, index) =>
          item.day ? (
            <div className="day-divider" key={`day-${item.day}-${index}`}>
              <span>{item.day}</span>
            </div>
          ) : item.message ? (
            <MessageRow
              key={item.message.id}
              message={item.message}
              state={state}
              groupStart={item.groupStart ?? true}
              showTime={item.showTime ?? true}
              onOpenBoard={onOpenBoard}
              onOpenApproval={onOpenApproval}
              notify={notify}
              onRetry={retryFor(item.message)}
            />
          ) : null,
        )}

        {channelDrafts.map((draft) => (
          <DraftRow key={`${draft.requestId}-${draft.handId}`} draft={draft} state={state} onOpenBoard={onOpenBoard} onOpenApproval={onOpenApproval} notify={notify} />
        ))}

        {channelSites.map((req) => (
          <div className="site-request msg-in" key={req.requestId} role="group" aria-label={`Allow ${req.host}`}>
            <span className="site-request__icon" aria-hidden="true"><Icon name="shield" size={15} /></span>
            <div className="site-request__body">
              <strong>{req.handName} asks to open {req.host}</strong>
              <code title={req.url}>{req.url}</code>
              <p>The page stays closed until you allow the site. Allow adds it to your allowed sites and opens the page once.</p>
            </div>
            <button
              type="button"
              className="btn btn--dark btn--small"
              disabled={allowingId === req.requestId}
              onClick={() => void allowSiteRequest(req)}
            >
              <Icon name="shield" size={12} /> {allowingId === req.requestId ? 'Opening…' : 'Allow'}
            </button>
          </div>
        ))}

        {channelErrors.map((err) => (
          <div className="chat-error" key={err.id} role="alert">
            <span className="chat-error__icon">
              <Icon name="alert" size={16} />
            </span>
            <div className="chat-error__body">
              <strong>That message did not go through</strong>
              <p>{err.message}</p>
            </div>
            <div className="chat-error__actions">
              {err.text || lastSentRef.current ? (
                <button
                  type="button"
                  className="btn btn--light btn--small"
                  onClick={() => {
                    const retryText = err.text || lastSentRef.current;
                    onDismissError(err.id);
                    if (retryText) onSend(retryText, isDirectHand ? undefined : recipients.length > 0 ? recipients : undefined);
                  }}
                >
                  Retry
                </button>
              ) : null}
              <button type="button" className="icon-btn" aria-label="Dismiss error" onClick={() => onDismissError(err.id)}>
                <Icon name="close" size={14} />
              </button>
            </div>
          </div>
        ))}
      </div>

      {isHandDm ? (
        <div className="dm-readonly">
          <Icon name="lock" size={14} />
          <span>Direct chat between hands. The owner can read every line; only the two hands write here.</span>
        </div>
      ) : (
        <div className="composer-dock">
          {isRoom && state.hands.length > 0 ? (
            <div className="recipient-row" aria-label="Choose who answers">
              <span className="composer-target__label">Who answers</span>
              <div className="recipient-chips">
                {state.hands.map((h) => {
                  const on = recipients.includes(h.id);
                  return (
                    <button
                      key={h.id}
                      type="button"
                      className={`recipient-chip tone-${h.tone} ${on ? 'is-on' : ''}`}
                      aria-pressed={on}
                      onClick={() => toggleRecipient(h.id)}
                      title={`${h.name} · ${h.title}`}
                    >
                      {on ? <Icon name="check" size={10} strokeWidth={2.4} /> : null}
                      @{firstName(h.name)}
                    </button>
                  );
                })}
                <button
                  type="button"
                  className={`recipient-chip recipient-chip--all ${allSelected ? 'is-on' : ''}`}
                  aria-pressed={allSelected}
                  onClick={toggleEveryone}
                  title="Every hand answers in turn, up to four"
                >
                  {allSelected ? <Icon name="check" size={10} strokeWidth={2.4} /> : null}
                  Everyone
                </button>
              </div>
            </div>
          ) : null}
          <div className="composer-target">
            <span className="composer-target__label">To</span>
            <span className="composer-target__value">
              {recipientHands.map((h) => (
                <i key={`r-${h.id}`} className={`composer-target__chip tone-${h.tone}`}>
                  @{firstName(h.name)}
                </i>
              ))}
              {mentionedHands.filter((m) => !recipientHands.some((r) => r.id === m.id)).map((h) => (
                <i key={`m-${h.id}`} className={`composer-target__chip tone-${h.tone}`}>
                  @{firstName(h.name)}
                </i>
              ))}
              {selectedHands.length === 0 || groupTalk ? <span>{targetLabel}</span> : null}
              {selectedHands.length > 0 && allSelected && recipients.length > 0 ? <span> · everyone</span> : null}
            </span>
            {mentionable.length > 0 && !isDirectHand ? (
              <div className="composer-mentions" aria-label="Mention a hand">
                {mentionable.map((h) => (
                  <button
                    key={h.id}
                    type="button"
                    className={`mention-btn tone-${h.tone}`}
                    onClick={() => insertMention(h)}
                    title={`Mention ${h.name} · ${h.title}`}
                  >
                    @{firstName(h.name)}
                  </button>
                ))}
              </div>
            ) : null}
          </div>
          <form className={`composer ${streaming ? 'is-streaming' : ''}`} onSubmit={submit}>
            <textarea
              ref={inputRef}
              className="composer__input"
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                grow();
              }}
              onKeyDown={onKeyDown}
              placeholder={placeholder}
              rows={1}
              aria-label={placeholder}
              maxLength={6000}
            />
            <span className="composer__hint" aria-hidden="true">
              Enter ↵
            </span>
            {streaming ? (
              <button type="button" className="composer__stop" onClick={() => onStop(channel)} aria-label="Stop the answer">
                <Icon name="stop" size={13} />
                <span>Stop</span>
              </button>
            ) : null}
            <button
              type="submit"
              className="composer__send"
              disabled={!text.trim() || (isRoom && state.hands.length === 0)}
              aria-label="Send message"
              title={isRoom && state.hands.length === 0 ? 'Hire a hand first' : 'Send message (Enter)'}
            >
              <Icon name="arrow" size={15} />
            </button>
          </form>
          {streaming && steerNote ? (
            <p className="steer-note" role="status">
              <Icon name="check" size={11} strokeWidth={2.4} /> {steerNote}
            </p>
          ) : null}
        </div>
      )}
    </section>
  );
}

function sizeLabel(bytes?: number | null): string {
  if (bytes == null) return '';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function ToolChips({
  tools,
  folderPath,
  handId,
  onOpenBoard,
  onOpenApproval,
  notify,
}: {
  tools?: ToolChip[];
  folderPath?: string;
  handId?: number | null;
  onOpenBoard: (jobId?: number) => void;
  onOpenApproval: (approvalId: number) => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
}) {
  if (!tools || tools.length === 0) return null;
  const cards = tools.filter((tool) => tool.kind === 'file' || tool.kind === 'page');
  const chips = tools.filter((tool) => tool.kind !== 'file' && tool.kind !== 'page');
  return (
    <>
      {cards.length > 0 ? (
        <div className="tool-cards">
          {cards.map((tool, index) => {
            const canOpen = tool.kind === 'file' && Boolean(tool.path) && handId != null;
            const inner = (
              <>
                <span className="tool-card__icon" aria-hidden="true">
                  <Icon name={tool.kind === 'page' ? 'eye' : 'folder'} size={13} />
                </span>
                <span className="tool-card__text">
                  <strong>
                    {tool.label}
                    {tool.size != null ? <em className="tool-card__size"> · {sizeLabel(tool.size)}</em> : null}
                  </strong>
                  <code title={tool.path || folderPath}>{tool.path || folderPath || 'own machine folder'}</code>
                </span>
              </>
            );
            if (canOpen) {
              return (
                <button
                  type="button"
                  className={`tool-card tool-card--${tool.kind} tool-card--btn`}
                  key={`${tool.kind}-${tool.label}-${index}`}
                  title={`Open ${tool.path} in its folder`}
                  aria-label={`Open ${tool.label} in its folder`}
                  onClick={() => {
                    void api.openHandFile(handId as number, tool.path as string).catch((error) => notify('error', plainError(error)));
                  }}
                >
                  {inner}
                </button>
              );
            }
            return (
              <div className={`tool-card tool-card--${tool.kind}`} key={`${tool.kind}-${tool.label}-${index}`}>
                {inner}
              </div>
            );
          })}
        </div>
      ) : null}
      {chips.length > 0 ? (
        <div className="tool-chips">
          {chips.map((tool, index) => {
            const inner = (
              <>
                <Icon name="check" size={11} strokeWidth={2.4} />
                <span>{tool.label}</span>
              </>
            );
            const clickable = tool.id != null && (tool.kind === 'job' || tool.kind === 'approval');
            if (clickable) {
              const label = tool.kind === 'job' ? `Open job #${tool.id} on the board` : `Show approval #${tool.id}`;
              return (
                <button
                  key={`${tool.label}-${index}`}
                  type="button"
                  className="tool-chip tool-chip--btn"
                  title={label}
                  aria-label={label}
                  onClick={() => {
                    if (tool.kind === 'job') onOpenBoard(tool.id ?? undefined);
                    else onOpenApproval(tool.id as number);
                  }}
                >
                  {inner}
                </button>
              );
            }
            return (
              <span className="tool-chip" key={`${tool.label}-${index}`}>
                {inner}
              </span>
            );
          })}
        </div>
      ) : null}
    </>
  );
}

function MessageRow({
  message,
  state,
  groupStart,
  showTime,
  onOpenBoard,
  onOpenApproval,
  notify,
  onRetry,
}: {
  message: Message;
  state: CompanyState;
  groupStart: boolean;
  showTime: boolean;
  onOpenBoard: (jobId?: number) => void;
  onOpenApproval: (approvalId: number) => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
  onRetry?: () => void;
}) {
  const isUser = message.role === 'user';
  const hand = isUser ? undefined : state.hands.find((h) => h.id === message.handId);
  const face = hand ? { name: hand.name, tone: hand.tone, variant: hand.variant } : null;
  if (isUser) {
    return (
      <article className="chat-msg chat-msg--user msg-in">
        <HumanFace size={30} label={state.company.ownerName?.trim() || 'O'} />
        <div className="chat-msg__body">
          <div className="chat-msg__meta">
            <strong>{state.company.ownerName?.trim() || 'the owner'}</strong>
            <span>You</span>
            {showTime ? <time dateTime={new Date(message.createdAt).toISOString()}>{formatTime(message.createdAt)}</time> : null}
          </div>
          <div className="bubble bubble--user">{message.content}</div>
        </div>
      </article>
    );
  }
  const tone = hand?.tone ?? 'orange';
  const title = hand?.title ?? 'Hand';
  return (
    <article className={`chat-msg chat-msg--hand tone-${tone} ${groupStart ? 'msg-in' : 'chat-msg--cont'}`}>
      {groupStart ? (
        face ? (
          <BotFace bot={face} size={30} live />
        ) : (
          <span className="human-face">
            <span>?</span>
          </span>
        )
      ) : (
        <span className="chat-msg__spacer" aria-hidden="true" />
      )}
      <div className="chat-msg__body">
        {groupStart ? (
          <div className="chat-msg__meta">
            <strong className="chat-msg__name">{hand?.name ?? message.author}</strong>
            <span className="chat-msg__role">{title}</span>
            {showTime ? <time dateTime={new Date(message.createdAt).toISOString()}>{formatTime(message.createdAt)}</time> : null}
          </div>
        ) : null}
        <div className="bubble bubble--hand">
          <HandMarkdown text={message.content} />
        </div>
        {onRetry ? (
          <div className="chat-msg__retry">
            <button type="button" className="btn btn--ghost btn--small" onClick={onRetry}>
              <Icon name="arrow" size={12} /> Try again
            </button>
          </div>
        ) : null}
        <ToolChips tools={message.tools} handId={message.handId} folderPath={state.machines?.find((m) => m.handId === message.handId)?.path} onOpenBoard={onOpenBoard} onOpenApproval={onOpenApproval} notify={notify} />
      </div>
    </article>
  );
}

function DraftRow({
  draft,
  state,
  onOpenBoard,
  onOpenApproval,
  notify,
}: {
  draft: Draft;
  state: CompanyState;
  onOpenBoard: (jobId?: number) => void;
  onOpenApproval: (approvalId: number) => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
}) {
  const hand = state.hands.find((h) => h.id === draft.handId);
  const face = hand
    ? { name: hand.name, tone: hand.tone, variant: hand.variant }
    : { name: draft.handName, tone: 'orange' as const, variant: 0 };
  if (draft.queued && !draft.text && draft.tools.length === 0) {
    return (
      <div className="chat-typing msg-in" role="status">
        <BotFace bot={face} size={22} live state="thinking" />
        <span>{firstName(draft.handName)} is busy. Your message is queued and will be answered when the current turn ends.</span>
      </div>
    );
  }
  if (!draft.text && draft.tools.length === 0) {
    return (
      <div className="chat-typing msg-in" role="status">
        <BotFace bot={face} size={22} live state="thinking" />
        <span>{firstName(draft.handName)} {draft.stillThinking ? 'is still thinking' : 'is thinking'}</span>
        <TypingDots />
      </div>
    );
  }
  return (
    <article className={`chat-msg chat-msg--hand tone-${hand?.tone ?? 'orange'} msg-in`} aria-busy="true">
      <BotFace bot={face} size={30} live state={draft.text ? 'working' : 'thinking'} />
      <div className="chat-msg__body">
        <div className="chat-msg__meta">
          <strong className="chat-msg__name">{draft.handName}</strong>
          <span className="chat-msg__role">{hand?.title ?? 'Hand'}</span>
          <time>{draft.text ? 'writing…' : draft.stillThinking ? 'still thinking…' : 'working…'}</time>
        </div>
        <div className="bubble bubble--hand bubble--wide">
          {draft.text ? (
            <div className="bubble__text bubble__text--md">
              <HandMarkdown text={draft.text} />
              <i className="caret" aria-hidden="true" />
            </div>
          ) : (
            <p className="bubble__muted">{draft.stillThinking ? 'Still thinking…' : 'Working on it…'}</p>
          )}
        </div>
        <ToolChips tools={draft.tools} handId={draft.handId} folderPath={state.machines?.find((m) => m.handId === draft.handId)?.path} onOpenBoard={onOpenBoard} onOpenApproval={onOpenApproval} notify={notify} />
      </div>
    </article>
  );
}
