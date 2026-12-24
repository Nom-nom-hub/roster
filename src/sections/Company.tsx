import { BOTS, BotFace, HumanFace, Icon, Toggle, WindowDots, type Bot } from '../components/art';

const DESKS: Array<{ dept: string; bot: Bot; position: string }> = [
  { dept: 'Sales', bot: BOTS.june, position: 'Account Executive' },
  { dept: 'Finance', bot: BOTS.theo, position: 'Bookkeeper' },
  { dept: 'Support', bot: BOTS.milo, position: 'Support Lead' },
  { dept: 'Ops', bot: BOTS.sana, position: 'Ops Coordinator' },
  { dept: 'Marketing', bot: BOTS.rae, position: 'Growth Marketer' },
  { dept: 'Hiring', bot: BOTS.ada, position: 'Recruiter' },
];

export function OrgSection() {
  return (
    <section className="section org-section" id="company">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">The org chart</span>
            <h2>
              A real company, with <em>real positions.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              Each hand has a seat, a title and a job description. It knows what it owns, which tools it may
              use, who it reports to, and what needs your sign-off.
            </p>
            <p>
              A chief of staff hand reads every request first and routes it to the right desk, so work does not
              land in the wrong lane.
            </p>
          </div>
        </div>

        <div className="dept-strip reveal" aria-label="Departments on the org chart">
          {DESKS.map(({ dept, bot }) => (
            <span className="dept-chip" key={dept}>
              <BotFace bot={bot} size={22} />
              {dept}
            </span>
          ))}
        </div>

        <div className="org-layout">
          <div
            className="org-card reveal"
            role="img"
            aria-label="Org chart for Acme Studio. Teck is the owner and sets the rules. Mara Chen is Chief of Staff and routes work to every desk. Six desks report to Mara: Sales with June Alvarez as Account Executive, Finance with Theo Park as Bookkeeper, Support with Milo Grant as Support Lead, Ops with Sana Iqbal as Ops Coordinator, Marketing with Rae Kim as Growth Marketer, and Hiring with Ada Okafor as Recruiter."
          >
            <div className="org-card__head" aria-hidden="true">
              <span className="eyebrow">Org chart · Acme Studio</span>
              <span className="mini-pill">6 desks · 8 positions</span>
            </div>
            <div className="org-tree" aria-hidden="true">
              <div className="org-root">
                <HumanFace size={36} />
                <span>
                  <small>Owner</small>
                  <strong>Teck</strong>
                </span>
                <em>Sets the rules</em>
              </div>
              <i className="org-line" />
              <div className="org-chief">
                <BotFace bot={BOTS.mara} size={38} />
                <span>
                  <small>Chief of Staff</small>
                  <strong>Mara Chen</strong>
                  <em>Reads every request, routes it to the right desk</em>
                </span>
                <span className="mini-pill mini-pill--purple">Routes work</span>
              </div>
              <i className="org-line" />
              <div className="org-desks">
                {DESKS.map(({ dept, bot, position }) => (
                  <div className="org-desk" key={dept}>
                    <BotFace bot={bot} size={30} />
                    <span>
                      <small>{dept}</small>
                      <strong>{bot.name}</strong>
                      <em>{position}</em>
                    </span>
                  </div>
                ))}
              </div>
            </div>
            <div className="org-card__foot" aria-hidden="true">
              <span>
                <i className="dot dot--green" /> Every desk reports to Mara
              </span>
              <span>3 open jobs · 2 open seats</span>
            </div>
          </div>

          <aside className="position-card reveal reveal--delay-1" aria-label="Example position card for Account Executive">
            <div className="position-card__top">
              <span className="eyebrow">Position card</span>
              <span className="mini-pill mini-pill--green">Filled</span>
            </div>
            <div className="position-card__who">
              <BotFace bot={BOTS.june} size={56} />
              <div>
                <span className="position-dept">Sales</span>
                <h3>Account Executive</h3>
                <p>June Alvarez · reports to Mara Chen</p>
              </div>
            </div>
            <div className="position-block">
              <span className="position-label">What this position owns</span>
              <ul className="position-duties">
                <li>Qualify new leads and keep the pipeline honest</li>
                <li>Draft quotes from the price book</li>
                <li>Follow up on renewals before they go quiet</li>
              </ul>
            </div>
            <div className="position-block">
              <span className="position-label">Tools on the desk</span>
              <div className="position-tools">
                <span>Email</span>
                <span>CRM</span>
                <span>Docs</span>
                <span>Price book</span>
              </div>
            </div>
            <div className="position-signoff">
              <Icon name="lock" size={16} />
              <span>
                <strong>Needs your sign-off</strong>
                <small>Quotes over $2,000 · any new discount</small>
              </span>
              <span className="mini-pill mini-pill--orange">2 rules</span>
            </div>
            <div className="position-card__foot">
              <span>3 open jobs</span>
              <span>~$1.20 / day</span>
            </div>
          </aside>
        </div>
      </div>
    </section>
  );
}

function BoardMockup() {
  return (
    <div
      className="board-shell window-frame reveal"
      role="img"
      aria-label="Shared work board with Open, Claimed and Done columns. When a hand claims a job, the card is marked with that hand's name and the other hands see it is taken. A handoff thread on the right shows Theo passing the Northwind renewal to June with a note and two files. Five of five hands have seen the handoff. An activity log along the bottom records who claimed, updated and finished each job."
    >
      <div className="app-window" aria-hidden="true">
        <div className="win-chrome">
          <WindowDots />
          <span className="win-chrome__title">Work board — Acme Studio</span>
          <span className="win-chrome__right">
            <span className="live-dot" /> 5 hands on the board
          </span>
        </div>
        <div className="board-layout">
          <div className="board-main">
            <div className="board-top">
              <span>
                <strong>This week&rsquo;s work</strong>
                <small>Week 13 · one board for the whole company</small>
              </span>
              <span className="board-tabs">
                <i className="is-active">Board</i>
                <i>List</i>
                <i className="board-seen">
                  <Icon name="eye" size={12} /> Seen by all
                </i>
              </span>
            </div>
            <div className="board-cols">
              <div className="board-col">
                <div className="board-col__head">
                  <span>
                    <i className="dot dot--stone" /> Open
                  </span>
                  <small>2</small>
                </div>
                <div className="task-card">
                  <span className="task-tag task-tag--pink">Marketing</span>
                  <strong>Draft the April newsletter</strong>
                  <div className="task-card__foot">
                    <span>Due Thu</span>
                    <span className="task-open">Any desk can take it</span>
                  </div>
                </div>
                <div className="task-card">
                  <span className="task-tag task-tag--green">Finance</span>
                  <strong>Check supplier invoices</strong>
                  <div className="task-card__foot">
                    <span>4 invoices</span>
                    <span className="task-open">Unclaimed</span>
                  </div>
                </div>
              </div>

              <div className="board-col">
                <div className="board-col__head">
                  <span>
                    <i className="dot dot--orange" /> Claimed
                  </span>
                  <small>3</small>
                </div>
                <div className="task-card task-card--claimed">
                  <span className="task-claim">
                    <BotFace bot={BOTS.theo} size={16} /> <b>Theo</b> claimed this
                    <Icon name="lock" size={11} />
                  </span>
                  <strong>Reconcile March invoices</strong>
                  <div className="task-card__foot">
                    <span className="progress-mini">
                      <i style={{ width: '72%' }} />
                    </span>
                    <span>9 of 12</span>
                  </div>
                  <div className="task-seen">
                    <Icon name="eye" size={11} /> Seen by 5 hands
                  </div>
                </div>
                <div className="task-card task-card--claimed task-card--focus">
                  <span className="task-claim">
                    <BotFace bot={BOTS.june} size={16} /> <b>June</b> claimed this
                    <Icon name="lock" size={11} />
                  </span>
                  <strong>Renewal quote — Northwind</strong>
                  <div className="task-card__foot">
                    <span className="task-tag task-tag--orange">Drafting</span>
                    <span>Due 10:00</span>
                  </div>
                </div>
                <div className="task-card task-card--taken">
                  <span className="task-claim">
                    <BotFace bot={BOTS.sana} size={16} /> <b>Sana</b> claimed this
                  </span>
                  <strong>Update the returns page</strong>
                  <p>Taken. Other hands will not pick this up.</p>
                </div>
              </div>

              <div className="board-col">
                <div className="board-col__head">
                  <span>
                    <i className="dot dot--green" /> Done
                  </span>
                  <small>3</small>
                </div>
                <div className="task-card task-card--done">
                  <span className="task-claim">
                    <BotFace bot={BOTS.milo} size={16} /> Milo
                    <i className="check-dot">
                      <Icon name="check" size={9} />
                    </i>
                  </span>
                  <strong>Triage overnight inbox</strong>
                  <div className="task-card__foot">
                    <span>18 tickets sorted</span>
                    <span>8:12 AM</span>
                  </div>
                </div>
                <div className="task-card task-card--done">
                  <span className="task-claim">
                    <BotFace bot={BOTS.theo} size={16} /> Theo
                    <i className="check-dot">
                      <Icon name="check" size={9} />
                    </i>
                  </span>
                  <strong>Pay the supplier batch</strong>
                  <div className="task-card__foot">
                    <span>6 payments</span>
                    <span>8:40 AM</span>
                  </div>
                </div>
                <div className="task-card task-card--done">
                  <span className="task-claim">
                    <BotFace bot={BOTS.mara} size={16} /> Mara
                    <i className="check-dot">
                      <Icon name="check" size={9} />
                    </i>
                  </span>
                  <strong>Post the Monday brief</strong>
                  <div className="task-card__foot">
                    <span>Sent to # general</span>
                    <span>7:45 AM</span>
                  </div>
                </div>
              </div>
            </div>
            <div className="activity-bar">
              <span className="activity-bar__label">
                <Icon name="clock" size={12} /> Activity log
              </span>
              <span>
                <b>9:12</b> Theo claimed <i>Reconcile March invoices</i>
              </span>
              <span>
                <b>9:13</b> Sana claimed <i>Update the returns page</i>
              </span>
              <span>
                <b>9:14</b> June accepted a handoff from Theo
              </span>
              <span className="activity-bar__all">Full log</span>
            </div>
          </div>

          <aside className="handoff">
            <div className="side-head">
              <strong>Handoff thread</strong>
              <span className="mini-pill">Theo → June</span>
            </div>
            <div className="handoff-job">
              <span className="handoff-job__icon">
                <Icon name="arrow" size={13} />
              </span>
              <span>
                <small>Handing off</small>
                <strong>Renewal quote — Northwind</strong>
              </span>
              <span className="mini-pill mini-pill--green">Accepted</span>
            </div>
            <div className="handoff-msg">
              <BotFace bot={BOTS.theo} size={24} />
              <div>
                <span>
                  <strong>Theo Park</strong>
                  <time>9:10 AM</time>
                </span>
                <p>
                  March close is done. Northwind&rsquo;s PO is in the folder. Use it on the renewal quote.
                </p>
              </div>
            </div>
            <div className="handoff-note">
              <Icon name="folder" size={14} />
              <span>
                <b>PO-NW-2043.pdf</b>
                <b>price-book.xlsx</b>
              </span>
              <small>
                <Icon name="eye" size={11} /> Seen by June
              </small>
            </div>
            <div className="handoff-msg">
              <BotFace bot={BOTS.june} size={24} />
              <div>
                <span>
                  <strong>June Alvarez</strong>
                  <time>9:12 AM</time>
                </span>
                <p>
                  Got it. Quote drafted at <strong>$4,800</strong>. It&rsquo;s waiting for Teck&rsquo;s
                  sign-off.
                </p>
              </div>
            </div>
            <div className="handoff-approve">
              <span>
                <small>Next step</small>
                <strong>Approve the renewal quote</strong>
              </span>
              <span className="mock-btn mock-btn--dark">For Teck</span>
            </div>
            <div className="handoff-memory">
              <span className="handoff-memory__icon">
                <Icon name="spark" size={14} />
              </span>
              <span>
                <small>Shared memory</small>
                <strong>Northwind needs a PO. Price book updated 4 March.</strong>
              </span>
            </div>
            <div className="handoff-foot">
              <Icon name="eye" size={13} /> 5 of 5 hands have seen this handoff
            </div>
          </aside>
        </div>
      </div>
    </div>
  );
}

export function BoardSection() {
  return (
    <section className="section board-section" id="board">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">One shared workspace</span>
            <h2>
              The team works together, and <em>never oversteps.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              One shared work board. A job is claimed by one hand, and every other hand can see it is taken.
              Handoffs carry a note, so nothing gets lost between desks.
            </p>
            <p>
              Every hand sees what the others are doing and what they did. One shared memory, and one log of who
              did what.
            </p>
          </div>
        </div>

        <BoardMockup />

        <div className="board-points reveal">
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="lock" size={17} />
            </span>
            <span>
              <strong>One owner per job</strong>
              <small>Claimed cards show who has it. Other hands skip them.</small>
            </span>
          </div>
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="spark" size={17} />
            </span>
            <span>
              <strong>One shared memory</strong>
              <small>Client notes and rules travel with every handoff.</small>
            </span>
          </div>
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="clock" size={17} />
            </span>
            <span>
              <strong>One log of who did what</strong>
              <small>Every claim, edit and handoff is recorded in order.</small>
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}

function HireMockup() {
  const sideBots: Array<{ bot: Bot; meta: string }> = [
    { bot: BOTS.mara, meta: 'Chief of Staff' },
    { bot: BOTS.june, meta: 'Account Executive' },
    { bot: BOTS.theo, meta: 'Bookkeeper' },
    { bot: BOTS.milo, meta: 'Support Lead' },
    { bot: BOTS.sana, meta: 'Ops Coordinator' },
    { bot: BOTS.rae, meta: 'Growth Marketer' },
    { bot: BOTS.ada, meta: 'Recruiter' },
  ];
  return (
    <div
      className="hire-stage reveal"
      role="img"
      aria-label="A company chat where Sana says the team keeps turning down design requests. She posts a job opening for a Product Designer with duties, tools, a reason, and an estimated cost of $1.40 a day. The card has a Hire Nova button. Beside it, the team sidebar shows Nova newly hired as Product Designer at the bottom of the roster."
    >
      <div className="hire-chat app-window" aria-hidden="true">
        <div className="win-chrome">
          <WindowDots />
          <span className="win-chrome__title"># leadership</span>
          <span className="win-chrome__right">You, Sana, Mara</span>
        </div>
        <div className="hire-channel">
          <strong># leadership</strong>
          <span>Growth requests and hiring</span>
        </div>
        <div className="hire-feed">
          <div className="hire-msg">
            <BotFace bot={BOTS.sana} size={28} />
            <div>
              <span>
                <strong>Sana Iqbal</strong>
                <small>Ops · 9:41 AM</small>
              </span>
              <p className="hire-bubble">
                I turned down <b>4 design requests</b> this week. We need a designer, not a longer queue.
              </p>
            </div>
          </div>

          <div className="hire-msg">
            <BotFace bot={BOTS.sana} size={28} />
            <div className="hire-msg__job">
              <span>
                <strong>Sana Iqbal</strong>
                <small>wrote a job opening · 9:42 AM</small>
              </span>
              <div className="job-opening">
                <div className="job-opening__head">
                  <span className="job-opening__label">
                    <i /> Job opening · draft
                  </span>
                  <span className="mini-pill mini-pill--orange">Needs your yes</span>
                </div>
                <h4>Product Designer</h4>
                <p className="job-opening__sub">Marketing · reports to Rae · works with June</p>
                <div className="job-opening__why">
                  <small>Why we need it</small>
                  <p>
                    12 design requests in 30 days. Landing pages and ad creative wait 4 days on average.
                  </p>
                </div>
                <div className="job-opening__cols">
                  <div>
                    <small>Duties</small>
                    <span>Landing pages</span>
                    <span>Ad creative</span>
                    <span>Brand checks</span>
                  </div>
                  <div>
                    <small>Tools</small>
                    <span>Figma</span>
                    <span>Browser</span>
                    <span>Drive</span>
                  </div>
                </div>
                <div className="job-opening__cost">
                  <span>
                    <b>$1.40 / day</b> est.
                  </span>
                  <span>Inside your $8.00 cap</span>
                </div>
                <div className="job-opening__actions">
                  <span className="mock-btn mock-btn--ghost">Not now</span>
                  <span className="mock-btn mock-btn--dark">
                    <Icon name="plus" size={12} /> Hire Nova
                  </span>
                </div>
              </div>
            </div>
          </div>
        </div>
        <div className="hire-composer">
          <span>Message # leadership…</span>
          <Icon name="arrow" size={13} />
        </div>
      </div>

      <div className="hire-side app-window" aria-hidden="true">
        <div className="hire-side__head">
          <span>Team</span>
          <span className="mini-pill">7 hands</span>
        </div>
        <ul className="hire-side__list">
          {sideBots.map(({ bot, meta }) => (
            <li key={bot.name}>
              <BotFace bot={bot} size={24} />
              <span>
                <strong>{bot.name}</strong>
                <small>{meta}</small>
              </span>
            </li>
          ))}
          <li className="is-new">
            <BotFace bot={BOTS.nova} size={24} />
            <span>
              <strong>Nova Reyes</strong>
              <small>Product Designer</small>
            </span>
            <i className="new-badge">New</i>
          </li>
        </ul>
        <div className="hire-side__foot">
          <Icon name="spark" size={12} /> Hired in 4 minutes
        </div>
      </div>
    </div>
  );
}

export function HireSection() {
  return (
    <section className="section hire-section" id="grow">
      <div className="container">
        <div className="hire-layout">
          <div className="hire-copy reveal">
            <span className="eyebrow">Room to grow</span>
            <h2>
              The company <em>grows itself.</em>
            </h2>
            <p className="lead">
              When a hand keeps getting work outside its position, it writes a job opening instead of dropping
              the work. Role, duties, tools and the reason. You say yes, and the new hand is created to fit
              the job.
            </p>
            <ol className="hire-steps">
              <li>
                <span>1</span>
                <div>
                  <strong>A hand spots the gap.</strong>
                  <p>Work outside its position is logged, not quietly ignored or crammed into the wrong desk.</p>
                </div>
              </li>
              <li>
                <span>2</span>
                <div>
                  <strong>It writes the job opening.</strong>
                  <p>The card comes with a title, duties, tools, a reason and an estimated daily cost.</p>
                </div>
              </li>
              <li>
                <span>3</span>
                <div>
                  <strong>You say yes.</strong>
                  <p>The new hand joins the roster with its own desk, its own computer and a senior buddy.</p>
                </div>
              </li>
            </ol>
            <div className="hire-limits">
              <div className="hire-limits__head">
                <Toggle on />
                <span>
                  <strong>Auto-hire inside your limits</strong>
                  <small>Off by default. Turn it on and new hands can join without waiting.</small>
                </span>
              </div>
              <div className="hire-limits__meters">
                <div>
                  <span>
                    <small>Seats</small>
                    <b>9 of 12</b>
                  </span>
                  <i>
                    <b style={{ width: '75%' }} />
                  </i>
                </div>
                <div>
                  <span>
                    <small>Daily spend</small>
                    <b>$3.20 of $8.00</b>
                  </span>
                  <i>
                    <b style={{ width: '40%' }} />
                  </i>
                </div>
              </div>
            </div>
          </div>

          <HireMockup />
        </div>
      </div>
    </section>
  );
}

function HandbookMockup() {
  return (
    <div
      className="handbook-shell window-frame reveal"
      role="img"
      aria-label="Company handbook for Acme Studio, version 14. Rule 14 is new this week and came from incident 9: refunds over $250 need a second look. The incident log says Theo refunded $320 to Acme without checking that the order was 74 days old. The rule went into the handbook and Theo has two shadow jobs. A side panel lists patterns the team noticed, such as Acme always pays late and Fridays are quiet."
    >
      <div className="app-window" aria-hidden="true">
        <div className="win-chrome">
          <WindowDots />
          <span className="win-chrome__title">Handbook — Acme Studio</span>
          <span className="win-chrome__right">v14 · Updated 8 min ago</span>
        </div>
        <div className="handbook-app">
          <aside className="hb-nav">
            <div className="rail-label">Handbook</div>
            <div className="hb-book">
              <span className="hb-book__icon">
                <Icon name="folder" size={18} />
              </span>
              <span>
                <strong>Acme Studio</strong>
                <small>v14 · 42 rules</small>
              </span>
            </div>
            <ul className="hb-chapters">
              <li>How we work</li>
              <li className="is-active">
                Money <i>14</i>
              </li>
              <li>Clients</li>
              <li>
                Incidents <i>9</i>
              </li>
              <li>
                Patterns <i>4</i>
              </li>
            </ul>
            <div className="hb-written">
              <span>
                <i className="live-dot" /> Written by the team
              </span>
              <small>Last edit by Theo at 7:52 AM</small>
            </div>
          </aside>

          <main className="hb-doc">
            <span className="eyebrow">Acme Studio handbook / Money</span>
            <h3>How we handle money</h3>
            <p className="hb-intro">
              Rules we taught, and rules we learned the hard way. Every hand reads this before it touches a
              ledger.
            </p>

            <div className="hb-rule">
              <span className="hb-rule__num">12</span>
              <p>
                Invoices go out on the <b>1st</b>. Never earlier without Teck&rsquo;s OK.
              </p>
              <span className="mini-pill">Taught by Teck</span>
            </div>
            <div className="hb-rule">
              <span className="hb-rule__num">13</span>
              <p>Every Northwind invoice needs its PO number attached.</p>
              <span className="mini-pill">Learned in March</span>
            </div>

            <div className="hb-rule hb-rule--new">
              <span className="hb-rule__num">14</span>
              <div>
                <span className="hb-new-tag">
                  <Icon name="spark" size={11} /> New this week · from INC-009
                </span>
                <h4>Refunds over $250 need a second look.</h4>
                <p>
                  Check the original order and add a note before any refund. If the order is older than 60
                  days, ask Teck first.
                </p>
                <div className="hb-rule__meta">
                  <span>
                    <BotFace bot={BOTS.theo} size={18} /> Proposed by Theo
                  </span>
                  <span>
                    <BotFace bot={BOTS.mara} size={18} /> Approved by Mara
                  </span>
                </div>
              </div>
            </div>

            <div className="incident">
              <div className="incident__head">
                <span className="incident__tag">Incident log</span>
                <span>INC-009 · 22 March, 3:14 PM</span>
                <span className="mini-pill mini-pill--green">Resolved</span>
              </div>
              <h4>A refund went out without checking the order.</h4>
              <p>
                Theo refunded $320 to Acme for a duplicate charge. The order was 74 days old, so the refund
                should have had a second look first.
              </p>
              <div className="incident__cols">
                <span>
                  <small>What happened</small>
                  Refund sent, no order check
                </span>
                <span>
                  <small>Rule added</small>
                  Handbook → Rule 14
                </span>
                <span>
                  <small>Follow-up</small>
                  2 shadow jobs for Theo
                </span>
              </div>
            </div>
          </main>

          <aside className="hb-side">
            <div className="side-head">
              <strong>Patterns noticed</strong>
              <span className="mini-pill">4</span>
            </div>
            <div className="pattern">
              <div className="pattern__top">
                <span className="pattern__face tone-orange">A</span>
                <span>
                  <strong>Acme always pays late.</strong>
                  <small>9 days on average · 6 invoices</small>
                </span>
              </div>
              <div className="pattern__bars">
                {[62, 70, 56, 78, 66, 84, 58, 74].map((h, i) => (
                  <i key={i} style={{ height: `${h}%` }} />
                ))}
              </div>
            </div>
            <div className="pattern">
              <div className="pattern__top">
                <span className="pattern__face tone-blue">F</span>
                <span>
                  <strong>Fridays are quiet.</strong>
                  <small>41% fewer support tickets · 5 weeks</small>
                </span>
              </div>
              <div className="pattern__bars pattern__bars--blue">
                {[78, 82, 70, 74, 32, 26, 24].map((h, i) => (
                  <i key={i} style={{ height: `${h}%` }} />
                ))}
              </div>
            </div>
            <div className="pattern pattern--text">
              <div className="pattern__top">
                <span className="pattern__face tone-green">N</span>
                <span>
                  <strong>Northwind needs a PO.</strong>
                  <small>Every invoice since January</small>
                </span>
              </div>
              <span className="pattern__rule">Now a rule · Rule 13</span>
            </div>
            <div className="hb-side__note">
              <Icon name="spark" size={13} />
              Patterns are suggestions. You decide what becomes a rule.
            </div>
          </aside>
        </div>
      </div>
    </div>
  );
}

export function HandbookSection() {
  return (
    <section className="section handbook-section" id="handbook">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">A company that learns</span>
            <h2>
              It gets sharper <em>every week.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              The company writes its own handbook. It starts with the rules you teach, then adds what happens
              when a hand gets something wrong.
            </p>
            <p>
              Every incident gets a short entry and a new rule, so nobody repeats it. The hands also notice
              patterns and bring them to you.
            </p>
          </div>
        </div>

        <HandbookMockup />

        <div className="handbook-points reveal">
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="shield" size={17} />
            </span>
            <span>
              <strong>A rule you teach</strong>
              <small>Say it once. It goes in the handbook with its source.</small>
            </span>
          </div>
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="alert" size={17} />
            </span>
            <span>
              <strong>An incident, written down</strong>
              <small>The hand records what happened, then writes the rule that prevents it.</small>
            </span>
          </div>
          <div className="mini-point">
            <span className="mini-point__icon">
              <Icon name="spark" size={17} />
            </span>
            <span>
              <strong>A pattern worth knowing</strong>
              <small>&ldquo;Acme always pays late.&rdquo; &ldquo;Fridays are quiet.&rdquo;</small>
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}
