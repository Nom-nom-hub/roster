import type { CSSProperties } from 'react';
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
} from '../components/art';

export function TrustSection() {
  return (
    <section className="section trust-section" id="control">
      <div className="container">
        <div className="section-head split reveal">
          <div>
            <span className="eyebrow">Clear control</span>
            <h2>
              Clear control, <em>from day one.</em>
            </h2>
          </div>
          <div className="section-side">
            <p>
              Every hand works inside the limits you set, on a machine you can open. You can see what it did,
              what it can reach and what it is waiting to do.
            </p>
            <p>No mystery. No shared passwords. No action that leaves your machine without a trace.</p>
          </div>
        </div>

        <div className="trust-grid">
          <article className="trust-card reveal">
            <div
              className="trust-art"
              role="img"
              aria-label="Theo's own machine in the acme/theo sandbox, with a browser, shell and files, 4 GB of memory, and an on switch."
            >
              <div className="machine-win" aria-hidden="true">
                <div className="machine-win__bar">
                  <span>
                    <Icon name="folder" size={13} /> acme / theo
                  </span>
                  <i className="mini-pill">Sandbox</i>
                </div>
                <div className="machine-win__body">
                  <BotFace bot={BOTS.theo} size={40} />
                  <span>
                    <strong>Theo&rsquo;s machine</strong>
                    <small>Ubuntu sandbox · 4 GB RAM</small>
                  </span>
                  <i className="live-pill">
                    <i className="live-dot" /> On
                  </i>
                </div>
                <div className="machine-win__rows">
                  <span>
                    <i className="tone-green" /> Browser
                  </span>
                  <span>
                    <i className="tone-orange" /> Shell
                  </span>
                  <span>
                    <i className="tone-purple" /> Files
                  </span>
                </div>
              </div>
            </div>
            <h3>One machine per hand.</h3>
            <p>Each hand lives in its own folder and sandbox, with its own files. Open it, inspect it, reset it.</p>
          </article>

          <article className="trust-card reveal reveal--delay-1">
            <div
              className="trust-art"
              role="img"
              aria-label="A vault on your computer with masked keys for Stripe, Gmail and the ledger. Each key is owned by you. Hands ask for access but never see the key."
            >
              <div className="vault-win" aria-hidden="true">
                <div className="vault-head">
                  <span>
                    <span className="vault-icon">
                      <Icon name="lock" size={13} />
                    </span>
                    Vault
                  </span>
                  <i className="mini-pill">On this PC</i>
                </div>
                {[
                  ['Stripe', '•••• 4f2a'],
                  ['Gmail', '•••• 91bd'],
                  ['Ledger', '•••• 7c03'],
                ].map(([name, key]) => (
                  <div className="vault-row" key={name}>
                    <span>{name}</span>
                    <code>{key}</code>
                    <i>You</i>
                  </div>
                ))}
                <div className="vault-foot">Hands ask. They never see the key.</div>
              </div>
            </div>
            <h3>Credentials stay with you.</h3>
            <p>
              Keys and logins live in your vault, not in a hand&rsquo;s memory. Each hand gets a narrow,
              logged permission for one tool.
            </p>
          </article>

          <article className="trust-card reveal reveal--delay-2">
            <div
              className="trust-art"
              role="img"
              aria-label="An approval request from Rae at Marketing: publish Friday's post? It has Approve, Edit and Discard choices."
            >
              <div className="trust-approval" aria-hidden="true">
                <div className="trust-approval__head">
                  <span>
                    <i className="trust-approval__face tone-pink" /> Rae · Marketing
                  </span>
                  <i className="mini-pill mini-pill--orange">Waiting on you</i>
                </div>
                <strong>Publish Friday&rsquo;s post?</strong>
                <small>1 image · 1 caption · scheduled for 09:00</small>
                <div className="trust-approval__chips">
                  <span>Send</span>
                  <span>Spend</span>
                  <span>Delete</span>
                  <span>Publish</span>
                </div>
                <div className="trust-approval__buttons">
                  <i className="mock-btn mock-btn--dark">Approve</i>
                  <i className="mock-btn">Edit</i>
                  <i className="mock-btn mock-btn--ghost">Discard</i>
                </div>
              </div>
            </div>
            <h3>Approval before anything ships.</h3>
            <p>
              Anything that sends, spends, deletes or publishes waits for you in chat. One click approves it,
              or stops it.
            </p>
          </article>

          <article className="trust-card reveal reveal--delay-2">
            <div
              className="trust-art"
              role="img"
              aria-label="An activity log with 1,284 actions today. Each action has a screenshot thumbnail, a time and a short note, such as Theo matching invoice 1042 and attaching a receipt."
            >
              <div className="log-win" aria-hidden="true">
                <div className="log-head">
                  <span>Activity</span>
                  <i className="mini-pill">1,284 today</i>
                </div>
                <div className="log-row">
                  <span className="log-thumb log-thumb--green">
                    <i />
                    <i />
                    <i />
                  </span>
                  <span>
                    <b>Matched invoice #1042</b>
                    <small>Theo · 09:42:18</small>
                  </span>
                  <Icon name="eye" size={13} />
                </div>
                <div className="log-row">
                  <span className="log-thumb log-thumb--blue">
                    <i />
                    <i />
                    <i />
                  </span>
                  <span>
                    <b>Drafted a reply to Priya</b>
                    <small>Milo · 09:43:02</small>
                  </span>
                  <Icon name="eye" size={13} />
                </div>
                <div className="log-row">
                  <span className="log-thumb log-thumb--orange">
                    <i />
                    <i />
                    <i />
                  </span>
                  <span>
                    <b>Opened the Northwind price book</b>
                    <small>June · 09:43:40</small>
                  </span>
                  <Icon name="eye" size={13} />
                </div>
                <div className="log-foot">
                  <Icon name="check" size={12} /> Screenshot saved with every action
                </div>
              </div>
            </div>
            <h3>Every action has a receipt.</h3>
            <p>
              Each click, file and send is logged with a screenshot, so you can see exactly what a hand did and
              when.
            </p>
          </article>
        </div>

        <div className="opensource-banner reveal">
          <div className="opensource-copy">
            <span className="eyebrow eyebrow--light">Open source</span>
            <h3>
              The whole company is <em>a folder.</em>
            </h3>
            <p>
              Roster is free and open source. Your company lives in one folder you can copy, back up, hand to
              a friend or fork. No lock-in. No seat fees. No one between you and your team.
            </p>
            <div className="opensource-actions">
              <a className="btn btn--light btn--lg" href={GITHUB_URL} target="_blank" rel="noreferrer">
                Read the source <Icon name="arrowUpRight" size={17} />
              </a>
              <span>MIT licensed · fork it, change it, make it yours</span>
            </div>
          </div>
          <div
            className="tree-card"
            role="img"
            aria-label="Example company folder named acme-roster, containing roster.json for the team, handbook.md for the rules, a jobs folder, an approvals folder, a hands folder with a separate folder for Theo and June, and a logs folder with every action and screenshot."
          >
            <div className="tree-head" aria-hidden="true">
              <WindowDots />
              <span>acme-roster/</span>
              <i className="mini-pill">Your company</i>
            </div>
            <div className="tree-code" aria-hidden="true">
              <div>
                <b>acme-roster/</b>
              </div>
              <div>
                <i>├─</i> <span className="t-strong">roster.json</span> <em>your team and positions</em>
              </div>
              <div>
                <i>├─</i> <span className="t-strong">handbook.md</span> <em>rules it learned</em>
              </div>
              <div>
                <i>├─</i> <span className="t-strong">jobs/</span> <em>open work and claims</em>
              </div>
              <div>
                <i>├─</i> <span className="t-strong">approvals/</span> <em>waiting on you</em>
              </div>
              <div>
                <i>├─</i> <span className="t-strong">hands/</span>
              </div>
              <div className="t-indent">
                <i>├─</i> <span className="t-strong">theo/</span> <em>machine + memory</em>
              </div>
              <div className="t-indent">
                <i>└─</i> <span className="t-strong">june/</span> <em>machine + memory</em>
              </div>
              <div>
                <i>└─</i> <span className="t-strong">logs/</span> <em>every action + screenshot</em>
              </div>
            </div>
            <div className="tree-foot" aria-hidden="true">
              <span>
                <i className="dot dot--green" /> Yours to copy, back up or fork
              </span>
              <span>~ 42 MB</span>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

export function DaySection() {
  return (
    <section className="section day-section" id="day">
      <div className="container">
        <div className="day-layout">
          <div className="day-copy reveal">
            <span className="eyebrow">Your day</span>
            <h2>
              A morning briefing. <em>Then the company follows you.</em>
            </h2>
            <p className="lead">
              Every morning Roster posts what got done overnight, what is blocked and which approvals are
              waiting. The same brief follows you to your phone.
            </p>

            <div className="morning-card" role="img" aria-label="Morning brief for Monday. Done overnight: 14 invoices matched, 3 replies drafted and 2 jobs closed. Blocked: 1 refund needs a second look. Waiting on you: 2 approvals, worth $18,560.">
              <div className="morning-card__head" aria-hidden="true">
                <span>
                  <span className="morning-card__sun">
                    <Icon name="spark" size={14} />
                  </span>
                  Monday brief
                </span>
                <small>7:42 AM · 3 min read</small>
              </div>
              <div className="morning-row" aria-hidden="true">
                <span className="morning-row__icon morning-row__icon--green">
                  <Icon name="check" size={14} />
                </span>
                <span>
                  <strong>Done overnight</strong>
                  <p>14 invoices matched · 3 replies drafted · 2 jobs closed</p>
                </span>
                <span className="morning-row__faces">
                  <BotFace bot={BOTS.theo} size={22} />
                  <BotFace bot={BOTS.milo} size={22} />
                  <BotFace bot={BOTS.sana} size={22} />
                </span>
              </div>
              <div className="morning-row" aria-hidden="true">
                <span className="morning-row__icon morning-row__icon--orange">
                  <Icon name="alert" size={14} />
                </span>
                <span>
                  <strong>Blocked</strong>
                  <p>1 refund over $250 needs a second look before it goes out</p>
                </span>
                <span className="mini-pill mini-pill--orange">1 item</span>
              </div>
              <div className="morning-row" aria-hidden="true">
                <span className="morning-row__icon morning-row__icon--ink">
                  <Icon name="lock" size={14} />
                </span>
                <span>
                  <strong>Waiting on you</strong>
                  <p>2 approvals: send 14 invoices, refund $320 to Acme</p>
                </span>
                <span className="mini-pill">2 items</span>
              </div>
            </div>

            <div className="day-pills">
              <span>
                <Icon name="lock" size={14} /> Approve from bed
              </span>
              <span>
                <Icon name="mail" size={14} /> Read the briefing on the train
              </span>
            </div>
          </div>

          <div className="day-visual reveal reveal--delay-1">
            <div className="phone-stage">
              <div className="phone-note phone-note--top" aria-hidden="true">
              <span className="phone-note__icon">
                <Icon name="spark" size={15} />
              </span>
              <span>
                <small>7:42 AM</small>
                <strong>Morning brief is ready</strong>
              </span>
            </div>

            <div
              className="phone"
              role="img"
              aria-label="A phone showing the Roster morning brief. It says good morning to Teck, shows 14 jobs done overnight, two approvals with approve and review buttons, and one blocked item: Northwind's PO is missing, which June is chasing. Tabs at the bottom show Home, Jobs, Approvals and Team."
            >
              <div className="phone__frame" aria-hidden="true">
                <span className="phone__island" />
                <div className="phone__screen">
                  <div className="phone__status">
                    <span>7:42</span>
                    <span className="phone__status-icons">
                      <i className="phone-signal">
                        <b />
                        <b />
                        <b />
                        <b />
                      </i>
                      <i className="phone-battery">
                        <b />
                      </i>
                    </span>
                  </div>
                  <div className="phone__head">
                    <span>
                      <small>Monday, 24 March</small>
                      <strong>Morning, Teck.</strong>
                    </span>
                    <HumanFace size={36} />
                  </div>

                  <div className="phone-brief">
                    <div className="phone-brief__head">
                      <span>Your morning brief</span>
                      <i className="mini-pill mini-pill--green">2 min</i>
                    </div>
                    <div className="pb-section">
                      <span className="pb-label">
                        <i className="pb-icon pb-icon--green">
                          <Icon name="check" size={11} />
                        </i>
                        Done overnight
                      </span>
                      <div className="pb-done">
                        <strong>14 jobs finished</strong>
                        <span>14 invoices matched</span>
                        <span>3 replies drafted</span>
                        <span>2 jobs closed</span>
                      </div>
                      <div className="pb-faces">
                        <BotFace bot={BOTS.theo} size={20} />
                        <BotFace bot={BOTS.milo} size={20} />
                        <BotFace bot={BOTS.sana} size={20} />
                        <small>and 3 more hands worked</small>
                      </div>
                    </div>
                    <div className="pb-section">
                      <span className="pb-label">
                        <i className="pb-icon pb-icon--orange">
                          <Icon name="lock" size={11} />
                        </i>
                        Needs your yes
                      </span>
                      <div className="pb-approval">
                        <span>
                          <strong>Send 14 invoices</strong>
                          <small>$18,240 · Theo</small>
                        </span>
                        <i>Approve</i>
                      </div>
                      <div className="pb-approval">
                        <span>
                          <strong>Refund $320 to Acme</strong>
                          <small>Order 74 days old · Theo</small>
                        </span>
                        <i className="pb-approval__review">Review</i>
                      </div>
                    </div>
                    <div className="pb-section pb-section--last">
                      <span className="pb-label">
                        <i className="pb-icon pb-icon--red">
                          <Icon name="alert" size={11} />
                        </i>
                        Blocked
                      </span>
                      <div className="pb-blocked">
                        <BotFace bot={BOTS.june} size={22} />
                        <span>
                          <strong>Northwind&rsquo;s PO is missing</strong>
                          <small>June is chasing it. The quote is ready.</small>
                        </span>
                      </div>
                    </div>
                  </div>

                  <div className="phone-ask">
                    <span>Ask the company…</span>
                    <i>
                      <Icon name="arrow" size={13} />
                    </i>
                  </div>
                  <div className="phone-tabs">
                    <span className="is-active">
                      <Icon name="spark" size={15} /> Home
                    </span>
                    <span>
                      <Icon name="folder" size={15} /> Jobs
                    </span>
                    <span>
                      <Icon name="lock" size={15} /> Approvals <em>2</em>
                    </span>
                    <span>
                      <Icon name="eye" size={15} /> Team
                    </span>
                  </div>
                </div>
              </div>
            </div>

              <div className="phone-note phone-note--bottom" aria-hidden="true">
                <span className="phone-note__icon phone-note__icon--green">
                  <Icon name="check" size={15} />
                </span>
                <span>
                  <small>Approved from bed</small>
                  <strong>14 invoices sent · 7:48 AM</strong>
                </span>
              </div>
            </div>
            <div className="phone-caption">Your phone · the same company, the same rules</div>
          </div>
        </div>
      </div>
    </section>
  );
}

const CTA_FACES: Array<{ bot: Bot; size: number; tilt: number }> = [
  { bot: BOTS.sana, size: 58, tilt: -8 },
  { bot: BOTS.june, size: 72, tilt: 5 },
  { bot: BOTS.nova, size: 60, tilt: -4 },
  { bot: BOTS.theo, size: 78, tilt: 6 },
  { bot: BOTS.mara, size: 84, tilt: -3 },
  { bot: BOTS.milo, size: 70, tilt: 7 },
  { bot: BOTS.rae, size: 62, tilt: -6 },
  { bot: BOTS.ada, size: 56, tilt: 5 },
];

export function CtaSection() {
  return (
    <section className="cta-section" id="download">
      <div className="container">
        <div className="cta-panel reveal">
          <span className="cta-spark cta-spark--one" aria-hidden="true" />
          <span className="cta-spark cta-spark--two" aria-hidden="true" />
          <span className="eyebrow">Free · open source · yours</span>
          <h2>
            Hire your <em>first hand.</em>
          </h2>
          <p>
            Install Roster, pick a template and give your first hand a real job. It takes minutes. No card, no
            cloud account, no seat fee.
          </p>
          <div className="cta-actions">
            <a className="btn btn--dark btn--lg" href={RELEASES_URL} target="_blank" rel="noreferrer">
              <Icon name="download" size={18} /> Download for Windows
            </a>
            <a className="btn btn--ghost btn--lg" href={GITHUB_URL} target="_blank" rel="noreferrer">
              View on GitHub <Icon name="arrowUpRight" size={17} />
            </a>
          </div>
          <div className="cta-platforms">
            <span>Windows</span>
            <i />
            <span>macOS</span>
            <i />
            <span>Linux</span>
            <i />
            <span>Free forever</span>
          </div>
          <div className="cta-team" aria-hidden="true">
            {CTA_FACES.map(({ bot, size, tilt }) => (
              <span
                key={`cta-${bot.name}`}
                className="cta-team__face"
                style={{ '--tilt': `${tilt}deg`, '--size': `${size}px` } as CSSProperties}
              >
                <BotFace bot={bot} size={size} />
              </span>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}

export function Footer() {
  return (
    <footer className="footer">
      <div className="container">
        <div className="footer__top">
          <div className="footer__brand">
            <Logo />
            <p>Your company of AI hands. Free and open source, on your own computer.</p>
            <a className="footer__repo" href={GITHUB_URL} target="_blank" rel="noreferrer">
              github.com/Nom-nom-hub/roster <Icon name="arrowUpRight" size={14} />
            </a>
          </div>
          <div className="footer__cols">
            <div>
              <span>Product</span>
              <a href="#team">Home base</a>
              <a href="#features">Teammates</a>
              <a href="#company">The company</a>
              <a href="#templates">Templates</a>
              <a href="#control">Clear control</a>
            </div>
            <div>
              <span>Open source</span>
              <a href={GITHUB_URL} target="_blank" rel="noreferrer">
                GitHub
              </a>
              <a href={RELEASES_URL} target="_blank" rel="noreferrer">
                Releases
              </a>
              <a href={`${GITHUB_URL}/issues`} target="_blank" rel="noreferrer">
                Issues
              </a>
              <a href={`${GITHUB_URL}/blob/main/LICENSE`} target="_blank" rel="noreferrer">
                MIT license
              </a>
            </div>
          </div>
        </div>
        <div className="footer__bottom">
          <span>© 2026 Roster contributors</span>
          <span className="footer__middle">No accounts. No tracking. No seat fees.</span>
          <a href="#top">
            Back to top <Icon name="arrow" size={14} className="icon--up" />
          </a>
        </div>
      </div>
    </footer>
  );
}
