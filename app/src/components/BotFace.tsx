import type { CSSProperties, ReactNode } from 'react';
import type { FaceState, Tone } from '../types';

export interface FaceSpec {
  name: string;
  tone: Tone;
  variant: number;
}

function seedHash(input: string): number {
  let hash = 0;
  for (let i = 0; i < input.length; i += 1) hash = (hash * 31 + input.charCodeAt(i)) | 0;
  return Math.abs(hash);
}

/** Pastel hand face. Blinks, bobs and glances when live; shows thinking, working and happy states. */
export function BotFace({
  bot,
  size = 36,
  className = '',
  style,
  live = false,
  state = 'idle',
  seed,
}: {
  bot: FaceSpec;
  size?: number;
  className?: string;
  style?: CSSProperties;
  live?: boolean;
  state?: FaceState;
  seed?: string;
}) {
  const h = seedHash(seed ?? bot.name);
  const life = live
    ? ({
        '--blink-dur': `${(4.6 + (h % 23) / 10).toFixed(1)}s`,
        '--blink-delay': `-${((h >> 3) % 60) / 10}s`,
        '--bob-dur': `${(4.2 + ((h >> 5) % 19) / 10).toFixed(1)}s`,
        '--bob-delay': `-${((h >> 7) % 45) / 10}s`,
        '--glance-dur': `${(7 + ((h >> 9) % 33) / 10).toFixed(1)}s`,
        '--glance-delay': `-${((h >> 11) % 70) / 10}s`,
      } as CSSProperties)
    : undefined;
  const stateClass = state === 'idle' ? '' : `bot-face--${state}`;
  return (
    <span
      className={`bot-face tone-${bot.tone} variant-${bot.variant} ${live ? 'is-live' : ''} ${stateClass} ${className}`}
      style={{ ...life, ...style, fontSize: `${size}px`, width: `${size}px`, height: `${size}px` }}
      aria-hidden="true"
    >
      <span className="bot-face__eyes">
        <span className="bot-face__eye bot-face__eye--left" />
        <span className="bot-face__eye bot-face__eye--right" />
      </span>
      <span className="bot-face__mouth" />
    </span>
  );
}

export function HumanFace({ size = 30, label = '', tone = 'sand' }: { size?: number; label?: string; tone?: 'sand' | 'ink' }) {
  return (
    <span
      className={`human-face human-face--${tone}`}
      style={{ fontSize: `${size}px`, width: `${size}px`, height: `${size}px` }}
      aria-hidden="true"
    >
      <span>{(label.trim().slice(0, 1) || 'O').toUpperCase()}</span>
    </span>
  );
}

export function RosterMark({ size = 28 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true" focusable="false">
      <rect width="64" height="64" rx="19" fill="#f4f2ee" />
      <circle cx="24" cy="27" r="11.5" fill="#ff7a52" />
      <circle cx="42" cy="37" r="11.5" fill="#a78cf2" />
      <circle cx="27" cy="29" r="2.1" fill="#0b0b0d" />
      <circle cx="20.5" cy="29" r="2.1" fill="#0b0b0d" />
      <circle cx="44.5" cy="39" r="2.1" fill="#0b0b0d" />
      <circle cx="38" cy="39" r="2.1" fill="#0b0b0d" />
    </svg>
  );
}

export function TypingDots() {
  return (
    <span className="typing-dots" aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  );
}

const ICON_PATHS: Record<string, ReactNode> = {
  arrow: <path d="M5 12h14M13 6l6 6-6 6" />,
  send: <path d="M4 11.5 20 4l-6 16-3.2-6.8L4 11.5Zm6.8 1.7L20 4" />,
  plus: <path d="M12 5v14M5 12h14" />,
  check: <path d="m5 12.5 4.5 4.5L19 7" />,
  lock: (
    <>
      <rect x="5" y="10.5" width="14" height="10" rx="2.5" />
      <path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5M12 14.5v2.5" />
    </>
  ),
  shield: <path d="M12 3.5 19 6v5.6c0 4.3-2.9 7.4-7 8.9-4.1-1.5-7-4.6-7-8.9V6l7-2.5Zm-3 8.3 2.2 2.2 4-4.2" />,
  folder: <path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2v-9Z" />,
  sliders: (
    <>
      <path d="M4 7h9m4 0h3M4 17h3m4 0h9" />
      <circle cx="15" cy="7" r="2" />
      <circle cx="9" cy="17" r="2" />
    </>
  ),
  close: <path d="m6 6 12 12M18 6 6 18" />,
  alert: <path d="M12 4.5 21 19.5H3L12 4.5Zm0 5.5v4.5m0 2.6v.2" />,
  spark: <path d="M12 3.5c.7 4.7 3.3 7.3 8 8-4.7.7-7.3 3.3-8 8-.7-4.7-3.3-7.3-8-8 4.7-.7 7.3-3.3 8-8Z" />,
  edit: <path d="M4 20h4l10.5-10.5a2.1 2.1 0 0 0-3-3L5 17v3ZM13.5 6.5l3 3" />,
  trash: <path d="M5 7h14M10 7V5h4v2m-7 0 1 12h8l1-12M10 10.5v5.5m4-5.5v5.5" />,
  stop: <rect x="6.5" y="6.5" width="11" height="11" rx="2" fill="currentColor" stroke="none" />,
  board: (
    <>
      <rect x="3.5" y="4.5" width="5" height="15" rx="1.5" />
      <rect x="9.5" y="4.5" width="5" height="10" rx="1.5" />
      <rect x="15.5" y="4.5" width="5" height="7" rx="1.5" />
    </>
  ),
  chat: <path d="M4 6.5A2.5 2.5 0 0 1 6.5 4h11A2.5 2.5 0 0 1 20 6.5v7a2.5 2.5 0 0 1-2.5 2.5H11l-4.5 3.5V16A2.5 2.5 0 0 1 4 13.5v-7Z" />,
  clock: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 2" />
    </>
  ),
  chevron: <path d="m7 10 5 5 5-5" />,
  eye: (
    <>
      <path d="M2.8 12s3.3-6 9.2-6 9.2 6 9.2 6-3.3 6-9.2 6-9.2-6-9.2-6Z" />
      <circle cx="12" cy="12" r="2.4" />
    </>
  ),
  refresh: <path d="M19 12a7 7 0 1 1-2.1-5M19 4.5V9h-4.5" />,
  tree: (
    <>
      <rect x="9" y="3" width="6" height="4.5" rx="1.2" />
      <rect x="3" y="16.5" width="6" height="4.5" rx="1.2" />
      <rect x="15" y="16.5" width="6" height="4.5" rx="1.2" />
      <path d="M12 7.5V12M6 16.5V12h12v4.5" />
    </>
  ),
  server: (
    <>
      <rect x="4" y="4" width="16" height="6.5" rx="1.6" />
      <rect x="4" y="13.5" width="16" height="6.5" rx="1.6" />
      <path d="M7.5 7.2h.01M7.5 16.8h.01M11 7.2h5M11 16.8h5" />
    </>
  ),
  book: (
    <>
      <path d="M5 5.5A2.5 2.5 0 0 1 7.5 3H19v16H7.5A2.5 2.5 0 0 0 5 21.5v-16Z" />
      <path d="M5 19a2.5 2.5 0 0 1 2.5-2.5H19M9 7h6M9 10.5h4" />
    </>
  ),
};

export function Icon({
  name,
  size = 18,
  className = '',
  strokeWidth = 1.8,
}: {
  name: keyof typeof ICON_PATHS | string;
  size?: number;
  className?: string;
  strokeWidth?: number;
}) {
  return (
    <svg
      className={`icon ${className}`}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {ICON_PATHS[name] ?? ICON_PATHS.spark}
    </svg>
  );
}
