import type { CSSProperties, ReactNode } from 'react';

export type Tone = 'brown' | 'orange' | 'red' | 'green' | 'blue' | 'purple' | 'pink';

export interface Bot {
  name: string;
  first: string;
  title: string;
  tone: Tone;
  variant: number;
}

export const BOTS = {
  mara: { name: 'Mara Chen', first: 'Mara', title: 'Chief of Staff', tone: 'purple', variant: 0 },
  theo: { name: 'Theo Park', first: 'Theo', title: 'Finance', tone: 'green', variant: 1 },
  june: { name: 'June Alvarez', first: 'June', title: 'Sales', tone: 'orange', variant: 2 },
  milo: { name: 'Milo Grant', first: 'Milo', title: 'Support', tone: 'blue', variant: 3 },
  sana: { name: 'Sana Iqbal', first: 'Sana', title: 'Operations', tone: 'brown', variant: 0 },
  rae: { name: 'Rae Kim', first: 'Rae', title: 'Marketing', tone: 'pink', variant: 1 },
  nova: { name: 'Nova Reyes', first: 'Nova', title: 'Product Designer', tone: 'red', variant: 2 },
  ada: { name: 'Ada Okafor', first: 'Ada', title: 'Hiring', tone: 'purple', variant: 3 },
} satisfies Record<string, Bot>;

export type BotId = keyof typeof BOTS;

export type FaceState = 'idle' | 'working' | 'thinking' | 'happy' | 'tired';

function seedHash(input: string): number {
  let hash = 0;
  for (let i = 0; i < input.length; i += 1) hash = (hash * 31 + input.charCodeAt(i)) | 0;
  return Math.abs(hash);
}

export function BotFace({
  bot,
  size = 36,
  className = '',
  style,
  live = false,
  state = 'idle',
  seed,
}: {
  bot: Bot;
  size?: number;
  className?: string;
  style?: CSSProperties;
  /** Adds idle life: varied blink, slight bob and glancing eyes. */
  live?: boolean;
  /** Expression: idle, working, thinking, happy or tired. */
  state?: FaceState;
  /** Seed for varied idle timers. Defaults to the bot name. */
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
      style={{ ...life, ...style, fontSize: `${size}px` }}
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

export function HumanFace({ size = 30, label = 'Teck', tone = 'sand' }: { size?: number; label?: string; tone?: 'sand' | 'ink' }) {
  return (
    <span
      className={`human-face human-face--${tone}`}
      style={{ fontSize: `${size}px` }}
      aria-hidden="true"
    >
      <span>{label.slice(0, 1).toUpperCase()}</span>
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

export function Logo({ light = false }: { light?: boolean }) {
  return (
    <a className={`logo ${light ? 'logo--light' : ''}`} href="#top" aria-label="Roster home">
      <RosterMark />
      <span className="logo__word">Roster</span>
    </a>
  );
}

const ICON_PATHS: Record<string, ReactNode> = {
  arrow: <path d="M5 12h14M13 6l6 6-6 6" />,
  arrowUpRight: <path d="M7 17 17 7M8 7h9v9" />,
  download: <path d="M12 4v11m0 0 4-4m-4 4-4-4M5 19h14" />,
  play: <path d="M8 5.5v13l10.5-6.5L8 5.5Z" fill="currentColor" stroke="none" />,
  check: <path d="m5 12.5 4.5 4.5L19 7" />,
  lock: (
    <>
      <rect x="5" y="10.5" width="14" height="10" rx="2.5" />
      <path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5M12 14.5v2.5" />
    </>
  ),
  shield: <path d="M12 3.5 19 6v5.6c0 4.3-2.9 7.4-7 8.9-4.1-1.5-7-4.6-7-8.9V6l7-2.5Zm-3 8.3 2.2 2.2 4-4.2" />,
  folder: <path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2v-9Z" />,
  menu: <path d="M4 7h16M4 12h16M4 17h16" />,
  close: <path d="m6 6 12 12M18 6 6 18" />,
  plus: <path d="M12 5v14M5 12h14" />,
  search: (
    <>
      <circle cx="10.8" cy="10.8" r="6.3" />
      <path d="m15.5 15.5 4.2 4.2" />
    </>
  ),
  clock: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 2" />
    </>
  ),
  mail: (
    <>
      <rect x="3.5" y="5.5" width="17" height="13" rx="2.5" />
      <path d="m4.5 7.5 7.5 5.5 7.5-5.5" />
    </>
  ),
  chevron: <path d="m7 10 5 5 5-5" />,
  eye: (
    <>
      <path d="M2.8 12s3.3-6 9.2-6 9.2 6 9.2 6-3.3 6-9.2 6-9.2-6-9.2-6Z" />
      <circle cx="12" cy="12" r="2.4" />
    </>
  ),
  alert: <path d="M12 4.5 21 19.5H3L12 4.5Zm0 5.5v4.5m0 2.6v.2" />,
  spark: <path d="M12 3.5c.7 4.7 3.3 7.3 8 8-4.7.7-7.3 3.3-8 8-.7-4.7-3.3-7.3-8-8 4.7-.7 7.3-3.3 8-8Z" />,
  sliders: (
    <>
      <path d="M4 7h9m4 0h3M4 17h3m4 0h9" />
      <circle cx="15" cy="7" r="2" />
      <circle cx="9" cy="17" r="2" />
    </>
  ),
  send: <path d="M4 11.5 20 4l-6 16-3.2-6.8L4 11.5Zm6.8 1.7L20 4" />,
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

const PACK_PATHS: Record<string, ReactNode> = {
  shop: (
    <>
      <path d="M5 8.5h14l1 11H4l1-11Z" />
      <path d="M8.5 9V7a3.5 3.5 0 0 1 7 0v2" />
    </>
  ),
  agency: (
    <>
      <path d="M4 20 9 5h6l5 15" />
      <path d="M8.2 15h7.6M6 11h12" />
    </>
  ),
  law: (
    <>
      <path d="M12 4v16M7 20h10M5 8h14" />
      <path d="M5 8 2.5 14h5L5 8Zm14 0-2.5 6h5L19 8Z" />
    </>
  ),
  sales: <path d="M4 5h16l-6 7v5l-4 2v-7L4 5Z" />,
  books: (
    <>
      <path d="M5 5.5A2.5 2.5 0 0 1 7.5 3H19v16H7.5A2.5 2.5 0 0 0 5 21.5v-16Z" />
      <path d="M5 19a2.5 2.5 0 0 1 2.5-2.5H19M9 7h6M9 10.5h4" />
    </>
  ),
  support: (
    <>
      <path d="M4 6.5A2.5 2.5 0 0 1 6.5 4h11A2.5 2.5 0 0 1 20 6.5v7a2.5 2.5 0 0 1-2.5 2.5H11l-4.5 3.5V16A2.5 2.5 0 0 1 4 13.5v-7Z" />
      <path d="M8.5 8.5h7M8.5 12h4.5" />
    </>
  ),
  ops: (
    <>
      <rect x="5" y="4" width="14" height="17" rx="2.5" />
      <path d="M9 4.5V3h6v1.5M8.5 10h7M8.5 14h7M8.5 18h4" />
    </>
  ),
  hiring: (
    <>
      <circle cx="9.5" cy="8" r="3.2" />
      <path d="M3.5 20a6 6 0 0 1 12 0M18.5 8v6M15.5 11h6" />
    </>
  ),
};

export function PackIcon({ kind, size = 24 }: { kind: keyof typeof PACK_PATHS | string; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {PACK_PATHS[kind] ?? PACK_PATHS.shop}
    </svg>
  );
}

export function WindowDots() {
  return (
    <span className="window-dots" aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  );
}

export function Toggle({ on = true, small = false }: { on?: boolean; small?: boolean }) {
  return <span className={`mock-toggle ${on ? 'is-on' : ''} ${small ? 'is-small' : ''}`} aria-hidden="true"><i /></span>;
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

export function MiniBars({ values, tones }: { values: number[]; tones?: Tone[] }) {
  return (
    <span className="mini-bars" aria-hidden="true">
      {values.map((v, i) => (
        <i
          key={i}
          className={tones?.[i] ? `tone-${tones[i]}` : ''}
          style={{ height: `${Math.round(v * 100)}%`, background: tones?.[i] ? 'var(--tone)' : undefined }}
        />
      ))}
    </span>
  );
}

export const GITHUB_URL = 'https://github.com/Nom-nom-hub/roster';
export const RELEASES_URL = 'https://github.com/Nom-nom-hub/roster/releases';
export const DOWNLOAD_URL = 'https://github.com/Nom-nom-hub/roster/releases/latest/download/roster-windows.zip';
