import { useEffect, useMemo, useRef, useState } from 'react';
import { BOTS, BotFace, HumanFace, Icon, TypingDots, WindowDots, type Bot } from '../components/art';
import {
  formatMoney,
  useCountUp,
  useFlipLayout,
  useInView,
  useReducedMotion,
  useScript,
  type SceneCue,
} from '../motion';

/* ------------------------------------------------------------------ script */

const REQUEST_1 = 'chase the Northwind invoice and send a reminder';
const REQUEST_2 = '@finance what did we spend this week';
const LOOP_MS = 28600;

type Channel = 'general' | 'finance';
type ApprovalState = 'hidden' | 'in' | 'flip' | 'sent';
type ToastKind = 'reminder' | 'nova';
type NovaState = 'hidden' | 'in' | 'settled';
type CamState = 'rest' | 'composer' | 'chat' | 'approval' | 'sidebar';
type CursorTarget = 'send' | 'invoice-row' | 'approve' | null;

interface HeroState {
  typed: string;
  sent1: boolean;
  typing1: boolean;
  reply1: boolean;
  /** 0 not started, 1 loading, 2 rows loaded, 3 row clicked, 4-6 steps ticked */
  screen: number;
  approval: ApprovalState;
  approvePressed: boolean;
  toast: 'none' | ToastKind;
  toastKind: ToastKind;
  jobDone: boolean;
  channel: Channel;
  typed2: string;
  sent2: boolean;
  typing2: boolean;
  reply2: boolean;
  chartDrawn: boolean;
  nova: NovaState;
  fade: boolean;
  cam: CamState;
  cursor: CursorTarget;
  sendPressed: boolean;
  clickSeq: number;
}

const BASE: HeroState = {
  typed: '',
  sent1: false,
  typing1: false,
  reply1: false,
  screen: 0,
  approval: 'hidden',
  approvePressed: false,
  toast: 'none',
  toastKind: 'reminder',
  jobDone: false,
  channel: 'general',
  typed2: '',
  sent2: false,
  typing2: false,
  reply2: false,
  chartDrawn: false,
  nova: 'hidden',
  fade: false,
  cam: 'rest',
  cursor: null,
  sendPressed: false,
  clickSeq: 0,
};

/** One readable end state for prefers-reduced-motion: every beat finished at once. */
const STATIC: HeroState = {
  ...BASE,
  sent1: true,
  reply1: true,
  screen: 6,
  approval: 'sent',
  jobDone: true,
  sent2: true,
  reply2: true,
  chartDrawn: true,
  nova: 'settled',
};

/* ------------------------------------------------------------------ data */

const RAIL_HANDS: Bot[] = [BOTS.mara, BOTS.theo, BOTS.june, BOTS.milo, BOTS.sana, BOTS.rae];

const LEDGER_ROWS = [
  { inv: '#1039', client: 'Acme Supplies', note: 'Paid', amount: '$1,240', target: false },
  { inv: '#1040', client: 'Hartley Co', note: 'Paid', amount: '$960', target: false },
  { inv: '#1042', client: 'Northwind', note: '12 days late', amount: '$4,800', target: true },
  { inv: '#1043', client: 'Bramble Ltd', note: 'Due Fri', amount: '$2,100', target: false },
];

const STEPS = ['Open ledger', 'Find invoice', 'Draft reminder'];

const SPEND_ROWS = [
  { label: 'Ads', value: '$520', pct: 100, tone: 'pink' },
  { label: 'Tools', value: '$412', pct: 79, tone: 'orange' },
  { label: 'Contractors', value: '$352', pct: 68, tone: 'blue' },
];

/* ------------------------------------------------------------------ component */

export function HeroDemo() {
  const reduced = useReducedMotion();
  const [state, setState] = useState<HeroState>(reduced ? STATIC : BASE);
  const { ref: rootRef, inView } = useInView<HTMLDivElement>({ threshold: 0.15 });
  const [tabVisible, setTabVisible] = useState(true);

  useEffect(() => {
    const onVisibility = () => setTabVisible(!document.hidden);
    document.addEventListener('visibilitychange', onVisibility);
    return () => document.removeEventListener('visibilitychange', onVisibility);
  }, []);

  useEffect(() => {
    setState(reduced ? STATIC : BASE);
  }, [reduced]);

  const cues = useMemo<SceneCue[]>(() => {
    const list: SceneCue[] = [];
    const put = (at: number, fn: (prev: HeroState) => HeroState) => {
      list.push({ at, run: () => setState(fn) });
    };
    const patch = (at: number, next: Partial<HeroState>) => {
      put(at, (prev) => ({ ...prev, ...next }));
    };
    const click = (at: number, next: Partial<HeroState> = {}) => {
      put(at, (prev) => ({ ...prev, ...next, clickSeq: prev.clickSeq + 1 }));
    };

    /* loop start: clean base state */
    put(0, () => ({ ...BASE }));

    /* ---------------- beat 1: chase the Northwind invoice ---------------- */
    patch(400, { cam: 'composer' });
    for (let i = 0; i < REQUEST_1.length; i += 1) {
      patch(800 + i * 42, { typed: REQUEST_1.slice(0, i + 1) });
    }
    patch(2820, { cursor: 'send' });
    click(3050, { sendPressed: true });
    patch(3230, { sendPressed: false, typed: '', sent1: true, cursor: null });
    patch(3380, { typing1: true });
    patch(4850, { typing1: false, reply1: true });
    patch(5050, { screen: 1 });
    patch(5650, { screen: 2, cursor: 'invoice-row' });
    click(6350, { screen: 3 });
    patch(6850, { screen: 4, cursor: null });
    patch(7400, { screen: 5 });
    patch(7950, { screen: 6 });
    patch(8200, { approval: 'in', cam: 'approval' });
    patch(9050, { cursor: 'approve' });
    click(9850, { approvePressed: true });
    put(10040, (prev) => ({ ...prev, approvePressed: false, approval: 'flip' }));
    patch(10220, { approval: 'sent', toast: 'reminder', toastKind: 'reminder', jobDone: true });
    patch(10550, { cursor: null });
    patch(10700, { cam: 'rest' });
    patch(11600, { toast: 'none' });

    /* ---------------- beat 2: what did we spend this week ---------------- */
    patch(12000, { channel: 'finance', cam: 'chat' });
    for (let i = 0; i < REQUEST_2.length; i += 1) {
      patch(12300 + i * 40, { typed2: REQUEST_2.slice(0, i + 1) });
    }
    patch(14000, { cursor: 'send' });
    click(14250, { sendPressed: true });
    patch(14420, { sendPressed: false, typed2: '', sent2: true, cursor: null });
    patch(14580, { typing2: true });
    patch(16080, { typing2: false, reply2: true });
    patch(16250, { chartDrawn: true });

    /* ---------------- beat 3: a new hand is hired ---------------- */
    patch(18900, { cam: 'sidebar' });
    patch(19300, { nova: 'in' });
    patch(19900, { toast: 'nova', toastKind: 'nova' });
    patch(20900, { nova: 'settled' });
    patch(21500, { cam: 'rest' });
    patch(21800, { toast: 'none' });

    /* ---------------- clean reset behind a short cross-fade ---------------- */
    patch(26400, { fade: true });
    put(26900, () => ({ ...BASE, fade: true }));
    patch(27300, { fade: false });

    return list.sort((a, b) => a.at - b.at);
  }, []);

  const playing = inView && tabVisible && !reduced;
  useScript(cues, { duration: LOOP_MS, playing });

  /* On phones the feed starts at the top. Follow new messages down once they overflow. */
  const feedRef = useRef<HTMLDivElement | null>(null);
  const hasNova = state.nova !== 'hidden';
  useEffect(() => {
    const feed = feedRef.current;
    if (feed) feed.scrollTop = feed.scrollHeight;
  }, [state.channel, state.sent1, state.typing1, state.reply1, state.screen, state.sent2, state.typing2, state.reply2, hasNova, reduced]);

  const s = state;
  const hands = s.nova === 'hidden' ? 6 : 7;
  const activeJobs = s.jobDone ? 2 : 3;
  const doneJobs = s.jobDone ? 2 : 1;
  const showGeneral = reduced || s.channel === 'general';
  const showFinance = reduced || s.channel === 'finance';
  const composerText = showGeneral && !s.sent1 ? s.typed : showFinance && !s.sent2 ? s.typed2 : '';
  const sendArmed = composerText.length > 0;

  /* count-up for the weekly spend total */
  const spendTotal = useCountUp(1284.6, { run: s.reply2 && s.chartDrawn && !reduced, duration: 1900 });

  /* FLIP: job cards slide to their new home when the chase job moves to Done */
  const flipRef = useFlipLayout<HTMLDivElement>([s.jobDone], { duration: 560, easing: 'cubic-bezier(0.2, 0.85, 0.25, 1.12)' });

  /* ---------------- cursor tracking ---------------- */
  const camRef = useRef<HTMLDivElement | null>(null);
  const [cursorPos, setCursorPos] = useState<{ x: number; y: number } | null>(null);

  useEffect(() => {
    if (!s.cursor) return;
    const cam = camRef.current;
    if (!cam) return;
    let disposed = false;
    const measure = () => {
      if (disposed) return;
      const el = cam.querySelector<HTMLElement>(`[data-cursor="${s.cursor}"]`);
      if (!el) return;
      const cr = cam.getBoundingClientRect();
      const er = el.getBoundingClientRect();
      const scale = cam.offsetWidth ? cr.width / cam.offsetWidth || 1 : 1;
      setCursorPos({
        x: (er.left + er.width * 0.56 - cr.left) / scale,
        y: (er.top + er.height * 0.56 - cr.top) / scale,
      });
    };
    const raf = requestAnimationFrame(measure);
    const settle = window.setTimeout(measure, 460);
    window.addEventListener('resize', measure);
    return () => {
      disposed = true;
      cancelAnimationFrame(raf);
      window.clearTimeout(settle);
      window.removeEventListener('resize', measure);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [s.cursor, s.channel, s.approval, s.reply1]);

  const ariaLabel =
    'Roster app window for Acme Studio, playing a looping demo. In # general, Teck asks the team to chase the Northwind invoice and send a reminder. Theo from Finance works on his own live screen, opens the ledger, clicks invoice #1042 and ticks three steps. An approval card slides in and Teck clicks Approve, the card flips to Sent, a toast confirms and the job moves to Done. In # finance, Teck asks what the company spent this week and Theo answers with a chart that draws $1,284.60. Then Nova joins the team as Product Designer and a new glowing row appears in the sidebar.';

  return (
    <div className="hero-window reveal" id="demo" role="img" aria-label={ariaLabel} ref={rootRef}>
      <div className="window-frame hero-frame" aria-hidden="true">
        <div className={`app-window hd-window ${reduced ? 'is-static' : ''}`}>
          <div className="win-chrome">
            <WindowDots />
            <span className="win-chrome__title">Roster — Acme Studio</span>
            <span className="win-chrome__right">
              <span className="live-dot" /> Live
            </span>
          </div>

          <div className={`hd-stage ${s.fade ? 'is-fade' : ''}`}>
            <div className={`hd-cam hd-cam--${reduced ? 'rest' : s.cam}`} ref={camRef}>
              <div className="hero-app hd-app">
                {/* ------------------------------ left rail ------------------------------ */}
                <aside className="hero-rail hd-rail">
                  <div className="workspace-switch">
                    <span className="workspace-switch__mark">A</span>
                    <span>
                      <strong>Acme Studio</strong>
                      <small>
                        {hands} hands · {s.jobDone ? 6 : 7} jobs
                      </small>
                    </span>
                    <Icon name="chevron" size={14} />
                  </div>

                  <div className="rail-label">Channels</div>
                  <ul className="hd-channels">
                    <li className={showGeneral && (!showFinance || s.channel === 'general') ? 'is-active' : ''}>
                      <span className="hash">#</span> general
                    </li>
                    <li className={showFinance && !reduced && s.channel === 'finance' ? 'is-active' : ''}>
                      <span className="hash">#</span> finance
                    </li>
                  </ul>

                  <div className="rail-label hd-rail-label">Hands</div>
                  <ul className="rail-bots hd-bots">
                    {RAIL_HANDS.map((bot) => {
                      const selected = !reduced && ((s.channel === 'general' && bot.first === 'Mara') || (s.channel === 'finance' && bot.first === 'Theo'));
                      const faceState =
                        bot.first === 'Theo' && s.cursor !== null && (s.typing1 || s.typing2)
                          ? 'thinking'
                          : bot.first === 'Theo' && (s.approval === 'in' || s.approval === 'flip')
                            ? 'working'
                            : bot.first === 'Theo' && s.approval === 'sent' && !s.jobDone
                              ? 'happy'
                              : 'idle';
                      return (
                        <li key={bot.name} className={selected ? 'is-selected' : ''}>
                          <span className="rail-bot__face">
                            <BotFace bot={bot} size={30} live state={faceState} />
                            <i className="presence presence--on" />
                          </span>
                          <span className="rail-bot__text">
                            <strong>{bot.first}</strong>
                            <small>{bot.title}</small>
                          </span>
                        </li>
                      );
                    })}
                    {s.nova !== 'hidden' && (
                      <li className={`hd-nova ${s.nova === 'settled' ? 'is-settled' : 'is-glow'}`}>
                        <span className="rail-bot__face">
                          <BotFace bot={BOTS.nova} size={30} live state={s.nova === 'settled' ? 'happy' : 'thinking'} />
                          <i className="presence presence--on" />
                        </span>
                        <span className="rail-bot__text">
                          <strong>Nova</strong>
                          <small>{BOTS.nova.title}</small>
                        </span>
                        <span className="hd-nova__tag">New</span>
                      </li>
                    )}
                  </ul>
                  <div className="rail-add">
                    <Icon name="plus" size={14} /> Add a hand
                  </div>
                  <div className="rail-owner">
                    <HumanFace size={28} />
                    <span>
                      <strong>Teck</strong>
                      <small>Owner · you</small>
                    </span>
                  </div>
                </aside>

                {/* ------------------------------ chat ------------------------------ */}
                <main className="hero-chat hd-chat">
                  {s.nova !== 'hidden' && (
                    <div className={`hd-hire-note ${s.nova === 'settled' ? 'is-settled' : 'is-glow'}`}>
                      <BotFace bot={BOTS.nova} size={26} live state={s.nova === 'settled' ? 'happy' : 'thinking'} />
                      <span>
                        <strong>Nova joined the team</strong>
                        <small>Product Designer · hired by Ada</small>
                      </span>
                      <i className="mini-pill mini-pill--green">New</i>
                    </div>
                  )}

                  <div className="channel-head hd-chhead" key={reduced ? 'head-static' : `head-${s.channel}`}>
                    <div>
                      <strong>{showFinance && !showGeneral ? '# finance' : '# general'}</strong>
                      <span>
                        {showFinance && !showGeneral
                          ? 'Spend, invoices and the ledger · Theo'
                          : `The whole company · ${hands} members`}
                      </span>
                    </div>
                    <div className="channel-head__faces">
                      {(showFinance && !showGeneral ? [BOTS.theo, BOTS.mara] : [BOTS.mara, BOTS.june, BOTS.milo]).map((bot) => (
                        <BotFace key={bot.name} bot={bot} size={22} live />
                      ))}
                      <span>{showFinance && !showGeneral ? 'Finance' : `+${hands - 3}`}</span>
                    </div>
                  </div>

                  <div className="chat-feed hd-feed" ref={feedRef} key={reduced ? 'feed-static' : `feed-${s.channel}`}>
                    {/* ---------------- general channel ---------------- */}
                    {showGeneral && (
                      <>
                        <div className="day-divider">
                          <span>{reduced ? 'Monday, 24 March · # general' : 'Monday, 24 March'}</span>
                        </div>

                        <div className="chat-msg hd-msg">
                          <BotFace bot={BOTS.mara} size={30} live />
                          <div className="chat-msg__body">
                            <div className="chat-msg__meta">
                              <strong>Mara Chen</strong>
                              <span>Chief of Staff</span>
                              <time>7:45 AM</time>
                            </div>
                            <div className="bubble">
                              Morning, Teck. Overnight: <strong>14 invoices</strong> closed, <strong>3 replies</strong>{' '}
                              drafted. Two items need you today.
                            </div>
                          </div>
                        </div>

                        {s.sent1 && (
                          <div className="chat-msg chat-msg--user hd-msg">
                            <HumanFace size={30} />
                            <div className="chat-msg__body">
                              <div className="chat-msg__meta">
                                <strong>Teck</strong>
                                <span>You</span>
                                <time>9:04 AM</time>
                              </div>
                              <div className="bubble bubble--user">{REQUEST_1}</div>
                            </div>
                          </div>
                        )}

                        {s.typing1 && (
                          <div className="chat-typing hd-msg hd-typing" key="typing1">
                            <BotFace bot={BOTS.theo} size={20} live state="thinking" />
                            <span>Theo is typing</span>
                            <TypingDots />
                          </div>
                        )}

                        {s.reply1 && (
                          <div className="chat-msg hd-msg">
                            <BotFace bot={BOTS.theo} size={30} live state={s.screen >= 6 ? 'happy' : 'working'} />
                            <div className="chat-msg__body">
                              <div className="chat-msg__meta">
                                <strong>Theo Park</strong>
                                <span>Finance</span>
                                <time>9:05 AM</time>
                              </div>
                              <div className="bubble bubble--wide">
                                <p>
                                  On it. I opened the Northwind ledger on my machine. Invoice <strong>#1042</strong> is
                                  12 days late, so I drafted a reminder for you.
                                </p>

                                <div className={`hd-screen ${s.screen <= 1 ? 'is-loading' : 'is-loaded'} ${s.screen >= 6 ? 'is-done' : ''}`}>
                                  <div className="hd-screen__bar">
                                    <span className="hd-screen__dots">
                                      <i />
                                      <i />
                                      <i />
                                    </span>
                                    <span className="hd-screen__url">
                                      {s.screen <= 1 ? 'Opening ledger.acme.test…' : 'ledger.acme.test/invoices'}
                                    </span>
                                    <span className="hd-screen__state">
                                      <i />
                                      {s.screen >= 6 ? 'Done' : s.screen <= 1 ? 'Loading' : 'Live'}
                                    </span>
                                  </div>
                                  <div className="hd-screen__load">
                                    <i style={{ width: s.screen <= 0 ? '6%' : s.screen === 1 ? '48%' : '100%' }} />
                                  </div>
                                  <div className="hd-screen__body">
                                    <div className="hd-table">
                                      {s.screen <= 1
                                        ? [0, 1, 2, 3].map((row) => (
                                            <div className="hd-srow is-skel" key={`sk-${row}`}>
                                              <i style={{ width: '22%' }} />
                                              <i style={{ width: row === 2 ? '42%' : '32%' }} />
                                              <i style={{ width: '20%', marginLeft: 'auto' }} />
                                            </div>
                                          ))
                                        : LEDGER_ROWS.map((row) => (
                                            <div
                                              key={row.inv}
                                              className={`hd-srow ${row.target ? 'is-target' : ''} ${
                                                row.target && s.screen >= 3 ? 'is-clicked' : ''
                                              }`}
                                              {...(row.target ? { 'data-cursor': 'invoice-row' } : {})}
                                            >
                                              <b className="hd-inv">{row.inv}</b>
                                              <span className="hd-client">
                                                {row.client}
                                                <em>{row.note}</em>
                                              </span>
                                              <b className="hd-amt">{row.amount}</b>
                                            </div>
                                          ))}
                                    </div>
                                    <div className="hd-steps">
                                      {STEPS.map((label, index) => {
                                        const done = s.screen >= 4 + index;
                                        return (
                                          <span key={label} className={`hd-step ${done ? 'is-done' : ''}`}>
                                            <i>
                                              <Icon name="check" size={8} strokeWidth={2.6} />
                                            </i>
                                            {label}
                                          </span>
                                        );
                                      })}
                                    </div>
                                  </div>
                                </div>
                              </div>
                            </div>
                          </div>
                        )}
                      </>
                    )}

                    {/* ---------------- finance channel ---------------- */}
                    {showFinance && (
                      <>
                        <div className={`day-divider ${showGeneral ? 'hd-divider--gap' : ''}`}>
                          <span>{reduced ? '# finance · 9:04 AM' : 'Monday, 24 March'}</span>
                        </div>

                        {s.sent2 && (
                          <div className="chat-msg chat-msg--user hd-msg">
                            <HumanFace size={30} />
                            <div className="chat-msg__body">
                              <div className="chat-msg__meta">
                                <strong>Teck</strong>
                                <span>You</span>
                                <time>9:04 AM</time>
                              </div>
                              <div className="bubble bubble--user">
                                <span className="mention">@finance</span> what did we spend this week
                              </div>
                            </div>
                          </div>
                        )}

                        {s.typing2 && (
                          <div className="chat-typing hd-msg hd-typing" key="typing2">
                            <BotFace bot={BOTS.theo} size={20} live state="thinking" />
                            <span>Theo is typing</span>
                            <TypingDots />
                          </div>
                        )}

                        {s.reply2 && (
                          <div className="chat-msg hd-msg">
                            <BotFace bot={BOTS.theo} size={30} live state={s.chartDrawn ? 'happy' : 'working'} />
                            <div className="chat-msg__body">
                              <div className="chat-msg__meta">
                                <strong>Theo Park</strong>
                                <span>Finance</span>
                                <time>9:04 AM</time>
                              </div>
                              <div className="bubble bubble--wide">
                                <p>
                                  We spent <strong>{formatMoney(spendTotal)}</strong> this week. That&rsquo;s{' '}
                                  <strong>$64.40 under</strong> your $1,350 cap.
                                </p>
                                <div className={`spend-mini hd-chart ${s.chartDrawn ? 'is-drawn' : ''}`}>
                                  <div className="spend-mini__total">
                                    <span>
                                      <small>This week</small>
                                      <b className="hd-total">{formatMoney(spendTotal)}</b>
                                    </span>
                                    <span className="mini-pill mini-pill--green">Under cap</span>
                                  </div>
                                  <div className="spend-bars">
                                    {SPEND_ROWS.map((row, index) => (
                                      <div className="spend-row" key={row.label}>
                                        <span>{row.label}</span>
                                        <span className="spend-row__track">
                                          <i
                                            className={`tone-${row.tone}`}
                                            style={{
                                              width: s.chartDrawn ? `${row.pct}%` : '0%',
                                              transitionDelay: `${index * 130}ms`,
                                            }}
                                          />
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
                        )}
                      </>
                    )}
                  </div>

                  <div className={`composer hd-composer ${!reduced && s.cam === 'composer' ? 'is-focus' : ''}`}>
                    <span className="composer__plus">
                      <Icon name="plus" size={15} />
                    </span>
                    {composerText ? (
                      <span className="hd-composer__text">
                        {composerText}
                        <i className="hd-caret" />
                      </span>
                    ) : (
                      <span className="composer__placeholder">
                        Message #{showFinance && !showGeneral ? 'finance' : 'general'}…
                      </span>
                    )}
                    <span className="composer__hint">⌘ ↵</span>
                    <span
                      className={`composer__send hd-send ${sendArmed ? 'is-armed' : ''} ${s.sendPressed ? 'is-pressed' : ''}`}
                      data-cursor="send"
                    >
                      <Icon name="arrow" size={14} />
                    </span>
                  </div>
                </main>

                {/* ------------------------------ right column ------------------------------ */}
                <aside className="hero-rail-right hd-right">
                  <section className="hero-jobs">
                    <div className="side-head">
                      <strong>Today&rsquo;s jobs</strong>
                      <span className="mini-pill hd-count" key={`active-${activeJobs}`}>
                        {activeJobs} active
                      </span>
                    </div>
                    <div className="hd-jobs" ref={flipRef}>
                      {!s.jobDone && (
                        <div className="job-mini hd-job" data-flip="chase" key="chase">
                          <div className="job-mini__top">
                            <BotFace bot={BOTS.theo} size={22} live state="working" />
                            <strong>Chase the Northwind invoice</strong>
                          </div>
                          <div className="job-mini__meta">
                            <span className="mini-pill mini-pill--orange">Chasing</span>
                            <span>Due 9:10</span>
                          </div>
                        </div>
                      )}
                      <div className="job-mini hd-job" data-flip="renewal" key="renewal">
                        <div className="job-mini__top">
                          <BotFace bot={BOTS.june} size={22} live />
                          <strong>Renewal quote — Northwind</strong>
                        </div>
                        <div className="job-mini__meta">
                          <span className="mini-pill mini-pill--orange">Drafting</span>
                          <span>Due 10:00</span>
                        </div>
                      </div>
                      <div className="job-mini hd-job" data-flip="books" key="books">
                        <div className="job-mini__top">
                          <BotFace bot={BOTS.theo} size={22} live />
                          <strong>Close the March books</strong>
                        </div>
                        <div className="progress-line">
                          <span style={{ width: '86%' }} />
                        </div>
                        <div className="job-mini__meta">
                          <span>12 of 14 done</span>
                          <span>86%</span>
                        </div>
                      </div>

                      <div className="hd-done-head">
                        <span>Done</span>
                        <i className="hd-count" key={`done-${doneJobs}`}>
                          {doneJobs}
                        </i>
                      </div>

                      {s.jobDone && (
                        <div className="job-mini job-mini--done hd-job" data-flip="chase" key="chase">
                          <div className="job-mini__top">
                            <BotFace bot={BOTS.theo} size={22} live state="happy" />
                            <strong>Chase the Northwind invoice</strong>
                            <span className="check-dot">
                              <Icon name="check" size={11} />
                            </span>
                          </div>
                          <div className="job-mini__meta">
                            <span>Reminder sent</span>
                            <span>9:06 AM</span>
                          </div>
                        </div>
                      )}
                      <div className="job-mini job-mini--done hd-job" data-flip="triage" key="triage">
                        <div className="job-mini__top">
                          <BotFace bot={BOTS.milo} size={22} live />
                          <strong>Triage overnight inbox</strong>
                          <span className="check-dot">
                            <Icon name="check" size={11} />
                          </span>
                        </div>
                        <div className="job-mini__meta">
                          <span>18 tickets sorted</span>
                          <span>8:12 AM</span>
                        </div>
                      </div>
                    </div>
                  </section>

                  <section className="hd-approval-zone">
                    <div className={`hd-approval is-${s.approval}`}>
                      <div className="hd-approval__inner">
                        <div className="hd-approval__face hd-approval__front">
                          <div className="approval-card__head">
                            <span className="approval-card__label">
                              <Icon name="lock" size={13} /> Needs your sign-off
                            </span>
                            <span className="mini-pill mini-pill--orange">1 waiting</span>
                          </div>
                          <strong className="approval-card__title">Send a reminder to Northwind</strong>
                          <p className="approval-card__desc">Invoice #1042 · 12 days late · 1 email</p>
                          <div className="approval-card__who">
                            <BotFace bot={BOTS.theo} size={20} />
                            <span>Theo · Finance</span>
                            <b>$4,800.00</b>
                          </div>
                          <div className="approval-card__actions">
                            <span className={`mock-btn mock-btn--dark ${s.approvePressed ? 'is-pressed' : ''}`} data-cursor="approve">
                              Approve
                            </span>
                            <span className="mock-btn">Edit</span>
                            <span className="mock-btn mock-btn--ghost">Discard</span>
                          </div>
                          <p className="approval-card__foot">
                            <Icon name="shield" size={12} /> Nothing leaves Roster until you approve.
                          </p>
                        </div>
                        <div className="hd-approval__face hd-approval__back">
                          <div className="hd-sent">
                            <span className="hd-sent__check">
                              <Icon name="check" size={16} strokeWidth={2.4} />
                            </span>
                            <span className="hd-sent__text">
                              <strong>Sent</strong>
                              <small>Reminder sent to Northwind</small>
                            </span>
                            <span className="mini-pill mini-pill--green">9:06 AM</span>
                          </div>
                          <div className="hd-sent__row">
                            <span>To</span>
                            <b>billing@northwind.co</b>
                          </div>
                          <div className="hd-sent__row">
                            <span>Invoice</span>
                            <b>#1042 · $4,800.00</b>
                          </div>
                          <div className="hd-sent__row">
                            <span>Logged</span>
                            <b>1 screenshot in your folder</b>
                          </div>
                          <p className="approval-card__foot">
                            <Icon name="shield" size={12} /> Signed off by Teck. You can undo for 10 seconds.
                          </p>
                        </div>
                      </div>
                    </div>
                  </section>
                </aside>
              </div>

              {/* on-screen cursor, lives in the camera layer so it follows the zoom */}
              <span
                className={`hd-cursor ${s.cursor ? 'is-on' : ''}`}
                style={{ transform: `translate(${cursorPos?.x ?? 0}px, ${cursorPos?.y ?? 0}px)` }}
              >
                <svg width="20" height="22" viewBox="0 0 20 22" aria-hidden="true">
                  <path
                    d="M2 1.5 17.6 10l-6.7 1.6L8 18.6 2 1.5Z"
                    fill="#f4f2ee"
                    stroke="#0b0b0d"
                    strokeWidth="1.4"
                    strokeLinejoin="round"
                  />
                </svg>
                {s.clickSeq > 0 && !reduced && <i className="hd-cursor__ring" key={s.clickSeq} />}
              </span>
            </div>

            <div className={`hd-toast ${s.toast !== 'none' ? 'is-on' : ''}`} role="status">
              <span className={`hd-toast__icon ${s.toastKind === 'nova' ? 'hd-toast__icon--accent' : ''}`}>
                <Icon name={s.toastKind === 'reminder' ? 'check' : 'spark'} size={13} />
              </span>
              <span className="hd-toast__text">
                {s.toastKind === 'reminder' ? 'Reminder sent · Northwind' : 'Nova joined the team · Product Designer'}
              </span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
