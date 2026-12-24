import { useEffect, useState } from 'react';
import { BOTS, BotFace, Icon, WindowDots, type Bot, type Tone } from '../components/art';

const PAY_ROWS: Array<{ dept: string; bot: Bot; amount: string; width: number }> = [
  { dept: 'Sales', bot: BOTS.june, amount: '$1.20', width: 100 },
  { dept: 'Support', bot: BOTS.milo, amount: '$0.75', width: 62 },
  { dept: 'Ops', bot: BOTS.sana, amount: '$0.55', width: 46 },
  { dept: 'Finance', bot: BOTS.theo, amount: '$0.40', width: 33 },
  { dept: 'Marketing', bot: BOTS.rae, amount: '$0.30', width: 25 },
];

export function PayrollSection() {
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
            className="payroll-card reveal reveal--delay-1"
            role="img"
            aria-label="Payroll panel for Acme Studio. Daily cost by department: Sales $1.20, Support $0.75, Ops $0.55, Finance $0.40 and Marketing $0.30. Total is $3.20 a day against a $5.00 daily cap, so the company is $1.80 under its cap. A slider sets the daily cap."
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
              {PAY_ROWS.map(({ dept, bot, amount, width }) => (
                <div className="pay-row" key={dept}>
                  <span className="pay-row__label">
                    <BotFace bot={bot} size={24} />
                    {dept}
                  </span>
                  <span className="pay-row__track">
                    <i
                      className={`tone-${bot.tone}` as `tone-${Tone}`}
                      style={{ width: `${width}%`, background: 'var(--tone)' }}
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
                <b>$5.00</b>
              </div>
              <div className="cap-track" aria-hidden="true">
                <i style={{ width: '62.5%' }} />
                <span style={{ left: '62.5%' }} />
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

export function DryRunSection() {
  const [index, setIndex] = useState(2);
  const [playing, setPlaying] = useState(false);
  const event = DRY_EVENTS[index];
  const percent = (index / (DRY_EVENTS.length - 1)) * 100;

  useEffect(() => {
    if (!playing) return;
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      setPlaying(false);
      return;
    }
    const id = window.setInterval(() => {
      setIndex((current) => {
        if (current >= DRY_EVENTS.length - 1) {
          setPlaying(false);
          return current;
        }
        return current + 1;
      });
    }, 2100);
    return () => window.clearInterval(id);
  }, [playing]);

  const togglePlay = () => {
    if (index >= DRY_EVENTS.length - 1) setIndex(0);
    setPlaying((value) => !value);
  };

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

        <div className="dry-stage reveal">
          <div className="dry-top">
            <div className="dry-brand">
              <span className="dry-brand__icon">
                <Icon name="play" size={11} />
              </span>
              <strong>Dry run</strong>
              <span className="dry-fake">Fake data</span>
            </div>
            <div className="dry-controls">
              <span className="dry-speed">10× speed</span>
              <span className="dry-mode">
                <i className="is-active">Dry run</i>
                <i>
                  <Icon name="lock" size={11} /> Live
                </i>
              </span>
            </div>
          </div>

          <div className="dry-body">
            <div className="dry-clock">
              <span>{event.time}</span>
              <small>Monday · Day 1 of 3</small>
            </div>
            <div className="dry-detail" aria-live="polite">
              <span className="dry-step">
                Event {index + 1} of {DRY_EVENTS.length} · {event.label}
              </span>
              <h3>{event.title}</h3>
              <p>{event.body}</p>
              <div className="dry-tags">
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
            <div className="dry-peek" aria-hidden="true">
              <span className="dry-peek__label">What the team saw</span>
              {event.preview.map(([label, value]) => (
                <div className="dry-peek__row" key={label}>
                  <span>{label}</span>
                  <b>{value}</b>
                </div>
              ))}
            </div>
          </div>

          <div className="dry-player">
            <button
              type="button"
              className="dry-play"
              onClick={togglePlay}
              aria-label={playing ? 'Pause dry run' : 'Play dry run'}
            >
              <Icon name={playing ? 'close' : 'play'} size={15} />
              <span>{playing ? 'Pause' : index >= DRY_EVENTS.length - 1 ? 'Replay' : 'Play day'}</span>
            </button>
            <div className="dry-track-wrap">
              <div className="dry-range">
                <span className="dry-range__rail" aria-hidden="true">
                  <i style={{ width: `${percent}%` }} />
                </span>
                <input
                  type="range"
                  min={0}
                  max={DRY_EVENTS.length - 1}
                  step={1}
                  value={index}
                  aria-label="Dry run timeline"
                  aria-valuetext={`${event.time}, ${event.label}: ${event.title}`}
                  onChange={(changeEvent) => {
                    setPlaying(false);
                    setIndex(Number(changeEvent.target.value));
                  }}
                />
              </div>
              <div className="dry-marks" aria-hidden="true">
                {DRY_EVENTS.map((item, itemIndex) => (
                  <span
                    key={item.time}
                    className={`${itemIndex === index ? 'is-active' : ''} ${itemIndex < index ? 'is-passed' : ''}`}
                  >
                    <i />
                    <b>{item.time}</b>
                    <small>{item.label}</small>
                  </span>
                ))}
              </div>
            </div>
          </div>

          <div className="dry-foot">
            <span>
              <i className="live-dot" /> Replaying Monday on fake data
            </span>
            <span>Real time: 48 seconds · nothing outside Roster was touched</span>
          </div>
        </div>
      </div>
    </section>
  );
}

export function EmailSection() {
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
          className="email-stage reveal"
          role="img"
          aria-label="An inbox with a new email from Priya at Northwind asking where order 4821 is. The Support desk picks it up in four seconds. Milo drafts a reply with the order status, tracking link and a $12 shipping refund. The draft has checks for order status, tracking and refund policy, then an approval bar with an Approve and send button."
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
              <Icon name="spark" size={12} /> DRAFTED
            </span>
            <span className="email-link__line" />
          </div>

          <div className="email-window reply-window" aria-hidden="true">
            <div className="reply-head">
              <span className="reply-who">
                <BotFace bot={BOTS.milo} size={28} />
                <span>
                  <strong>Draft reply</strong>
                  <small>Milo · Support</small>
                </span>
              </span>
              <span className="mini-pill mini-pill--green">
                <Icon name="check" size={11} /> Ready in 38s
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
            <div className="reply-body">
              <p>Hi Priya,</p>
              <p>
                Your walnut shelf left our warehouse on Monday and is due on Thursday. Your tracking link is
                below.
              </p>
              <p>
                I also refunded the $12 shipping charge for the delay. It should show on your statement in 3–5
                days.
              </p>
              <p>
                Best,
                <br />
                Acme Studio Support
              </p>
            </div>
            <div className="reply-checks">
              <span>
                <Icon name="check" size={11} /> Order status checked
              </span>
              <span>
                <Icon name="check" size={11} /> Tracking added
              </span>
              <span>
                <Icon name="check" size={11} /> Refund rule applied
              </span>
            </div>
            <div className="reply-approval">
              <span className="reply-approval__label">
                <span>
                  <Icon name="lock" size={12} /> Send approval
                </span>
                <small>Nothing goes out until you say so.</small>
              </span>
              <span className="mock-btn mock-btn--dark">
                <Icon name="send" size={12} /> Approve &amp; send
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
