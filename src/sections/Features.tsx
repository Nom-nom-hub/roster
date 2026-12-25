import { useEffect, useState, type CSSProperties, type ReactNode } from 'react';
import { BOTS, BotFace, Icon, Toggle } from '../components/art';
import { useInView, useReducedMotion } from '../motion';

function FeatureCard({
  index,
  kicker,
  title,
  body,
  artLabel,
  children,
  wide = false,
}: {
  index: string;
  kicker: string;
  title: ReactNode;
  body: string;
  artLabel: string;
  children: ReactNode;
  wide?: boolean;
}) {
  return (
    <article className={`feature-card reveal ${wide ? 'feature-card--wide' : ''}`}>
      <div className="feature-copy">
        <span className="feature-kicker">
          <span>{index}</span>
          {kicker}
        </span>
        <h3>{title}</h3>
        <p>{body}</p>
      </div>
      <div className="feature-art" role="img" aria-label={artLabel}>
        {children}
      </div>
    </article>
  );
}

function ComputerArt() {
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.3 });
  return (
    <div ref={ref} className={`mock mock--computer ${inView ? 'in-view' : ''}`}>
      <div className="mock-top">
        <span className="mock-path">
          <Icon name="folder" size={14} /> acme / theo / sandbox
        </span>
        <span className="mock-open">Open folder</span>
      </div>
      <div className="computer-body">
        <div className="mini-browser">
          <div className="mini-browser__bar">
            <span className="mini-dots">
              <i />
              <i />
              <i />
            </span>
            <span className="mini-url">
              <Icon name="lock" size={10} /> ledger.acme.local/invoices
            </span>
          </div>
          <div className="mb-content">
            <div className="mb-head">
              <strong>March invoices</strong>
              <span className="mini-pill mini-pill--green">14 ready</span>
            </div>
            {[
              ['Northwind', '$4,800', 'ok'],
              ['Acme Supplies', '$2,140', 'ok'],
              ['Hartley & Co.', '$1,960', 'flag'],
            ].map(([name, amount, state]) => (
              <div className="mb-row" key={name}>
                <span className={`mb-check ${state === 'flag' ? 'is-flag' : ''}`}>
                  {state === 'flag' ? '!' : <Icon name="check" size={9} />}
                </span>
                <span>{name}</span>
                <b>{amount}</b>
              </div>
            ))}
          </div>
        </div>
        <div className="mini-terminal">
          <div className="term-top">
            <span>shell — theo</span>
            <span className="term-status">
              <i /> sandbox
            </span>
          </div>
          <div className="term-lines">
            <p>
              <b>$</b> roster open theo
            </p>
            <p className="dim">sandbox ready · acme/theo</p>
            <p>
              <b>$</b> python reconcile.py
            </p>
            <p className="ok">✓ 14 matched · 1 flagged</p>
            <p className="term-cursor">
              <b>$</b> <i />
            </p>
          </div>
        </div>
      </div>
      <div className="computer-foot">
        <span>
          <i className="dot dot--green" /> 4 GB · isolated
        </span>
        <span>Files only Theo can see</span>
        <span className="computer-foot__reset">Reset</span>
      </div>
    </div>
  );
}

function TeachArt() {
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.3 });
  return (
    <div ref={ref} className={`teach-stage ${inView ? 'in-view' : ''}`}>
      <div className="teach-browser">
        <div className="mini-browser__bar">
          <span className="mini-dots">
            <i />
            <i />
            <i />
          </span>
          <span className="mini-url">billing.acme.local/invoices</span>
        </div>
        <div className="teach-page">
          <div className="teach-page__title">
            <strong>Invoices</strong>
            <span>
              <i /> REC
            </span>
          </div>
          <div className="teach-tabs">
            <span>All</span>
            <span className="is-picked">Overdue</span>
            <span>Paid</span>
          </div>
          {[0, 1, 2].map((i) => (
            <div className="teach-row" key={i}>
              <i />
              <span style={{ width: `${54 + i * 8}%` }} />
              <b />
            </div>
          ))}
          <span className="teach-cursor">
            <svg viewBox="0 0 20 24" width="18" height="21" aria-hidden="true">
              <path d="M2 2l14 10-6 1.4L7 20 2 2Z" fill="#171614" stroke="#fff" strokeWidth="1.6" />
            </svg>
          </span>
        </div>
      </div>
      <div className="teach-recorder">
        <div className="rec-head">
          <span className="rec-title">
            <i className="rec-dot" /> Recording
          </span>
          <span className="mini-pill">4 steps · 38s</span>
        </div>
        <ol className="rec-steps">
          <li style={{ '--step': 0 } as CSSProperties}>
            <span>1</span> Open <b>Invoices</b>
            <Icon name="check" size={12} />
          </li>
          <li style={{ '--step': 1 } as CSSProperties}>
            <span>2</span> Filter: <b>Overdue</b>
            <Icon name="check" size={12} />
          </li>
          <li style={{ '--step': 2 } as CSSProperties}>
            <span>3</span> Export as <b>CSV</b>
            <Icon name="check" size={12} />
          </li>
          <li style={{ '--step': 3 } as CSSProperties}>
            <span>4</span> Save the summary
            <Icon name="check" size={12} />
          </li>
        </ol>
        <div className="rec-save">
          <span className="rec-name">
            <small>Playbook name</small>
            <b>Weekly overdue chase</b>
          </span>
          <span className="mock-btn mock-btn--dark">Save</span>
        </div>
        <div className="rec-replay">
          <span className="rec-replay__label">
            <Icon name="play" size={10} /> Replay ready
          </span>
          <span className="rec-replay__track">
            <i />
          </span>
          <small>2 of 4</small>
        </div>
      </div>
    </div>
  );
}

function MemoryArt() {
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.3 });
  return (
    <div ref={ref} className={`mock mock--memory ${inView ? 'in-view' : ''}`}>
      <div className="mem-head">
        <span className="mem-title">
          <span className="mem-icon">
            <Icon name="spark" size={13} />
          </span>
          Notes
        </span>
        <span className="mini-pill">24 notes</span>
      </div>
      <div className="mem-tabs">
        <span className="is-active">Rules</span>
        <span>Clients</span>
        <span>People</span>
        <span className="mem-search">
          <Icon name="search" size={12} /> Search
        </span>
      </div>
      <div className="mem-scroll">
        <div className="mem-group">
          <small>House rules</small>
          <div className="mem-item" style={{ '--d': '60ms' } as CSSProperties}>
            <span className="mem-pin">
              <Icon name="check" size={10} />
            </span>
            <p>
              Invoices go out on the <mark>1st</mark> of the month.
            </p>
          </div>
          <div className="mem-item" style={{ '--d': '220ms' } as CSSProperties}>
            <span className="mem-pin">
              <Icon name="check" size={10} />
            </span>
            <p>
              Refunds over <mark>$250</mark> need Teck&rsquo;s sign-off.
            </p>
          </div>
        </div>
        <div className="mem-group">
          <small>Client notes</small>
          <div className="mem-client" style={{ '--d': '440ms' } as CSSProperties}>
            <span className="mem-client__face tone-orange">A</span>
            <p>
              <strong>Acme</strong> always pays <mark>9 days late</mark>. Send a reminder on day 3.
            </p>
          </div>
          <div className="mem-client" style={{ '--d': '600ms' } as CSSProperties}>
            <span className="mem-client__face tone-blue">N</span>
            <p>
              <strong>Northwind</strong> needs a PO number on every invoice.
            </p>
          </div>
        </div>
      </div>
      <div className="mem-foot">
        <span>
                      <i className="dot dot--green" /> Shared by every hand
        </span>
        <span>Last updated 2 min ago</span>
      </div>
    </div>
  );
}

function ApprovalArt() {
  const reduced = useReducedMotion();
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.35 });
  // 0 = waiting, 1 = Approve pressed, 2 = flipped to Sent
  const [phase, setPhase] = useState(reduced ? 2 : 0);

  useEffect(() => {
    if (reduced) {
      setPhase(2);
      return;
    }
    if (!inView) {
      setPhase(0);
      return;
    }
    const press = window.setTimeout(() => setPhase(1), 650);
    const flip = window.setTimeout(() => setPhase(2), 880);
    return () => {
      window.clearTimeout(press);
      window.clearTimeout(flip);
    };
  }, [inView, reduced]);

  const sent = phase >= 2;

  return (
    <div
      ref={ref}
      className={`mock mock--approval ${inView ? 'in-view' : ''} ${phase === 1 ? 'is-pressed' : ''} ${sent ? 'is-sent' : ''}`}
    >
      <div className="approval-demo__top">
        <span className="approval-demo__who">
          <BotFace bot={BOTS.theo} size={26} state={sent ? 'happy' : 'idle'} live />
          <span>
            <strong>Theo Park</strong>
            <small>Finance · just now</small>
          </span>
        </span>
        <span className={`mini-pill ${sent ? 'mini-pill--green' : 'mini-pill--orange'}`}>
          {sent ? (
            <>
              <Icon name="check" size={10} /> Sent
            </>
          ) : (
            'Waiting on you'
          )}
        </span>
      </div>
      <div className="approval-demo__bubble">Can I send the March invoices?</div>
      <div className="approval-demo__flipper">
        <div className="approval-demo__card">
          <div className="approval-demo__face approval-demo__face--front">
            <span>
              <small>Ready to send</small>
              <strong>14 invoices · 9 clients</strong>
            </span>
            <b>$18,240.00</b>
          </div>
          <div className="approval-demo__face approval-demo__face--back">
            <span className="approval-demo__sent-icon">
              <Icon name="check" size={13} strokeWidth={2.2} />
            </span>
            <span>
              <small>Sent just now</small>
              <strong>14 invoices · 9 clients</strong>
            </span>
            <b>Sent</b>
          </div>
        </div>
      </div>
      <div className="approval-demo__file">
        <Icon name="folder" size={13} /> March statements.pdf
        <span>14 files</span>
      </div>
      <div className="approval-demo__note">
        <Icon name="shield" size={13} /> Sends only after you approve.
      </div>
      <div className="approval-demo__actions">
        <span className={`mock-btn mock-btn--dark ${phase === 1 ? 'is-pressed' : ''}`}>
          <Icon name="check" size={12} /> Approve
        </span>
        <span className="mock-btn">Edit</span>
        <span className="mock-btn mock-btn--ghost">Discard</span>
      </div>
    </div>
  );
}

function ScheduleArt() {
  const reduced = useReducedMotion();
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.35 });
  // The overdue chase switch flips on when the card is in view.
  const [step, setStep] = useState(reduced ? 2 : 0);

  useEffect(() => {
    if (reduced) {
      setStep(2);
      return;
    }
    if (!inView) {
      setStep(0);
      return;
    }
    const press = window.setTimeout(() => setStep(1), 700);
    const on = window.setTimeout(() => setStep(2), 950);
    return () => {
      window.clearTimeout(press);
      window.clearTimeout(on);
    };
  }, [inView, reduced]);

  const rows = [
    { icon: 'moon', name: 'Nightly close', meta: 'Every day · 02:00', tag: 'Next in 6h', on: true },
    { icon: 'chase', name: 'Overdue chase', meta: 'Mondays · 08:00', tag: 'Last ran Mon', on: step === 2 },
    { icon: 'digest', name: 'Friday digest', meta: 'Fridays · 16:30', tag: 'Draft only', on: true },
  ];
  return (
    <div ref={ref} className={`mock mock--schedule ${inView ? 'in-view' : ''}`}>
      <div className="sch-head">
        <span>
          <strong>Schedules</strong>
          <small>Theo · Finance</small>
        </span>
        <span className="mock-btn">
          <Icon name="plus" size={11} /> New
        </span>
      </div>
      <div className="sch-list">
        {rows.map((row) => (
          <div
            className={`sch-row ${row.icon === 'chase' ? (step === 2 ? 'is-switched' : step === 1 ? 'is-arming' : '') : ''}`}
            key={row.name}
          >
            <span className={`sch-icon sch-icon--${row.icon}`}>
              {row.icon === 'moon' ? (
                <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true">
                  <path d="M20 15.2A8.2 8.2 0 0 1 8.8 4 8.4 8.4 0 1 0 20 15.2Z" />
                </svg>
              ) : row.icon === 'chase' ? (
                <Icon name="clock" size={16} />
              ) : (
                <Icon name="send" size={16} />
              )}
            </span>
            <span className="sch-text">
              <strong>{row.name}</strong>
              <small>{row.meta}</small>
            </span>
            <span className="sch-tag">{row.tag}</span>
            <Toggle on={row.on} />
          </div>
        ))}
      </div>
      <div className="sch-next">
        <span className="sch-next__clock">02:00</span>
        <span>
          <strong>Tonight: Close the books</strong>
          <small>Report lands in #finance when it&rsquo;s done.</small>
        </span>
        <span className="mini-pill mini-pill--green">Auto</span>
      </div>
    </div>
  );
}

function BrainArt() {
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.3 });
  return (
    <div ref={ref} className={`mock mock--brain ${inView ? 'in-view' : ''}`}>
      <div className="brain-head">
        <span>
          <strong>Model</strong>
          <small>For every hand in Acme Studio</small>
        </span>
        <span className="mini-pill mini-pill--green">
          <Icon name="shield" size={11} /> Local-first
        </span>
      </div>
      <div className="brain-option is-selected">
        <span className="radio is-selected" />
        <span className="brain-option__text">
          <strong>Your own model key</strong>
          <small>Use the provider and model you already pay for</small>
        </span>
        <span className="mini-pill mini-pill--green">Connected</span>
      </div>
      <div className="brain-option">
        <span className="radio" />
        <span className="brain-option__text">
          <strong>Local model on this PC</strong>
          <small>Runs offline. Nothing leaves your machine.</small>
          <span className="brain-meter">
            <i>
              <b />
            </i>
            <small>6.2 / 8 GB memory</small>
          </span>
        </span>
        <span className="mini-pill">Ready</span>
      </div>
      <div className="brain-foot">
        <Icon name="lock" size={13} />
        <span>
          <strong>Keys live in your vault.</strong> Hands ask for access; they never see the key.
        </span>
      </div>
    </div>
  );
}

function ShadowArt() {
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.3 });
  return (
    <div ref={ref} className={`mock mock--shadow ${inView ? 'in-view' : ''}`}>
      <div className="shadow-head">
        <span>
          <strong>Shadow training</strong>
          <small>Nova · Product Designer</small>
        </span>
        <span className="mini-pill mini-pill--orange">Day 4 of 5</span>
      </div>
      <div className="shadow-live">
        <div className="shadow-screen">
          <div className="mini-browser__bar">
            <span className="mini-dots">
              <i />
              <i />
              <i />
            </span>
            <span className="mini-url">desk.acme.local/sana</span>
            <span className="share-pill">
              <i /> Live
            </span>
          </div>
          <div className="shadow-screen__body">
            <div className="shadow-skeleton">
              <span style={{ width: '46%' }} />
              <span style={{ width: '78%' }} />
              <span style={{ width: '64%' }} />
              <span style={{ width: '84%' }} />
            </div>
            <div className="shadow-watch">
              <Icon name="eye" size={13} /> Nova is watching
            </div>
          </div>
        </div>
        <div className="shadow-people">
          <div className="shadow-person">
            <BotFace bot={BOTS.sana} size={28} state="working" live />
            <span>
              <strong>Sana</strong>
              <small>Senior · Ops</small>
            </span>
            <i className="shadow-tag">Sharing</i>
          </div>
          <div className="shadow-people__link">
            <span />
            <small>watches the screen</small>
            <span />
          </div>
          <div className="shadow-person">
            <BotFace bot={BOTS.nova} size={28} state="thinking" live />
            <span>
              <strong>Nova</strong>
              <small>Trainee</small>
            </span>
            <i className="shadow-tag shadow-tag--orange">Watching</i>
          </div>
        </div>
      </div>
      <div className="shadow-steps">
        <span className="is-done">
          <i>
            <Icon name="check" size={10} />
          </i>
          6 jobs watched
        </span>
        <span className="is-done">
          <i>
            <Icon name="check" size={10} />
          </i>
          2 reviewed by Sana
        </span>
        <span>
          <i>3</i>
          First solo job
        </span>
      </div>
    </div>
  );
}

function ReviewArt() {
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.3 });
  return (
    <div ref={ref} className={`mock mock--review ${inView ? 'in-view' : ''}`}>
      <div className="review-head">
        <span className="review-who">
          <BotFace bot={BOTS.theo} size={26} />
          <span>
            <strong>Job review</strong>
            <small>Weekly invoice run · Theo</small>
          </span>
        </span>
        <span className="mini-pill mini-pill--red">3 asks missed</span>
      </div>
      <ul className="review-list">
        <li>
          <i className="is-ok">
            <Icon name="check" size={11} />
          </i>
          <span>Mark paid on time</span>
          <small>Done</small>
        </li>
        <li>
          <i className="is-bad">×</i>
          <span>Attach the PO number</span>
          <small>Missed 2×</small>
        </li>
        <li>
          <i className="is-bad">×</i>
          <span>Flag refunds over $250</span>
          <small>Missed</small>
        </li>
        <li>
          <i className="is-ok">
            <Icon name="check" size={11} />
          </i>
          <span>Post the daily summary</span>
          <small>Done</small>
        </li>
      </ul>
      <div className="review-vote">
        <div className="review-vote__top">
          <strong>Team vote</strong>
          <span>3 of 4 choose retraining</span>
        </div>
        <div className="review-vote__row">
          <span className="vote-pill is-selected">Retrain</span>
          <span className="vote-pill">Replace</span>
          <span className="review-avatars">
            <BotFace bot={BOTS.mara} size={21} />
            <BotFace bot={BOTS.june} size={21} />
            <BotFace bot={BOTS.sana} size={21} />
            <i>+1</i>
          </span>
        </div>
        <div className="review-plan">
          <span className="review-plan__dot" />
          Plan: 2 shadow jobs with Mara, then review again on Monday.
        </div>
      </div>
    </div>
  );
}

function FiringArt() {
  const { ref, inView } = useInView<HTMLDivElement>({ threshold: 0.3 });
  return (
    <div ref={ref} className={`mock mock--firing ${inView ? 'in-view' : ''}`}>
      <div className="firing-head">
        <span className="firing-who">
          <BotFace bot={BOTS.milo} size={28} />
          <span>
            <strong>Exit handover</strong>
            <small>Milo · Support</small>
          </span>
        </span>
        <span className="mini-pill mini-pill--green">
          <Icon name="check" size={11} /> Complete
        </span>
      </div>
      <div className="firing-body">
        <div className="firing-file">
          <span className="firing-zip">
            <Icon name="folder" size={26} />
            <i>ZIP</i>
          </span>
          <strong>handover.zip</strong>
          <small>acme / milo / handover</small>
          <span className="firing-size">2.4 MB · ready to hand off</span>
        </div>
        <ul className="firing-list">
          <li>
            <i>
              <Icon name="check" size={11} />
            </i>
            <span>
              <b>18</b> client notes
            </span>
            <small>Saved to shared memory</small>
          </li>
          <li>
            <i>
              <Icon name="check" size={11} />
            </i>
            <span>
              <b>7</b> rules saved
            </span>
            <small>Added to the handbook</small>
          </li>
          <li>
            <i>
              <Icon name="check" size={11} />
            </i>
            <span>
              <b>5</b> playbooks
            </span>
            <small>Kept with the desk</small>
          </li>
          <li>
            <i>
              <Icon name="check" size={11} />
            </i>
            <span>
              <b>2</b> open jobs
            </span>
            <small>Reassigned to Sana</small>
          </li>
        </ul>
      </div>
      <div className="firing-foot">
        <Icon name="shield" size={13} /> Every note and rule Milo saved stays with the company.
      </div>
    </div>
  );
}

export function Features() {
  return (
    <section className="section features" id="features">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">What a teammate can do</span>
            <h2>
              Everything you&rsquo;d want in <em>a teammate.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              A real position, a computer of its own, and notes and rules every hand can read. Each hand can
              plan, act, ask for help and hand work over.
            </p>
            <p>
              Every hand works the same way: pick up a job, use its tools, ask when it matters, and save notes
              and rules the team can read.
            </p>
          </div>
        </div>

        <div className="feature-grid">
          <FeatureCard
            index="01"
            kicker="Own computer"
            title="Every hand has its own computer."
            body="A browser, a shell, and a sandbox folder for each hand. Open it, watch it work, and inspect every file it touches."
            artLabel="A sandbox folder for Theo with a mini browser showing March invoices and a shell that matched 14 payments and flagged one."
          >
            <ComputerArt />
          </FeatureCard>

          <FeatureCard
            index="02"
            kicker="Teach once"
            title="Show it once. It runs forever."
            body="Do a job in its browser while it records. The steps become a playbook it can replay on its own, tomorrow and next month."
            artLabel="A playbook recorder beside a billing page. It records four steps: open invoices, filter overdue, export a CSV and save the summary. The playbook is saved and ready to replay."
          >
            <TeachArt />
          </FeatureCard>

          <FeatureCard
            index="03"
            kicker="Notes and rules"
            title="What your business runs on, saved for every hand."
            body="Your house rules and each client's quirks can be saved and read by every hand, so you never explain the same thing twice."
            artLabel="A notes panel with house rules about invoice dates and refund sign-off, and client notes that Acme always pays late and Northwind needs a PO number."
          >
            <MemoryArt />
          </FeatureCard>

          <FeatureCard
            index="04"
            kicker="Approval gate"
            title="Nothing ships without your yes."
            body="If a job sends, spends, deletes or publishes, the hand asks in chat first. Approve, edit or discard in one click."
            artLabel="An approval request from Theo at Finance to send 14 invoices worth $18,240, with Approve, Edit and Discard choices. When it is in view, Approve presses and the card flips to Sent."
          >
            <ApprovalArt />
          </FeatureCard>

          <FeatureCard
            index="05"
            kicker="Schedules"
            title="It shows up without being asked."
            body="Run a job nightly or weekly and have the hand report back when it's done. Mornings start with the work already finished."
            artLabel="A schedules page with a nightly close at 02:00, an overdue chase on Mondays and a Friday digest. All are switched on, and tonight's close reports into the finance channel."
          >
            <ScheduleArt />
          </FeatureCard>

          <FeatureCard
            index="06"
            kicker="Any brain"
            title="Your key. Your machine. Your call."
            body="Bring your own model key or run a local model on your PC. Switch whenever you like; nothing has to leave your computer."
            artLabel="A model picker with two options: your own model key, marked connected, and a local model on this PC, using 6.2 of 8 GB of memory. Keys stay in your vault."
          >
            <BrainArt />
          </FeatureCard>

          <FeatureCard
            index="07"
            kicker="Shadow training"
            title="New hands learn beside a senior."
            body="A new hand watches a senior hand's screen, then has its first jobs reviewed before it works alone. It earns its desk."
            artLabel="A shadow training screen. Nova watches Sana's live screen. Nova has watched 6 jobs, had 2 reviewed by Sana, and is one step from a first solo job."
          >
            <ShadowArt />
          </FeatureCard>

          <FeatureCard
            index="08"
            kicker="Job reviews"
            title="Missed work gets fixed, not ignored."
            body="When a hand keeps missing the ask, the team calls a review. Retrain it or replace it, and the whole team votes on the fix."
            artLabel="A job review for Theo's weekly invoice run. Three asks were missed. Three of four teammates vote to retrain, with a two-job shadow plan."
          >
            <ReviewArt />
          </FeatureCard>

          <FeatureCard
            index="09"
            kicker="Clean firing"
            title="Letting a hand go leaves nothing behind."
            body="Fire a hand and it writes an exit handover first: the notes it saved, who it served, and which open jobs need a new owner."
            artLabel="An exit handover for Milo at Support. His folder is packed with 18 client notes, 7 rules, 5 playbooks and 2 open jobs reassigned to Sana."
            wide
          >
            <FiringArt />
          </FeatureCard>
        </div>
      </div>
    </section>
  );
}
