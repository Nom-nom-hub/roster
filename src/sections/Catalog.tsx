import { Icon, PackIcon, WindowDots, type Tone } from '../components/art';

function ShopPreview() {
  return (
    <div className="preview-win preview-win--shop">
      <div className="preview-top">
        <WindowDots />
        <span>Today&rsquo;s orders</span>
        <i className="mini-pill mini-pill--orange">3 to pack</i>
      </div>
      <div className="shop-rows">
        {[
          ['#4820', 'Walnut shelf', 'Priya S.', 'Paid', '#b9794f'],
          ['#4821', 'Oak bookend', 'Marco D.', 'Packing', '#d7a36c'],
          ['#4822', 'Linen cushion', 'Ben L.', 'Paid', '#9ca8a1'],
        ].map(([num, name, who, status, color]) => (
          <div className="shop-row" key={num}>
            <span className="shop-thumb" style={{ background: color }} />
            <span>
              <b>
                {num} · {name}
              </b>
              <small>{who}</small>
            </span>
            <i className={`status-pill ${status === 'Paid' ? 'is-green' : 'is-orange'}`}>{status}</i>
          </div>
        ))}
      </div>
      <div className="preview-foot">
        <span>
          <i className="dot dot--green" /> Sana is packing
        </span>
        <span>2 labels ready</span>
      </div>
    </div>
  );
}

function AgencyPreview() {
  return (
    <div className="preview-win preview-win--agency">
      <div className="preview-top">
        <WindowDots />
        <span>Client board</span>
        <i className="mini-pill">4 active</i>
      </div>
      <div className="agency-body">
        <div className="agency-card agency-card--main">
          <span className="task-tag task-tag--purple">Northwind</span>
          <strong>Homepage redesign</strong>
          <small>Draft 2 · waiting for client</small>
          <div className="agency-card__bar">
            <i style={{ width: '72%' }} />
          </div>
        </div>
        <div className="agency-side">
          <div className="agency-mini">
            <span className="task-tag task-tag--orange">Acme</span>
            <b>Brand refresh</b>
            <small>Quote sent</small>
          </div>
          <div className="agency-mini">
            <span className="task-tag task-tag--green">Hartley</span>
            <b>Launch page</b>
            <small>In review</small>
          </div>
        </div>
      </div>
      <div className="preview-foot">
        <span>
          <i className="dot dot--green" /> 2 approvals waiting
        </span>
        <span>Week 13</span>
      </div>
    </div>
  );
}

function LawPreview() {
  return (
    <div className="preview-win preview-win--law">
      <div className="preview-top">
        <WindowDots />
        <span>Matters</span>
        <i className="mini-pill">6 open</i>
      </div>
      <div className="law-rows">
        <div className="law-row">
          <span className="law-doc">
            <i />
            <i />
            <i />
          </span>
          <span>
            <b>Hartley v. Cole</b>
            <small>Filing due Friday · 2 tasks left</small>
          </span>
          <i className="status-pill is-green">On track</i>
        </div>
        <div className="law-row">
          <span className="law-doc law-doc--blue">
            <i />
            <i />
            <i />
          </span>
          <span>
            <b>Northwind lease review</b>
            <small>Redlines drafted · needs sign-off</small>
          </span>
          <i className="status-pill is-orange">Review</i>
        </div>
      </div>
      <div className="law-note">
        <Icon name="lock" size={11} /> Client files stay in your folder.
      </div>
    </div>
  );
}

const PACKS: Array<{
  name: string;
  tone: Tone;
  icon: string;
  line: string;
  meta: string;
}> = [
  {
    name: 'Sales desk',
    tone: 'orange',
    icon: 'sales',
    line: 'Qualifies leads, drafts quotes and chases renewals before they go quiet.',
    meta: '2 positions · quote sign-off',
  },
  {
    name: 'Books desk',
    tone: 'green',
    icon: 'books',
    line: 'Matches invoices, closes the month and flags anything that looks odd.',
    meta: '1 position · spend cap',
  },
  {
    name: 'Support desk',
    tone: 'blue',
    icon: 'support',
    line: 'Sorts the inbox, answers from your rules and hands you every reply first.',
    meta: '2 positions · reply sign-off',
  },
  {
    name: 'Ops desk',
    tone: 'brown',
    icon: 'ops',
    line: 'Keeps the work board moving, checks stock and chases what is blocked.',
    meta: '1 position · schedule',
  },
  {
    name: 'Hiring desk',
    tone: 'pink',
    icon: 'hiring',
    line: 'Writes job openings, sorts candidates and sets up the first interview.',
    meta: '1 position · seat limits',
  },
];

function PackPreview({ kind }: { kind: string }) {
  if (kind === 'sales') {
    return (
      <div className="pack-preview pack-preview--sales">
        <div className="pack-preview__head">
          <b>Pipeline</b>
          <small>$9,240</small>
        </div>
        {[
          ['Northwind', 'Quote sent', '80%'],
          ['Acme', 'Follow up', '55%'],
          ['Hartley', 'New lead', '30%'],
        ].map(([name, stage, width]) => (
          <div className="pack-pipeline" key={name}>
            <span>
              <b>{name}</b>
              <small>{stage}</small>
            </span>
            <i>
              <em style={{ width }} />
            </i>
          </div>
        ))}
      </div>
    );
  }
  if (kind === 'books') {
    return (
      <div className="pack-preview pack-preview--books">
        <div className="pack-preview__head">
          <b>March books</b>
          <i className="status-pill is-green">14 ready</i>
        </div>
        {[
          ['Northwind', '$4,800', 'ok'],
          ['Acme Supplies', '$2,140', 'ok'],
          ['Hartley & Co.', '$1,960', 'flag'],
        ].map(([name, amount, state]) => (
          <div className="pack-line" key={name}>
            <i className={state === 'flag' ? 'is-flag' : ''}>{state === 'flag' ? '!' : <Icon name="check" size={9} />}</i>
            <span>{name}</span>
            <b>{amount}</b>
          </div>
        ))}
      </div>
    );
  }
  if (kind === 'support') {
    return (
      <div className="pack-preview pack-preview--support">
        <div className="pack-preview__head">
          <b>Inbox</b>
          <i className="status-pill is-orange">3 new</i>
        </div>
        {[
          ['Priya · Where is my order?', 'Draft ready'],
          ['Marco · Invoice question', 'Checking'],
          ['Ben · Returns label', 'Draft ready'],
        ].map(([name, status]) => (
          <div className="pack-support" key={name}>
            <i />
            <span>
              <b>{name}</b>
              <small>{status}</small>
            </span>
          </div>
        ))}
      </div>
    );
  }
  if (kind === 'ops') {
    return (
      <div className="pack-preview pack-preview--ops">
        <div className="pack-preview__head">
          <b>Today</b>
          <i className="status-pill is-orange">5 jobs</i>
        </div>
        {[
          ['08:00', 'Stock check', true],
          ['11:30', 'Returns page', false],
          ['16:00', 'Supplier follow-up', false],
        ].map(([time, name, done]) => (
          <div className="pack-ops" key={time as string}>
            <small>{time}</small>
            <span>{name}</span>
            <i className={done ? 'is-done' : ''}>{done ? <Icon name="check" size={9} /> : ''}</i>
          </div>
        ))}
      </div>
    );
  }
  return (
    <div className="pack-preview pack-preview--hiring">
      <div className="pack-preview__head">
        <b>Product Designer</b>
        <i className="status-pill is-orange">Opening</i>
      </div>
      <div className="pack-hiring">
        <span className="pack-hiring__face tone-red">N</span>
        <span>
          <b>Nova Reyes</b>
          <small>Interview · Thu 10:00</small>
        </span>
        <i className="status-pill is-green">Shortlist</i>
      </div>
      <div className="pack-hiring pack-hiring--next">
        <span className="pack-hiring__face tone-purple">J</span>
        <span>
          <b>Jon Bell</b>
          <small>Portfolio review</small>
        </span>
      </div>
    </div>
  );
}

export function CatalogSection() {
  return (
    <section className="section catalog-section" id="templates">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">Templates</span>
            <h2>
              Ready-made <em>companies.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              Do not start from a blank org chart. Pick a company that already knows the job, or add a
              department pack to the team you have.
            </p>
            <p>
              Every one is a template. Install it, then rename a hand, change a rule, add a tool or remove a
              desk.
            </p>
          </div>
        </div>

        <div className="catalog-label reveal">
          <span>Starter companies</span>
          <small>3 templates · a full team in one install</small>
        </div>
        <div className="starter-grid">
          <article className="catalog-card catalog-card--starter tone-orange reveal">
            <div className="catalog-art">
              <ShopPreview />
            </div>
            <div className="catalog-body">
              <div className="catalog-title">
                <span className="pack-icon tone-orange">
                  <PackIcon kind="shop" size={22} />
                </span>
                <div>
                  <h3>Starter Shop</h3>
                  <p>A small storefront that packs orders, answers buyers and keeps the books straight.</p>
                </div>
              </div>
              <div className="catalog-meta">
                <span>5 hands · 4 desks</span>
                <span className="mini-pill">Install &amp; edit</span>
              </div>
            </div>
          </article>

          <article className="catalog-card catalog-card--starter tone-purple reveal reveal--delay-1">
            <div className="catalog-art">
              <AgencyPreview />
            </div>
            <div className="catalog-body">
              <div className="catalog-title">
                <span className="pack-icon tone-purple">
                  <PackIcon kind="agency" size={22} />
                </span>
                <div>
                  <h3>Starter Agency</h3>
                  <p>Wins the brief, drafts the work and keeps every client project moving without the chase.</p>
                </div>
              </div>
              <div className="catalog-meta">
                <span>6 hands · 4 desks</span>
                <span className="mini-pill">Install &amp; edit</span>
              </div>
            </div>
          </article>

          <article className="catalog-card catalog-card--starter tone-blue reveal reveal--delay-2">
            <div className="catalog-art">
              <LawPreview />
            </div>
            <div className="catalog-body">
              <div className="catalog-title">
                <span className="pack-icon tone-blue">
                  <PackIcon kind="law" size={22} />
                </span>
                <div>
                  <h3>Starter Law Office</h3>
                  <p>Sorts matters, drafts paperwork and tracks every filing date. Sign-off stays with you.</p>
                </div>
              </div>
              <div className="catalog-meta">
                <span>5 hands · 4 desks</span>
                <span className="mini-pill">Install &amp; edit</span>
              </div>
            </div>
          </article>
        </div>

        <div className="catalog-label catalog-label--packs reveal">
          <span>Department packs</span>
          <small>Add one desk to any company</small>
        </div>
        <div className="pack-grid">
          {PACKS.map((pack, index) => (
            <article
              className={`pack-card tone-${pack.tone} reveal ${index === 1 ? 'reveal--delay-1' : index === 2 ? 'reveal--delay-2' : ''}`}
              key={pack.name}
            >
              <div className="pack-art">
                <span className="pack-icon">
                  <PackIcon kind={pack.icon} size={19} />
                </span>
                <PackPreview kind={pack.icon} />
              </div>
              <div className="pack-body">
                <h3>{pack.name}</h3>
                <p>{pack.line}</p>
                <small>{pack.meta}</small>
              </div>
            </article>
          ))}
        </div>

        <div className="catalog-note reveal">
          <span className="catalog-note__icon">
            <Icon name="folder" size={18} />
          </span>
          <p>
            <strong>Templates, not lock-in.</strong> Each one is a plain folder of positions, rules and
            playbooks. Install it, edit what you like, and copy the folder wherever you want.
          </p>
        </div>
      </div>
    </section>
  );
}
