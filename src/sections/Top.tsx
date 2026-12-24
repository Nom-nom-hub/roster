import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import {
  BOTS,
  BotFace,
  GITHUB_URL,
  HumanFace,
  Icon,
  Logo,
  RELEASES_URL,
  WindowDots,
  type Bot,
  type Tone,
} from '../components/art';
import { HeroDemo } from './HeroDemo';
import { LiveHand } from '../components/LiveHand';
import type { FaceState } from '../components/art';

const NAV = [
  { href: '#team', label: 'Home base' },
  { href: '#features', label: 'Teammates' },
  { href: '#company', label: 'The company' },
  { href: '#templates', label: 'Templates' },
  { href: '#control', label: 'Control' },
];

export function Header() {
  const [scrolled, setScrolled] = useState(false);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const onScroll = () => setScrolled(window.scrollY > 16);
    onScroll();
    window.addEventListener('scroll', onScroll, { passive: true });
    return () => window.removeEventListener('scroll', onScroll);
  }, []);

  useEffect(() => {
    document.body.classList.toggle('menu-open', open);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false);
    };
    window.addEventListener('keydown', onKey);
    return () => {
      document.body.classList.remove('menu-open');
      window.removeEventListener('keydown', onKey);
    };
  }, [open]);

  return (
    <header className={`topbar ${scrolled || open ? 'is-solid' : ''} ${open ? 'is-menu-open' : ''}`}>
      <div className="container topbar__inner">
        <Logo />
        <nav className="topbar__nav" aria-label="Primary">
          {NAV.map((item) => (
            <a key={item.href} href={item.href}>
              {item.label}
            </a>
          ))}
        </nav>
        <div className="topbar__actions">
          <a className="topbar__github" href={GITHUB_URL} target="_blank" rel="noreferrer">
            GitHub <Icon name="arrowUpRight" size={14} />
          </a>
          <a className="btn btn--dark btn--small topbar__download" href="#download">
            Download
          </a>
          <button
            type="button"
            className="topbar__menu"
            aria-label={open ? 'Close menu' : 'Open menu'}
            aria-expanded={open}
            aria-controls="mobile-menu"
            onClick={() => setOpen((value) => !value)}
          >
            <Icon name={open ? 'close' : 'menu'} size={22} />
          </button>
        </div>
      </div>
      <div id="mobile-menu" className={`mobile-menu ${open ? 'is-open' : ''}`} hidden={!open}>
        <nav className="container mobile-menu__nav" aria-label="Mobile">
          {NAV.map((item, index) => (
            <a key={item.href} href={item.href} onClick={() => setOpen(false)}>
              <span>0{index + 1}</span>
              {item.label}
              <Icon name="arrow" size={18} />
            </a>
          ))}
          <a href={GITHUB_URL} target="_blank" rel="noreferrer" onClick={() => setOpen(false)}>
            <span>↗</span>
            GitHub repository
            <Icon name="arrowUpRight" size={18} />
          </a>
        </nav>
      </div>
    </header>
  );
}

export function Hero() {
  return (
    <section className="hero" id="top">
      <div className="container">
        <div className="hero-top">
          <div className="hero-lead reveal">
            <span className="eyebrow eyebrow--pill">
              <span className="eyebrow__dot" /> Open source · runs on your computer
            </span>
            <h1>
              <span>Your company</span>
              <span>
                of <em>AI hands.</em>
              </span>
            </h1>
          </div>
          <div className="hero-side reveal reveal--delay-1">
            <p className="hero-side__copy">
              Every hand has a real job, its own computer, and a place on the team. Install Roster and your
              company starts working. You stay in charge.
            </p>
            <div className="hero-actions">
              <a className="btn btn--dark btn--lg" href={RELEASES_URL} target="_blank" rel="noreferrer">
                <Icon name="download" size={18} /> Download for Windows
              </a>
              <a className="btn btn--ghost btn--lg" href="#demo">
                <span className="play-badge">
                  <Icon name="play" size={11} />
                </span>
                See it work
              </a>
            </div>
            <ul className="hero-meta" aria-label="Roster facts">
              <li>
                <Icon name="check" size={13} /> Free and open source
              </li>
              <li>
                <Icon name="check" size={13} /> Your model key or a local model
              </li>
              <li>
                <Icon name="check" size={13} /> No per-seat fees
              </li>
            </ul>
          </div>
        </div>
        <HeroDemo />
        <div className="hero-caption reveal">
          <span>Acme Studio runs on Roster</span>
          <span className="hero-caption__dot" />
          <span>6 hands, 6 real jobs</span>
          <span className="hero-caption__dot" />
          <span>One window</span>
        </div>
      </div>
    </section>
  );
}

const PARADE: Array<{ bot: Bot; tone?: Tone; tilt: number; state: FaceState; lines: string[] }> = [
  { bot: BOTS.sana, tilt: -6, state: 'working', lines: ['Stock check is running. Two shelves are low.', 'On it. I will reorder the walnut shelves today.'] },
  { bot: BOTS.june, tilt: 5, state: 'happy', lines: ['Invoice sent.', 'Northwind is ready to sign this week.'] },
  { bot: BOTS.nova, tilt: -4, state: 'thinking', lines: ['Give me a minute. I am reading the brief.', 'The new page is drafted. Want to see it?'] },
  { bot: BOTS.theo, tilt: 6, state: 'idle', lines: ['On it.', 'Books are closed for March. 14 invoices matched.'] },
  { bot: BOTS.milo, tilt: -5, state: 'tired', lines: ['Client is quiet, want a nudge?', 'Long queue today. I will keep going.'] },
  { bot: BOTS.mara, tilt: 4, state: 'working', lines: ['On it. The team has the brief.', 'All hands standup is at 9:00.'] },
  { bot: BOTS.rae, tilt: -5, state: 'happy', lines: ['Friday post is drafted and ready for you.', 'The ad top-up is on hold until you approve it.'] },
  { bot: BOTS.ada, tilt: 6, state: 'idle', lines: ['Want me to find another designer?', 'I have three good candidates for the sales desk.'] },
];

function TeamWindow() {
  return (
    <div
      className="team-window-wrap reveal"
      role="img"
      aria-label="Roster company window. A rail lists the company channels and direct chats with each hand. In the general channel, Teck asks finance what the company spent this week. Theo from Finance answers with the total, $1,284.60, and a small breakdown. June from Sales adds that a renewal can cover the gap, and Mara says she will hold the ad top-up for approval. A panel on the right shows live screens for four hands, their current jobs and one waiting approval."
    >
      <div className="window-frame" aria-hidden="true">
        <div className="app-window">
          <div className="win-chrome">
            <WindowDots />
            <span className="win-chrome__title">Acme Studio — Company</span>
            <span className="win-chrome__right win-chrome__tabs">
              <span className="is-active">Company</span>
              <span>Jobs</span>
              <span>Approvals</span>
              <span>Handbook</span>
            </span>
          </div>
          <div className="team-app">
            <aside className="team-rail">
              <div className="rail-label">Company</div>
              <ul className="team-nav">
                <li className="is-active">
                  <span className="hash">#</span> general <i className="nav-badge">3</i>
                </li>
                <li>
                  <span className="hash">#</span> wins
                </li>
                <li>
                  <span className="hash">#</span> finance
                </li>
              </ul>
              <div className="rail-label rail-label--space">Direct chats</div>
              <ul className="team-dms">
                {[BOTS.mara, BOTS.theo, BOTS.june, BOTS.milo].map((bot, index) => (
                  <li key={bot.name}>
                    <BotFace bot={bot} size={24} />
                    <span>
                      <strong>{bot.first}</strong>
                      <small>{bot.title}</small>
                    </span>
                    {index === 0 && <i className="dm-dot" />}
                  </li>
                ))}
              </ul>
              <div className="team-rail__foot">
                <div className="rail-label">Machines</div>
                <div className="machine-chip">
                  <span className="live-dot" /> 5 sandboxes running
                </div>
              </div>
            </aside>

            <main className="team-chat">
              <div className="channel-head">
                <div>
                  <strong># general</strong>
                  <span>Ask the whole company. The right desks answer.</span>
                </div>
                <div className="channel-head__faces">
                  {PARADE.slice(0, 5).map(({ bot }) => (
                    <BotFace key={bot.name} bot={bot} size={22} />
                  ))}
                  <span>+3</span>
                </div>
              </div>
              <div className="chat-feed chat-feed--team">
                <div className="chat-msg chat-msg--user">
                  <HumanFace size={30} />
                  <div className="chat-msg__body">
                    <div className="chat-msg__meta">
                      <strong>Teck</strong>
                      <span>You</span>
                      <time>9:04 AM</time>
                    </div>
                    <div className="bubble bubble--user">
                      <span className="mention">@finance</span> what did we spend this week?
                    </div>
                  </div>
                </div>
                <div className="chat-msg">
                  <BotFace bot={BOTS.theo} size={30} />
                  <div className="chat-msg__body">
                    <div className="chat-msg__meta">
                      <strong>Theo Park</strong>
                      <span>Finance</span>
                      <time>9:04 AM</time>
                    </div>
                    <div className="bubble bubble--wide">
                      <p>
                        We spent <strong>$1,284.60</strong> this week. That&rsquo;s <strong>$64.40 under</strong>{' '}
                        your $1,350 cap.
                      </p>
                      <div className="spend-mini">
                        <div className="spend-mini__total">
                          <span>
                            <small>This week</small>
                            <b>$1,284.60</b>
                          </span>
                          <span className="mini-pill mini-pill--green">Under cap</span>
                        </div>
                        <div className="spend-bars">
                          {[
                            { label: 'Ads', value: '$520', pct: 100, tone: 'pink' as Tone },
                            { label: 'Tools', value: '$412', pct: 79, tone: 'orange' as Tone },
                            { label: 'Contractors', value: '$352', pct: 68, tone: 'blue' as Tone },
                          ].map((row) => (
                            <div className="spend-row" key={row.label}>
                              <span>{row.label}</span>
                              <span className="spend-row__track">
                                <i className={`tone-${row.tone}`} style={{ width: `${row.pct}%` }} />
                              </span>
                              <b>{row.value}</b>
                            </div>
                          ))}
                        </div>
                        <div className="sources">
                          <Icon name="check" size={11} /> Checked 4 tools, 2 bank feeds and the ledger
                        </div>
                      </div>
                    </div>
                  </div>
                </div>
                <div className="chat-msg">
                  <BotFace bot={BOTS.june} size={30} />
                  <div className="chat-msg__body">
                    <div className="chat-msg__meta">
                      <strong>June Alvarez</strong>
                      <span>Sales</span>
                      <time>9:05 AM</time>
                    </div>
                    <div className="bubble bubble--wide">
                      <p>
                        Good timing. Northwind&rsquo;s renewal adds <strong>$2,400</strong> if it closes this
                        week. I&rsquo;m drafting the quote now.
                      </p>
                      <div className="inline-progress">
                        <BotFace bot={BOTS.june} size={16} />
                        <span>Renewal quote — Northwind</span>
                        <i>
                          <b style={{ width: '64%' }} />
                        </i>
                        <small>64%</small>
                      </div>
                    </div>
                  </div>
                </div>
                <div className="chat-msg chat-msg--compact">
                  <BotFace bot={BOTS.mara} size={26} />
                  <div className="bubble bubble--inline">
                    <strong>Mara</strong> I&rsquo;ll hold the ad top-up until Teck approves it. Nothing extra
                    goes out this week.
                  </div>
                </div>
              </div>
              <div className="composer">
                <span className="composer__plus">
                  <Icon name="plus" size={15} />
                </span>
                <span className="composer__placeholder">
                  Message # general, or <b>@</b> a desk…
                </span>
                <span className="composer__hint">⌘ ↵</span>
                <span className="composer__send">
                  <Icon name="arrow" size={14} />
                </span>
              </div>
            </main>

            <aside className="team-live">
              <div className="side-head">
                <strong>Live desks</strong>
                <span className="live-pill">
                  <span className="live-dot" /> 4 online
                </span>
              </div>
              <div className="live-grid">
                <div className="live-tile">
                  <div className="live-tile__head">
                    <BotFace bot={BOTS.theo} size={22} />
                    <span>
                      <strong>Theo</strong>
                      <small>Ledger check</small>
                    </span>
                    <span className="live-dot" />
                  </div>
                  <div className="screen-mini screen-mini--ledger">
                    <div className="screen-mini__bar">
                      <i />
                      <i />
                      <i />
                    </div>
                    <div className="ledger-mini">
                      <span className="ledger-mini__label">Weekly spend</span>
                      <div className="ledger-mini__bars">
                        {[34, 52, 44, 70, 62, 86, 58].map((h, i) => (
                          <i key={i} style={{ height: `${h}%` }} />
                        ))}
                      </div>
                    </div>
                  </div>
                  <div className="live-tile__foot">Job · Weekly spend check</div>
                </div>
                <div className="live-tile">
                  <div className="live-tile__head">
                    <BotFace bot={BOTS.june} size={22} />
                    <span>
                      <strong>June</strong>
                      <small>Drafting quote</small>
                    </span>
                    <span className="live-dot" />
                  </div>
                  <div className="screen-mini screen-mini--doc">
                    <div className="screen-mini__bar">
                      <i />
                      <i />
                      <i />
                    </div>
                    <div className="doc-mini">
                      <strong>Renewal quote</strong>
                      <i style={{ width: '82%' }} />
                      <i style={{ width: '64%' }} />
                      <i style={{ width: '72%' }} />
                      <span>$4,800</span>
                    </div>
                  </div>
                  <div className="live-tile__foot">Job · Northwind renewal</div>
                </div>
                <div className="live-tile">
                  <div className="live-tile__head">
                    <BotFace bot={BOTS.milo} size={22} />
                    <span>
                      <strong>Milo</strong>
                      <small>Inbox triage</small>
                    </span>
                    <span className="live-dot" />
                  </div>
                  <div className="screen-mini screen-mini--inbox">
                    <div className="screen-mini__bar">
                      <i />
                      <i />
                      <i />
                    </div>
                    <div className="inbox-mini">
                      {[80, 62, 72].map((w, i) => (
                        <span key={i}>
                          <b />
                          <i style={{ width: `${w}%` }} />
                        </span>
                      ))}
                    </div>
                  </div>
                  <div className="live-tile__foot">Job · Inbox triage</div>
                </div>
                <div className="live-tile">
                  <div className="live-tile__head">
                    <BotFace bot={BOTS.sana} size={22} />
                    <span>
                      <strong>Sana</strong>
                      <small>Stock check</small>
                    </span>
                    <span className="live-dot" />
                  </div>
                  <div className="screen-mini screen-mini--grid">
                    <div className="screen-mini__bar">
                      <i />
                      <i />
                      <i />
                    </div>
                    <div className="stock-mini">
                      {[0, 1, 2, 3, 4, 5].map((i) => (
                        <i key={i} className={i === 1 || i === 4 ? 'is-low' : ''} />
                      ))}
                    </div>
                  </div>
                  <div className="live-tile__foot">Job · Stock check</div>
                </div>
              </div>
              <div className="team-live__approval">
                <span className="approval-card__label">
                  <Icon name="lock" size={12} /> 1 approval waiting
                </span>
                <strong>Send 14 March invoices</strong>
                <span className="mock-btn mock-btn--dark">Review</span>
              </div>
            </aside>
          </div>
        </div>
      </div>
    </div>
  );
}

function ParadeRow() {
  const rowRef = useRef<HTMLDivElement | null>(null);
  const frame = useRef(0);

  const onMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const row = rowRef.current;
    if (!row) return;
    const px = event.clientX;
    const py = event.clientY;
    if (frame.current) cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => {
      const items = Array.from(row.querySelectorAll<HTMLElement>('.parade__item'));
      items.forEach((item) => {
        const face = item.querySelector<HTMLElement>('.live-hand__face');
        const rect = item.getBoundingClientRect();
        if (!face) return;
        const size = face.querySelector<HTMLElement>('.bot-face')?.getBoundingClientRect().width || 88;
        const dx = px - (rect.left + rect.width / 2);
        const dy = py - (rect.top + rect.height * 0.38);
        const dist = Math.hypot(dx, dy);
        const reach = Math.max(size * 5, 320);
        const pull = Math.max(0, 1 - dist / reach);
        const lookX = Math.max(-0.09, Math.min(0.09, (dx / size) * 0.07 * pull));
        const lookY = Math.max(-0.06, Math.min(0.06, (dy / size) * 0.05 * pull));
        face.style.setProperty('--look-x', `${lookX.toFixed(3)}em`);
        face.style.setProperty('--look-y', `${lookY.toFixed(3)}em`);
      });
    });
  };
  const onLeave = () => {
    const row = rowRef.current;
    if (!row) return;
    row.querySelectorAll<HTMLElement>('.live-hand__face').forEach((face) => {
      face.style.setProperty('--look-x', '0em');
      face.style.setProperty('--look-y', '0em');
    });
  };

  return (
    <div
      className="parade reveal"
      role="group"
      aria-label="Eight Roster hands in a row: Sana in brown, June in orange, Nova in red, Theo in green, Milo in blue, Mara in purple, Rae in pink and Ada in purple. Move the cursor to make them look. Click a hand to wake it."
    >
      <div className="parade__row" ref={rowRef} onPointerMove={onMove} onPointerLeave={onLeave}>
        {PARADE.map(({ bot, tilt, state, lines }) => (
          <LiveHand key={bot.name} bot={bot} size={88} state={state} lines={lines} tilt={tilt} className="parade__item" caption />
        ))}
      </div>
    </div>
  );
}

export function TeamSection() {
  return (
    <section className="section team-section" id="team">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">Home base</span>
            <h2>
              Work with hands <em>like teammates.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              Roster is the one window where your whole team lives. Every hand has its own chat, its own live
              screen, its own jobs and its own approvals.
            </p>
            <p>
              Need the whole company? Ask in one channel. The right hands pick it up and answer together.
            </p>
            <p>
              Roster is home base. When you are ready, the same hands can also be added to Discord or Slack.
            </p>
          </div>
        </div>

        <TeamWindow />

        <ParadeRow />
      </div>
    </section>
  );
}
