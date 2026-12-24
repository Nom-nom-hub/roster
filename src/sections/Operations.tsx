import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { BOTS, BotFace, Icon, WindowDots, type Bot, type FaceState, type Tone } from '../components/art';
import { easeOutCubic, formatMoney, useInView, useProgress, useReducedMotion, useScript, useTicker, useFlipLayout } from '../motion';

const PAY_ROWS: Array<{ dept: string; bot: Bot; amount: string; width: number }> = [
  { dept: 'Sales', bot: BOTS.june, amount: '$1.20', width: 100 },
  { dept: 'Support', bot: BOTS.milo, amount: '$0.75', width: 62 },
  { dept: 'Ops', bot: BOTS.sana, amount: '$0.55', width: 46 },
  { dept: 'Finance', bot: BOTS.theo, amount: '$0.40', width: 33 },
  { dept: 'Marketing', bot: BOTS.rae, amount: '$0.30', width: 25 },
];

export function PayrollSection() {
  const reduced = useReducedMotion();
  const { ref, inView } = useInView<HTMLDivElement>({ once: true, threshold: 0.3 });
  const drag = useProgress(inView, 1300, 650);
  const capValue = 4 + drag;

  return (
    <section className="section payroll-section" id="payroll">
      <div className="container">
        <div className="payroll-layout">
          <div className="payroll-copy reveal">
            <span className="eyebrow">Clear costs</span>
            <h2>
              Payroll <em>you can see.</em>
            </h2>
            <p className="lead">
              Every department shows what it costs per day. You set the cap. When a desk reaches it, the hand
              stops and asks instead of spending more.
            </p>
            <ul className="check-list">
              <li>
                <span>
                  <Icon name="check" size={13} />
                </span>
                <div>
                  <strong>Per-department daily caps</strong>
                  <p>Give Sales more room and keep Marketing on a short leash.</p>
                </div>
              </li>
              <li>
                <span>
                  <Icon name="check" size={13} />
                </span>
                <div>
                  <strong>One clear number</strong>
                  <p>Model use and tool costs in the same place, in plain dollars.</p>
                </div>
              </li>
              <li>
                <span>
                  <Icon name="check" size={13} />
                </span>
                <div>
                  <strong>No seats. No markup.</strong>
                  <p>Roster is free. You pay your model provider or run a local model.</p>
                </div>
              </li>
            </ul>
          </div>

          <div
            ref={ref}
            className={`payroll-card reveal reveal--delay-1 ${inView ? 'in-view' : ''} ${reduced ? 'is-reduced' : ''}`}
            role="img"
            aria-label="Payroll panel for Acme Studio. The department bars fill in. Daily cost by department: Sales $1.20, Support $0.75, Ops $0.55, Finance $0.40 and Marketing $0.30. Total is $3.20 a day against a $5.00 daily cap, so the company is $1.80 under its cap. A slider drags to set the daily cap at $5.00."
          >
            <div className="payroll-head">
              <span>
                <small>Payroll · Acme Studio</small>
                <strong>
                  $3.20 <em>/ day</em>
                </strong>
              </span>
              <span className="payroll-status">
                <i className="dot dot--green" /> Under cap
              </span>
            </div>
            <div className="payroll-tabs">
              <span className="is-active">Daily</span>
              <span>Weekly</span>
              <span>By hand</span>
            </div>
            <div className="payroll-rows">
              {PAY_ROWS.map(({ dept, bot, amount, width }, index) => (
                <div className="pay-row" key={dept} style={{ '--i': index } as CSSProperties}>
                  <span className="pay-row__label">
                    <BotFace bot={bot} size={24} live state={inView ? 'working' : 'idle'} />
                    {dept}
                  </span>
                  <span className="pay-row__track">
                    <i
                      className={`tone-${bot.tone}` as `tone-${Tone}`}
                      style={{ width: `${width}%`, background: 'var(--tone)', '--w': `${width}%` } as CSSProperties}
                    />
                  </span>
                  <span className="pay-row__amount">
                    <b>{amount}</b>
                    <small>/day</small>
                  </span>
                </div>
              ))}
            </div>
            <div className="payroll-total">
              <span>Total today</span>
              <span>
                <b>$3.20</b>
                <small>of $5.00 cap</small>
              </span>
            </div>
            <div className="payroll-cap">
              <div className="payroll-cap__head">
                <span>
                  <Icon name="sliders" size={14} /> Daily cap
                </span>
                <b className="payroll-cap__value">{formatMoney(capValue)}</b>
              </div>
              <div className="cap-track" aria-hidden="true">
                <i className="cap-track__fill" />
                <span className="cap-track__knob" />
              </div>
              <div className="payroll-cap__scale" aria-hidden="true">
                <span>$0</span>
                <span>$4</span>
                <span>$8</span>
              </div>
              <div className="payroll-cap__note">
                <span>
                  <Icon name="check" size={12} /> You&rsquo;re $1.80 under your cap
                </span>
                <span>Resets at midnight</span>
              </div>
            </div>
            <div className="payroll-foot">
              <Icon name="shield" size={13} /> At the cap, hands pause and ask. They never spend past it.
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

/* ==========================================================================
   Play day — a glassy, scripted dry-run player.
   The whole scene is a pure function of `u` (0 to 5 event units), so pause,
   resume, scrub and replay all stay in sync.
   ========================================================================== */

const DRY_EVENTS = [
  {
    time: '07:45',
    label: 'Morning brief',
    title: 'The team posts the morning brief.',
    body: 'Overnight work is summarized in the company channel. Three things need Teck today, and the rest is already done.',
    tag: 'Posted to # general',
    preview: [
      ['Jobs done overnight', '14'],
      ['Blocked', '1'],
      ['Approvals waiting', '2'],
    ],
  },
  {
    time: '09:30',
    label: 'Invoices',
    title: 'Theo matches the invoices.',
    body: 'Theo reads the fake ledger, matches payments and flags one mismatch instead of guessing. Nothing is sent to a real client.',
    tag: '14 payments matched',
    preview: [
      ['Matched', '14 of 15'],
      ['Flagged for review', '1'],
      ['Batch total', '$18,240'],
    ],
  },
  {
    time: '11:15',
    label: 'Quote',
    title: 'June drafts the Northwind quote.',
    body: 'June pulls the price book and checks the margin rule, then leaves the quote waiting for approval. A full day is starting to take shape.',
    tag: 'Draft waiting on Teck',
    preview: [
      ['Client', 'Northwind'],
      ['Quote', '$4,800'],
      ['Status', 'Needs sign-off'],
    ],
  },
  {
    time: '14:00',
    label: 'Support',
    title: 'Milo sorts the afternoon tickets.',
    body: 'Milo sorts 12 test tickets and drafts 9 replies. Two refunds over $250 wait for sign-off because the handbook says so.',
    tag: '9 replies drafted',
    preview: [
      ['Tickets sorted', '12'],
      ['Replies ready', '9'],
      ['Refunds held', '2'],
    ],
  },
  {
    time: '17:30',
    label: 'Day close',
    title: 'The day closes in 48 seconds.',
    body: 'The team closes the fake day and reports the test spend. No real email went out. No real money moved. You have seen the whole day.',
    tag: 'Ready to go live',
    preview: [
      ['Test spend', '$3.20'],
      ['Fake emails sent', '0'],
      ['Real money moved', '$0'],
    ],
  },
];

const PD_HANDS: Array<{ bot: Bot; dept: string }> = [
  { bot: BOTS.mara, dept: 'Chief of Staff' },
  { bot: BOTS.june, dept: 'Sales' },
  { bot: BOTS.theo, dept: 'Finance' },
  { bot: BOTS.milo, dept: 'Support' },
  { bot: BOTS.sana, dept: 'Ops' },
  { bot: BOTS.rae, dept: 'Marketing' },
];

/** Which hands wake up, in sequence, during each event (phase 0–1 inside the event). */
const PD_ACTIVE: Array<Array<{ who: number; from: number; to: number }>> = [
  [{ who: 0, from: 0.06, to: 0.86 }],
  [
    { who: 2, from: 0.06, to: 0.86 },
    { who: 4, from: 0.42, to: 0.68 },
  ],
  [
    { who: 1, from: 0.06, to: 0.9 },
    { who: 0, from: 0.5, to: 0.76 },
  ],
  [
    { who: 3, from: 0.06, to: 0.9 },
    { who: 4, from: 0.42, to: 0.66 },
  ],
  [
    { who: 0, from: 0.06, to: 0.9 },
    { who: 2, from: 0.26, to: 0.6 },
    { who: 1, from: 0.4, to: 0.74 },
    { who: 5, from: 0.5, to: 0.84 },
  ],
];

type PdJobStatus = 'open' | 'doing' | 'done' | 'review';
interface PdJob {
  id: string;
  title: string;
  bot: Bot;
  start: number;
  doing: number;
  done?: number;
}

const PD_JOBS: PdJob[] = [
  { id: 'brief', title: 'Morning brief', bot: BOTS.mara, start: 0.04, doing: 0.26, done: 0.8 },
  { id: 'invoices', title: 'Match 14 invoices', bot: BOTS.theo, start: 1.04, doing: 1.26, done: 1.8 },
  { id: 'quote', title: 'Northwind quote', bot: BOTS.june, start: 2.04, doing: 2.26 },
  { id: 'tickets', title: 'Sort 12 tickets', bot: BOTS.milo, start: 3.04, doing: 3.26, done: 3.8 },
  { id: 'close', title: 'Close the day', bot: BOTS.mara, start: 4.04, doing: 4.26, done: 4.8 },
];

const PD_STARTS = [465, 570, 675, 840, 1050]; // 07:45, 09:30, 11:15, 14:00, 17:30 in minutes
const PD_ADDS = [0, 0.4, 1.2, 0.75, 0.85]; // test spend added at the end of each event; totals $3.20

function pdClock(u: number): string {
  if (u >= 5) return '17:30';
  const e = Math.min(4, Math.floor(u));
  const p = u - e;
  const prev = e === 0 ? 390 : PD_STARTS[e - 1];
  const target = PD_STARTS[e];
  const t = easeOutCubic(Math.min(1, p / 0.34));
  const total = Math.round(prev + (target - prev) * t);
  const h = Math.floor(total / 60);
  const m = total % 60;
  return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}`;
}

function pdJobStatus(u: number, job: PdJob): PdJobStatus | null {
  if (u < job.start) return null;
  if (job.done !== undefined && u >= job.done) return 'done';
  if (job.id === 'quote' && u >= 2.46) return 'review';
  if (u >= job.doing) return 'doing';
  return 'open';
}

function pdSpend(u: number): number {
  let prev = 0;
  for (let i = 0; i < PD_ADDS.length; i += 1) {
    const next = prev + PD_ADDS[i];
    const a = i + 0.58;
    const b = i + 0.86;
    if (u >= b) {
      prev = next;
      continue;
    }
    if (u > a) return prev + (next - prev) * easeOutCubic((u - a) / (b - a));
    return prev;
  }
  return prev;
}

function pdReplies(u: number): number {
  if (u < 3.24) return 0;
  if (u >= 3.8) return 9;
  return Math.round(9 * easeOutCubic((u - 3.24) / 0.56));
}

function pdHand(u: number, index: number): { state: FaceState; label: string } {
  if (u >= 5) return { state: 'happy', label: 'Done' };
  const e = Math.min(4, Math.floor(u));
  const p = u - e;
  const active = PD_ACTIVE[e].find((item) => item.who === index);
  if (active && p >= active.from) {
    if (p <= active.to) {
      const ratio = (p - active.from) / (active.to - active.from);
      if (ratio < 0.72) return { state: 'working', label: 'Working' };
      return { state: 'happy', label: 'Done' };
    }
    if (p < 0.94) return { state: 'happy', label: 'Done' };
  }
  // Hands that finished earlier in the day stay content.
  for (let prev = e - 1; prev >= 0; prev -= 1) {
    if (PD_ACTIVE[prev].some((item) => item.who === index)) return { state: 'happy', label: 'Done' };
  }
  return { state: 'idle', label: 'Ready' };
}

const EVENT_MS = 3400;

export function DryRunSection() {
  const reduced = useReducedMotion();
  const { ref: stageRef, inView } = useInView<HTMLDivElement>({ once: false, threshold: 0.25 });
  const [u, setU] = useState(reduced ? 5 : 0);
  const [playing, setPlaying] = useState(false);
  const [goLive, setGoLive] = useState(false);
  const uRef = useRef(reduced ? 5 : 0);
  const timeRef = useRef(reduced ? 5 : 0);
  const acc = useRef(0);

  useEffect(() => {
    if (reduced) {
      uRef.current = 5;
      timeRef.current = 5;
      setU(5);
      setPlaying(false);
    }
  }, [reduced]);

  useEffect(() => {
    if (!inView) {
      acc.current = 0;
    }
  }, [inView]);

  useTicker(playing && inView && !reduced, (dt) => {
    // Advance a time ref every frame, so no frame time is lost when renders
    // are throttled to every ~32ms, and commit that value to state.
    timeRef.current = Math.min(5, timeRef.current + dt / EVENT_MS);
    acc.current += dt;
    if (timeRef.current < 5 && acc.current < 32) return;
    acc.current = 0;
    const next = timeRef.current;
    uRef.current = next;
    setU(next);
    if (next >= 5) setPlaying(false);
  });

  const finished = u >= 5;
  const eventIndex = finished ? DRY_EVENTS.length - 1 : Math.min(DRY_EVENTS.length - 1, Math.floor(u));
  const event = DRY_EVENTS[eventIndex];
  const percent = Math.min(100, (u / 5) * 100);
  const clock = pdClock(u);

  const jobs = PD_JOBS.map((job) => ({ ...job, status: pdJobStatus(u, job) })).filter(
    (job): job is PdJob & { status: PdJobStatus } => job.status !== null,
  );
  const openJobs = jobs.filter((job) => job.status === 'open');
  const doingJobs = jobs.filter((job) => job.status === 'doing' || job.status === 'review');
  const doneJobs = jobs.filter((job) => job.status === 'done');
  const boardKey = PD_JOBS.map((job) => pdJobStatus(u, job) ?? '-').join('|');
  const boardRef = useFlipLayout<HTMLDivElement>([boardKey], { duration: 420, easing: 'cubic-bezier(0.2, 0.8, 0.25, 1.15)' });

  const spend = pdSpend(u);
  const replies = pdReplies(u);
  const approvalOn = u >= 2.46;

  const seek = (value: number) => {
    const next = Math.max(0, Math.min(5, value));
    uRef.current = next;
    timeRef.current = next;
    setU(next);
    if (next < 5) setGoLive(false);
  };

  const togglePlay = () => {
    if (reduced) {
      seek(5);
      setPlaying(false);
      return;
    }
    if (playing) {
      setPlaying(false);
      return;
    }
    if (finished) {
      setGoLive(false);
      seek(0);
      setPlaying(true);
      return;
    }
    setPlaying(true);
  };

  const playLabel = playing ? 'Pause' : finished ? 'Replay' : u > 0 ? 'Resume' : 'Play day';

  return (
    <section className="section dry-section" id="dry-run">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">Practice before live</span>
            <h2>
              Dry run day. <em>Then flip it live.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              Before the company touches a real account, watch a full day run at 10x speed on fake data. See
              what each hand picks up, what it drafts and where it stops for you.
            </p>
            <p>When the day looks right, flip the company live. Nothing before that point leaves the room.</p>
          </div>
        </div>

        <div ref={stageRef} className={`pd-stage reveal ${inView ? 'in-view' : ''} ${playing ? 'is-playing' : ''} ${finished ? 'is-finished' : ''}`}>
          <div className="pd-glow" aria-hidden="true" />

          <div className="pd-top">
            <div className="pd-brand">
              <span className="pd-brand__icon">
                <Icon name="play" size={11} />
              </span>
              <strong>Dry run</strong>
              <span className="pd-fake">Fake data</span>
            </div>
            <div className="pd-controls">
              <span className="pd-speed">
                <i className="live-dot" /> 10× speed
              </span>
              <span className="pd-mode">
                <i className="is-active">Dry run</i>
                <i>
                  <Icon name="lock" size={11} /> Live
                </i>
              </span>
            </div>
          </div>

          <div className="pd-main">
            <div className="pd-clock" aria-hidden="true">
              <span className="pd-clock__digits">{clock}</span>
              <small>Monday · Day 1 of 3</small>
            </div>
            <div className="pd-detail" aria-live="polite">
              <span className="pd-step">
                Event {eventIndex + 1} of {DRY_EVENTS.length} · {event.label}
              </span>
              <h3>{event.title}</h3>
              <p>{event.body}</p>
              <div className="pd-tags">
                <span>
                  <Icon name="check" size={12} /> {event.tag}
                </span>
                <span>
                  <Icon name="lock" size={12} /> No real email
                </span>
                <span>
                  <Icon name="shield" size={12} /> No real money
                </span>
              </div>
            </div>
            <div className="pd-peek" aria-hidden="true">
              <span className="pd-peek__label">What the team saw</span>
              {event.preview.map(([label, value]) => (
                <div className="pd-peek__row" key={label}>
                  <span>{label}</span>
                  <b>{value}</b>
                </div>
              ))}
            </div>
          </div>

          <div className="pd-workspace">
            <div className="pd-left">
              <div className="pd-hands" aria-hidden="true">
                {PD_HANDS.map(({ bot, dept }, index) => {
                  const { state, label } = pdHand(u, index);
                  return (
                    <div key={bot.name} className={`pd-hand ${state !== 'idle' ? 'is-lit' : ''} ${state === 'working' ? 'is-working' : ''}`} data-state={state}>
                      <span className="pd-hand__face">
                        <BotFace bot={bot} size={30} live state={state} seed={`pd-${bot.name}`} />
                      </span>
                      <span className="pd-hand__text">
                        <strong>{bot.first}</strong>
                        <small>{dept}</small>
                      </span>
                      <span className="pd-hand__state">{label}</span>
                    </div>
                  );
                })}
              </div>

              <div className="pd-board" ref={boardRef} aria-hidden="true">
                <div className="pd-col">
                  <div className="pd-col__head">
                    <span>Open</span>
                    <b>{openJobs.length}</b>
                  </div>
                  <div className="pd-col__list">
                    {openJobs.map((job) => (
                      <div className="pd-job" key={job.id} data-flip={job.id}>
                        <BotFace bot={job.bot} size={18} />
                        <span>{job.title}</span>
                      </div>
                    ))}
                  </div>
                </div>
                <div className="pd-col">
                  <div className="pd-col__head">
                    <span>Doing</span>
                    <b>{doingJobs.length}</b>
                  </div>
                  <div className="pd-col__list">
                    {doingJobs.map((job) => (
                      <div className={`pd-job ${job.status === 'review' ? 'is-review' : ''}`} key={job.id} data-flip={job.id}>
                        <BotFace bot={job.bot} size={18} live state={job.status === 'review' ? 'thinking' : 'working'} />
                        <span>{job.title}</span>
                      </div>
                    ))}
                  </div>
                </div>
                <div className="pd-col pd-col--done">
                  <div className="pd-col__head">
                    <span>Done</span>
                    <b>{doneJobs.length}</b>
                  </div>
                  <div className="pd-col__list">
                    {doneJobs.map((job) => (
                      <div className="pd-job is-done" key={job.id} data-flip={job.id}>
                        <BotFace bot={job.bot} size={18} state="happy" />
                        <span>{job.title}</span>
                        <i className="pd-job__tick">
                          <Icon name="check" size={10} />
                        </i>
                      </div>
                    ))}
                  </div>
                </div>
              </div>
            </div>

            <div className="pd-right">
              <div className="pd-counters" aria-hidden="true">
                <div className="pd-counter">
                  <small>Test spend</small>
                  <b>{formatMoney(spend)}</b>
                  <span className="pd-counter__note">of $5.00 cap</span>
                </div>
                <div className="pd-counter">
                  <small>Jobs done</small>
                  <b>{doneJobs.length}</b>
                  <span className="pd-counter__note">today</span>
                </div>
                <div className="pd-counter">
                  <small>Replies drafted</small>
                  <b>{replies}</b>
                  <span className="pd-counter__note">fake inbox</span>
                </div>
                <div className="pd-counter pd-counter--safe">
                  <small>Real money moved</small>
                  <b>$0.00</b>
                  <span className="pd-counter__note">
                    <Icon name="check" size={10} /> nothing left Roster
                  </span>
                </div>
              </div>

              <div className="pd-approval-slot" aria-hidden="true">
                {approvalOn ? (
                  <div className="pd-approval">
                    <div className="pd-approval__head">
                      <span>
                        <Icon name="lock" size={11} /> Waiting on you
                      </span>
                      <i>1</i>
                    </div>
                    <strong>Approve the Northwind quote?</strong>
                    <small>June · Sales · $4,800 · needs sign-off</small>
                    <div className="pd-approval__btns">
                      <span className="mock-btn mock-btn--dark">Approve</span>
                      <span className="mock-btn">Edit</span>
                    </div>
                  </div>
                ) : (
                  <div className="pd-approval-empty">
                    <Icon name="lock" size={13} />
                    Approvals that need you will pop in here
                  </div>
                )}
              </div>
            </div>
          </div>

          <div className="pd-player">
            <button
              type="button"
              className="pd-play"
              onClick={togglePlay}
              aria-label={playing ? 'Pause dry run' : finished ? 'Replay dry run' : 'Play dry run'}
            >
              {playing ? (
                <span className="pd-pause-icon" aria-hidden="true">
                  <i />
                  <i />
                </span>
              ) : (
                <Icon name={finished ? 'close' : 'play'} size={15} />
              )}
              <span>{playLabel}</span>
            </button>
            <div className="pd-track-wrap">
              <div className="pd-range">
                <span className="pd-range__rail" aria-hidden="true">
                  <i style={{ width: `${percent}%` }} />
                </span>
                <input
                  type="range"
                  min={0}
                  max={5}
                  step={0.02}
                  value={u}
                  aria-label="Dry run timeline"
                  aria-valuetext={`${event.time}, ${event.label}: ${event.title}`}
                  onChange={(changeEvent) => {
                    setPlaying(false);
                    seek(Number(changeEvent.target.value));
                  }}
                />
              </div>
              <div className="pd-marks" aria-hidden="true">
                {DRY_EVENTS.map((item, itemIndex) => (
                  <span
                    key={item.time}
                    className={`${!finished && itemIndex === eventIndex ? 'is-active' : ''} ${finished || u >= itemIndex ? 'is-passed' : ''}`}
                  >
                    <i />
                    <b>{item.time}</b>
                    <small>{item.label}</small>
                  </span>
                ))}
              </div>
            </div>
          </div>

          <div className="pd-foot">
            <span>
              <i className="live-dot" /> Replaying Monday on fake data
            </span>
            <span>Real time: 17 seconds · nothing outside Roster was touched</span>
          </div>

          <div className={`pd-report ${finished ? 'is-on' : ''}`} aria-hidden={!finished}>
            <div className="pd-report__card" role="group" aria-label="Dry run report for Monday">
              <span className="pd-report__eyebrow">
                <Icon name="spark" size={13} /> Dry run report · Monday
              </span>
              <h3>The day works. Ready to go live?</h3>
              <p className="pd-report__sub">
                The whole company ran on fake data. The team did the work, stopped where it should and left
                two things for you.
              </p>
              <div className="pd-report__stats">
                <div>
                  <small>Jobs finished</small>
                  <b>14</b>
                </div>
                <div>
                  <small>Invoices matched</small>
                  <b>
                    14<em>/15</em>
                  </b>
                </div>
                <div>
                  <small>Replies drafted</small>
                  <b>9</b>
                </div>
                <div>
                  <small>Waiting on you</small>
                  <b>2</b>
                </div>
                <div>
                  <small>Test spend</small>
                  <b>$3.20</b>
                </div>
                <div>
                  <small>Real money moved</small>
                  <b className="is-green">$0.00</b>
                </div>
              </div>
              <div className="pd-report__actions">
                <button type="button" className={`btn btn--dark btn--lg pd-golive ${goLive ? 'is-pressed' : ''}`} onClick={() => setGoLive(true)}>
                  {goLive ? <Icon name="check" size={17} /> : null}
                  {goLive ? 'Live mode noted' : 'Go live'}
                </button>
                <button
                  type="button"
                  className="btn btn--ghost btn--lg"
                  onClick={() => {
                    setGoLive(false);
                    seek(0);
                    uRef.current = 0;
                    if (!reduced) setPlaying(true);
                  }}
                >
                  <Icon name="play" size={12} /> Replay the day
                </button>
              </div>
              <div className="pd-report__note" role="status">
                {goLive ? (
                  <>
                    This was a dry run. Install Roster and connect your real tools to flip the company live.{' '}
                    <a href="#download">Download for Windows</a>
                  </>
                ) : (
                  <>No real email went out. No real money moved. You have seen the whole day.</>
                )}
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

type MailPhase = 'draft' | 'checks' | 'press' | 'sent';

export function EmailSection() {
  const reduced = useReducedMotion();
  const { ref: stageRef, inView } = useInView<HTMLDivElement>({ once: false, threshold: 0.25 });
  const [phase, setPhase] = useState<MailPhase>(reduced ? 'sent' : 'draft');
  const [cycle, setCycle] = useState(0);

  useEffect(() => {
    if (reduced) setPhase('sent');
  }, [reduced]);

  useScript(
    [
      {
        at: 0,
        run: () => {
          setPhase('draft');
          setCycle((n) => n + 1);
        },
      },
      { at: 2900, run: () => setPhase('checks') },
      { at: 3850, run: () => setPhase('press') },
      { at: 4300, run: () => setPhase('sent') },
    ],
    { duration: 9400, playing: inView && !reduced },
  );

  const sent = phase === 'sent' || reduced;
  const pressed = phase === 'press';
  const checksOn = phase !== 'draft' || reduced;

  return (
    <section className="section email-section" id="customers">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">Customer service</span>
            <h2>
              The company can <em>serve your customers.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              A client emails. The right desk picks it up, checks the order and drafts the reply. You read it
              and hit send.
            </p>
            <p>Your customers get a fast, careful answer. You keep the final word on every message.</p>
          </div>
        </div>

        <div
          ref={stageRef}
          className={`email-stage reveal ${inView ? 'in-view' : ''} mail-${phase}`}
          role="img"
          aria-label="An inbox with a new email from Priya at Northwind asking where order 4821 is. The Support desk picks it up in four seconds. Milo drafts a reply with the order status, tracking link and a $12 shipping refund. The draft has checks for order status, tracking and refund policy, then an approval bar: the Approve and send button presses and turns green to show Sent."
        >
          <div className="email-window inbox-window" aria-hidden="true">
            <div className="email-win__head">
              <span className="email-win__title">
                <span className="email-win__icon">
                  <Icon name="mail" size={15} />
                </span>
                Inbox
                <span className="mini-pill mini-pill--orange">3 new</span>
              </span>
              <span className="mini-pill">Shared with Support</span>
            </div>
            <div className="mail-item is-selected">
              <span className="mail-avatar tone-blue">PS</span>
              <div>
                <span className="mail-line">
                  <strong>Priya Shah</strong>
                  <time>9:12 AM</time>
                </span>
                <small>priya@northwind.co</small>
                <p>
                  <b>Where is order #4821?</b> Hi — we ordered the walnut shelf last week and need it for our
                  shop fit-out…
                </p>
              </div>
              <span className="mail-new" />
            </div>
            <div className="mail-item">
              <span className="mail-avatar tone-orange">MD</span>
              <div>
                <span className="mail-line">
                  <strong>Marco Diaz</strong>
                  <time>8:47 AM</time>
                </span>
                <small>marco@acmesupplies.co</small>
                <p>
                  <b>Invoice question</b> Could you resend the March statement with our PO number…
                </p>
              </div>
            </div>
            <div className="mail-item">
              <span className="mail-avatar tone-green">BL</span>
              <div>
                <span className="mail-line">
                  <strong>Ben Liu</strong>
                  <time>Yesterday</time>
                </span>
                <small>ben@hartley.co</small>
                <p>
                  <b>Returns label</b> The shelf arrived with a small scratch. How do I send it back?
                </p>
              </div>
            </div>
            <div className="mail-routed">
              <span>
                <BotFace bot={BOTS.milo} size={22} /> Milo · Support desk picked this up
              </span>
              <b>
                <Icon name="check" size={11} /> 4s
              </b>
            </div>
          </div>

          <div className="email-link" aria-hidden="true">
            <span className="email-link__line" />
            <span className="email-link__badge">
              <Icon name="spark" size={12} /> {sent ? 'SENT' : 'DRAFTED'}
            </span>
            <span className="email-link__line" />
          </div>

          <div className="email-window reply-window" aria-hidden="true">
            <div className="reply-head">
              <span className="reply-who">
                <BotFace bot={BOTS.milo} size={28} live state={sent ? 'happy' : 'working'} />
                <span>
                  <strong>Draft reply</strong>
                  <small>Milo · Support</small>
                </span>
              </span>
              <span className={`mini-pill ${sent ? 'mini-pill--green' : ''}`}>
                <Icon name={sent ? 'check' : 'spark'} size={11} /> {sent ? 'Sent just now' : 'Ready in 38s'}
              </span>
            </div>
            <div className="reply-fields">
              <div>
                <small>To</small>
                <span>Priya Shah &lt;priya@northwind.co&gt;</span>
              </div>
              <div>
                <small>Subject</small>
                <span>Re: Where is order #4821?</span>
              </div>
            </div>
            <div className="reply-body" key={cycle}>
              <p style={{ '--i': 0 } as CSSProperties}>Hi Priya,</p>
              <p style={{ '--i': 1 } as CSSProperties}>
                Your walnut shelf left our warehouse on Monday and is due on Thursday. Your tracking link is
                below.
              </p>
              <p style={{ '--i': 2 } as CSSProperties}>
                I also refunded the $12 shipping charge for the delay. It should show on your statement in 3–5
                days.
              </p>
              <p style={{ '--i': 3 } as CSSProperties}>
                Best,
                <br />
                Acme Studio Support
              </p>
            </div>
            <div className={`reply-checks ${checksOn ? 'is-on' : ''}`}>
              <span style={{ '--i': 0 } as CSSProperties}>
                <Icon name="check" size={11} /> Order status checked
              </span>
              <span style={{ '--i': 1 } as CSSProperties}>
                <Icon name="check" size={11} /> Tracking added
              </span>
              <span style={{ '--i': 2 } as CSSProperties}>
                <Icon name="check" size={11} /> Refund rule applied
              </span>
            </div>
            <div className="reply-approval">
              <span className="reply-approval__label">
                <span>
                  <Icon name="lock" size={12} /> Send approval
                </span>
                <small>{sent ? 'Sent by Teck · 9:13 AM' : 'Nothing goes out until you say so.'}</small>
              </span>
              <span className={`mock-btn mock-btn--dark reply-send ${sent ? 'is-ok' : ''} ${pressed ? 'is-pressed' : ''}`}>
                <Icon name={sent ? 'check' : 'send'} size={12} /> {sent ? 'Sent' : 'Approve & send'}
              </span>
              <span className="mock-btn">Edit draft</span>
            </div>
          </div>
        </div>

        <div className="board-points email-points reveal">
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="mail" size={17} />
            </span>
            <span>
              <strong>One shared inbox</strong>
              <small>The right desk sees each new email first, with the rest of the team in the loop.</small>
            </span>
          </div>
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="search" size={17} />
            </span>
            <span>
              <strong>Checks before it writes</strong>
              <small>Order status, tracking and refund rules are read from the tools on its desk.</small>
            </span>
          </div>
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="lock" size={17} />
            </span>
            <span>
              <strong>Your finger on send</strong>
              <small>Every customer reply waits for your approval until you change the rule.</small>
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}
