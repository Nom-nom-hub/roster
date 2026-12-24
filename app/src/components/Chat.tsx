import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import type { ChatError, CompanyState, Draft, Hand, Message } from '../types';
import { firstName, formatDay, formatTime } from '../lib/format';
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

export function Chat({
  state,
  channel,
  drafts,
  errors,
  activeRequest,
  onSend,
  onStop,
  onOpenBoard,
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
  onOpenBoard: () => void;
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

  const placeholder = activeRequest
    ? `${drafts[0]?.handName ? firstName(drafts[0].handName) : 'The team'} is answering. Press Stop to interrupt.`
    : channel === 'general'
      ? state.hands.length > 1
        ? 'Message # general… Use @name to reach one hand'
        : 'Message # general…'
      : hand
        ? `Message ${firstName(hand.name)}…`
        : 'Message this channel…';

  let lastDay = '';
  const rendered: Array<{ day?: string; message?: Message }> = [];
  for (const message of channelMessages) {
    const day = formatDay(message.createdAt);
    if (day !== lastDay) {
      rendered.push({ day });
      lastDay = day;
    }
    rendered.push({ message });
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
          <div className="channel-head__faces" aria-hidden="true">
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
                    <strong>No messages in # general yet</strong>
                    <p>
                      Ask the team for something. {state.hands.some((h) => h.position === 'chief-of-staff') ? 'The Chief of Staff answers by default.' : 'Your first hand answers by default.'}{' '}
                      Mention a hand to reach them, like <button type="button" className="mention mention--btn" onClick={() => { setText(`@${firstName(state.hands[0].name)} `); inputRef.current?.focus(); }}>@{firstName(state.hands[0].name)}</button>.
                    </p>
                  </>
                )}
              </>
            ) : hand ? (
              <>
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
              </>
            ) : (
              <>
                <strong>This hand is gone</strong>
                <p>Pick another channel on the left, or open the job board.</p>
                <button type="button" className="btn btn--light" onClick={onOpenBoard}>
                  Open the job board
                </button>
              </>
            )}
          </div>
        ) : null}

        {rendered.map((item) =>
          item.day ? (
            <div className="day-divider" key={`day-${item.day}-${item.message?.id ?? ''}`}>
              <span>{item.day}</span>
            </div>
          ) : item.message ? (
            <MessageRow key={item.message.id} message={item.message} state={state} />
          ) : null,
        )}

        {channelDrafts.map((draft) => (
          <DraftRow key={`${draft.requestId}-${draft.handId}`} draft={draft} state={state} />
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
    </section>
  );
}

function MessageRow({ message, state }: { message: Message; state: CompanyState }) {
  const isUser = message.role === 'user';
  const hand = isUser ? undefined : state.hands.find((h) => h.id === message.handId);
  const face = hand ? { name: hand.name, tone: hand.tone, variant: hand.variant } : null;
  return (
    <article className={`chat-msg ${isUser ? 'chat-msg--user' : ''} msg-in`}>
      {isUser ? <HumanFace size={30} /> : face ? <BotFace bot={face} size={30} live /> : <span className="human-face"><span>?</span></span>}
      <div className="chat-msg__body">
        <div className="chat-msg__meta">
          <strong>{isUser ? 'Teck' : message.author}</strong>
          <span>{isUser ? 'You' : hand?.title ?? 'Hand'}</span>
          <time dateTime={new Date(message.createdAt).toISOString()}>{formatTime(message.createdAt)}</time>
        </div>
        <div className={`bubble ${isUser ? 'bubble--user' : ''}`}>{message.content}</div>
      </div>
    </article>
  );
}

function DraftRow({ draft, state }: { draft: Draft; state: CompanyState }) {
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
    <article className="chat-msg msg-in" aria-busy="true">
      <BotFace bot={face} size={30} live state={draft.text ? 'working' : 'thinking'} />
      <div className="chat-msg__body">
        <div className="chat-msg__meta">
          <strong>{draft.handName}</strong>
          <span>{hand?.title ?? 'Hand'}</span>
          <time>{draft.text ? 'writing…' : 'working…'}</time>
        </div>
        <div className="bubble bubble--wide">
          {draft.tools.map((tool, index) => (
            <div className="tool-note" key={`${tool}-${index}`}>
              <Icon name="check" size={12} strokeWidth={2.4} /> {tool}
            </div>
          ))}
          {draft.text ? (
            <p className="bubble__text">
              {draft.text}
              <i className="caret" aria-hidden="true" />
            </p>
          ) : (
            <p className="bubble__muted">Working on it…</p>
          )}
        </div>
      </div>
    </article>
  );
}
