import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { BotFace, type Bot, type FaceState } from './art';

export interface LiveHandProps {
  bot: Bot;
  size?: number;
  /** Expression shown on the face. */
  state?: FaceState;
  /** One or more real lines the hand says when clicked. */
  lines: string[];
  /** Tilt in degrees for the head. */
  tilt?: number;
  className?: string;
  style?: CSSProperties;
  /** Show the name and title under the head. */
  caption?: boolean;
}

/**
 * A hand head with idle life, a hover lift with name + title, and a click
 * that pops the head and shows a speech bubble with a real line.
 */
export function LiveHand({ bot, size = 72, state = 'idle', lines, tilt = 0, className = '', style, caption = false }: LiveHandProps) {
  const [awake, setAwake] = useState(0);
  const [line, setLine] = useState<string | null>(null);
  const [bubble, setBubble] = useState(false);
  const timers = useRef<number[]>([]);
  const lineIndex = useRef(0);

  useEffect(() => {
    return () => {
      timers.current.forEach((id) => window.clearTimeout(id));
    };
  }, []);

  const wake = () => {
    timers.current.forEach((id) => window.clearTimeout(id));
    timers.current = [];
    const next = lines[lineIndex.current % lines.length];
    lineIndex.current += 1;
    setLine(next);
    setBubble(true);
    setAwake((n) => n + 1);
    timers.current.push(window.setTimeout(() => setBubble(false), 2800));
  };

  return (
    <span
      className={`live-hand ${awake ? 'is-awake' : ''} ${className}`}
      style={{ ...style, '--tilt': `${tilt}deg` } as CSSProperties}
      data-awake={awake}
    >
      <span className="live-hand__face">
        <button
          type="button"
          className="live-hand__btn"
          onClick={wake}
          aria-label={`Wake ${bot.first}, ${bot.title}`}
          title={`${bot.first} · ${bot.title}`}
        >
          <BotFace bot={bot} size={size} live state={state} />
        </button>
      </span>
      <span className="live-hand__tip" aria-hidden="true">
        {bot.first} <small>· {bot.title}</small>
      </span>
      <span className={`live-hand__bubble ${bubble ? 'is-on' : ''}`} role="status" aria-live="polite">
        {bubble && line ? (
          <>
            <strong>{bot.first}:</strong> {line}
          </>
        ) : null}
      </span>
      {caption ? (
        <span className="live-hand__caption">
          <strong>{bot.first}</strong>
          <small>{bot.title}</small>
        </span>
      ) : null}
    </span>
  );
}
