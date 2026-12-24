import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import type { ChatError, CompanyState, Draft, Hand, Message, ToolChip } from '../types';
import { firstName, formatDay, formatTime } from '../lib/format';
import { HandMarkdown } from '../lib/markdown';
import { useReducedMotion } from '../hooks';
import { BotFace, HumanFace, Icon, TypingDots } from './BotFace';

export interface ActiveRequest {
  id: string;
  channel: string;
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
  activeRequest,
  onSend,
  onStop,
  onOpenBoard,
  onOpenApproval,
  onOpenHire,
  onOpenSettings,
  onDismissError,
}: {
  state: CompanyState;
  channel: string;
  drafts: Draft[];
  errors: ChatError[];
  activeRequest: ActiveRequest | null;
  onSend: (text: string) => void;
  onStop: () => void;
  onOpenBoard: (jobId?: number) => void;
  onOpenApproval: (approvalId: number) => void;
  onOpenHire: () => void;
  onOpenSettings: () => void;
  onDismissError: (id: string) => void;
}) {
  const reduced = useReducedMotion();
  const [text, setText] = useState('');
  const feedRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);

  const handId = channel.startsWith('hand-') ? Number(channel.slice(5)) : null;
  const hand: Hand | undefined = handId !== null ? state.hands.find((h) => h.id === handId) : undefined;
  const channelMessages = useMemo(() => state.messages.filter((m) => m.channel === channel), [state.messages, channel]);
  const channelDrafts = drafts.filter((d) => d.channel === channel);
  const channelErrors = errors.filter((e) => e.channel === channel);
  const streaming = activeRequest !== null && activeRequest.channel === channel;
  const noKey = !state.settings.apiKey.trim() && !isLocal(state.settings.baseUrl);
  const title = channel === 'general' ? '# general' : hand ? `# ${firstName(hand.name)}` : '# channel';
  const subtitle =
    channel === 'general'
      ? state.hands.length === 0
        ? 'The whole company answers here once you hire a hand'
        : `The whole company · ${state.hands.length} ${state.hands.length === 1 ? 'hand' : 'hands'}`
      : hand
        ? `${hand.title} · ${hand.name}`
        : 'This hand is no longer on the team';

  // Reset the composer text when switching channels so a message cannot land in the wrong place.
  useEffect(() => {
    setText('');
  }, [channel]);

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
    if (!trimmed || activeRequest) return;
    onSend(trimmed);
    setText('');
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

  const mentionable: Hand[] = channel === 'general' ? state.hands : hand ? [hand] : [];
  const selectedHands = channel === 'general' ? mentionedIn(state.hands, text) : hand ? [hand] : [];
  const groupTalk = channel === 'general' && isGroupAddress(text);
  const targetLabel =
    channel === 'general'
      ? groupTalk
        ? 'Everyone in # general'
        : selectedHands.length > 0
          ? selectedHands.map((h) => h.name).join(', ')
          : state.hands.length > 0
            ? 'The room · the Chief of Staff answers by default'
            : 'No hands yet'
      : hand
        ? `${hand.name} · ${hand.title}`
        : 'This channel is empty';

  const placeholder = activeRequest
    ? `${drafts[0]?.handName ? firstName(drafts[0].handName) : 'The team'} is answering. Press Stop to interrupt.`
    : channel === 'general'
      ? state.hands.length > 1
        ? 'Message # general… Use @name or a button below to reach a hand'
        : 'Message # general…'
      : hand
        ? `Message ${firstName(hand.name)}…`
        : 'Message this channel…';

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
        ) : null}
      </header>

      {noKey && state.hands.length > 0 ? (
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
                      Ask the team for something, or name a hand with @ to reach them. Hands can name each other too, so the room keeps talking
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
            />
          ) : null,
        )}

        {channelDrafts.map((draft) => (
          <DraftRow key={`${draft.requestId}-${draft.handId}`} draft={draft} state={state} onOpenBoard={onOpenBoard} onOpenApproval={onOpenApproval} />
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
            <button type="button" className="icon-btn" aria-label="Dismiss error" onClick={() => onDismissError(err.id)}>
              <Icon name="close" size={14} />
            </button>
          </div>
        ))}
      </div>

      <div className="composer-dock">
        <div className="composer-target">
          <span className="composer-target__label">To</span>
          <span className="composer-target__value">
            {selectedHands.map((h) => (
              <i key={h.id} className={`composer-target__chip tone-${h.tone}`}>
                @{firstName(h.name)}
              </i>
            ))}
            {selectedHands.length === 0 || groupTalk ? <span>{targetLabel}</span> : null}
          </span>
          {mentionable.length > 0 ? (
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
          {activeRequest ? (
            <button type="button" className="composer__stop" onClick={onStop} aria-label="Stop the answer">
              <Icon name="stop" size={13} />
              <span>Stop</span>
            </button>
          ) : (
            <button
              type="submit"
              className="composer__send"
              disabled={!text.trim()}
              aria-label="Send message"
              title="Send message (Enter)"
            >
              <Icon name="arrow" size={15} />
            </button>
          )}
        </form>
      </div>
    </section>
  );
}

function ToolChips({
  tools,
  onOpenBoard,
  onOpenApproval,
}: {
  tools?: ToolChip[];
  onOpenBoard: (jobId?: number) => void;
  onOpenApproval: (approvalId: number) => void;
}) {
  if (!tools || tools.length === 0) return null;
  return (
    <div className="tool-chips">
      {tools.map((tool, index) => {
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
  );
}

function MessageRow({
  message,
  state,
  groupStart,
  showTime,
  onOpenBoard,
  onOpenApproval,
}: {
  message: Message;
  state: CompanyState;
  groupStart: boolean;
  showTime: boolean;
  onOpenBoard: (jobId?: number) => void;
  onOpenApproval: (approvalId: number) => void;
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
        <ToolChips tools={message.tools} onOpenBoard={onOpenBoard} onOpenApproval={onOpenApproval} />
      </div>
    </article>
  );
}

function DraftRow({
  draft,
  state,
  onOpenBoard,
  onOpenApproval,
}: {
  draft: Draft;
  state: CompanyState;
  onOpenBoard: (jobId?: number) => void;
  onOpenApproval: (approvalId: number) => void;
}) {
  const hand = state.hands.find((h) => h.id === draft.handId);
  const face = hand
    ? { name: hand.name, tone: hand.tone, variant: hand.variant }
    : { name: draft.handName, tone: 'orange' as const, variant: 0 };
  if (!draft.text && draft.tools.length === 0) {
    return (
      <div className="chat-typing msg-in" role="status">
        <BotFace bot={face} size={22} live state="thinking" />
        <span>{firstName(draft.handName)} is thinking</span>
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
          <time>{draft.text ? 'writing…' : 'working…'}</time>
        </div>
        <div className="bubble bubble--hand bubble--wide">
          {draft.text ? (
            <div className="bubble__text bubble__text--md">
              <HandMarkdown text={draft.text} />
              <i className="caret" aria-hidden="true" />
            </div>
          ) : (
            <p className="bubble__muted">Working on it…</p>
          )}
        </div>
        <ToolChips tools={draft.tools} onOpenBoard={onOpenBoard} onOpenApproval={onOpenApproval} />
      </div>
    </article>
  );
}
