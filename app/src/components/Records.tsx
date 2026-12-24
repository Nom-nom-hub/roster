import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type {
  CompanyState,
  Invoice,
  OpsOrder,
  OpsSchedule,
  SalesContact,
  SalesDeal,
  SpendEntry,
  Supplier,
  SupportRefund,
  SupportTicket,
  TicketNote,
} from '../types';
import { formatWhen, money, readableDate, todayIso } from '../lib/format';
import { Icon } from './BotFace';

export type RecordsTab = 'sales' | 'support' | 'finance' | 'ops';

export interface RecordsFocus {
  tab: RecordsTab;
  refKind: string;
  refId: string;
}

const TABS: Array<{ id: RecordsTab; label: string }> = [
  { id: 'sales', label: 'Sales' },
  { id: 'support', label: 'Support' },
  { id: 'finance', label: 'Finance' },
  { id: 'ops', label: 'Ops' },
];

const RECORD_KIND_TAB: Record<string, RecordsTab> = {
  contact: 'sales',
  deal: 'sales',
  ticket: 'support',
  refund: 'support',
  spend: 'finance',
  invoice: 'finance',
  supplier: 'ops',
  order: 'ops',
  schedule: 'ops',
  blocker: 'ops',
};

export function recordsTabForRefKind(refKind: string): RecordsTab | null {
  return RECORD_KIND_TAB[refKind] ?? null;
}

function matches(haystack: Array<string | number | undefined | null>, query: string): boolean {
  if (!query) return true;
  const q = query.toLowerCase();
  return haystack.some((part) => String(part ?? '').toLowerCase().includes(q));
}

function dealIsOverdue(deal: SalesDeal, today: string): boolean {
  if (!deal.nextFollowUp) return false;
  if (deal.stage === 'won' || deal.stage === 'lost') return false;
  return deal.nextFollowUp < today;
}

function stageLabel(stage: string): string {
  switch (stage) {
    case 'new':
      return 'New';
    case 'talking':
      return 'Talking';
    case 'quoted':
      return 'Quoted';
    case 'won':
      return 'Won';
    case 'lost':
      return 'Lost';
    default:
      return stage;
  }
}

function ticketStatusLabel(status: string): string {
  switch (status) {
    case 'open':
      return 'Open';
    case 'waiting':
      return 'Waiting';
    case 'solved':
      return 'Solved';
    default:
      return status;
  }
}

function invoiceStatusLabel(status: string): string {
  switch (status) {
    case 'unpaid':
      return 'Unpaid';
    case 'paid':
      return 'Paid';
    case 'overdue':
      return 'Overdue';
    default:
      return status;
  }
}

function orderStatusLabel(status: string): string {
  switch (status) {
    case 'planned':
      return 'Planned';
    case 'ordered':
      return 'Ordered';
    case 'shipped':
      return 'Shipped';
    case 'received':
      return 'Received';
    case 'cancelled':
      return 'Cancelled';
    default:
      return status;
  }
}

function Badge({ kind, children }: { kind: string; children: ReactNode }) {
  return <span className={`records-badge records-badge--${kind}`}>{children}</span>;
}

function Fields({ items }: { items: Array<{ label: string; value: ReactNode }> }) {
  return (
    <dl className="records-fields">
      {items.map((item, index) => (
        <div className="records-field" key={`${item.label}-${index}`}>
          <dt>{item.label}</dt>
          <dd>{item.value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Row({
  rowKey,
  elementId,
  title,
  meta,
  badges,
  open,
  focused,
  onToggle,
  children,
}: {
  rowKey: string;
  elementId: string;
  title: ReactNode;
  meta: ReactNode;
  badges?: ReactNode;
  open: boolean;
  focused: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  return (
    <li
      id={elementId}
      data-row-key={rowKey}
      className={`records-row-wrap ${open ? 'is-open' : ''} ${focused ? 'is-focused' : ''}`}
    >
      <button type="button" className="records-row" aria-expanded={open} onClick={onToggle}>
        <span className="records-row__main">
          <strong className="records-row__title">{title}</strong>
          <span className="records-row__meta">{meta}</span>
        </span>
        <span className="records-row__side">
          {badges}
          <Icon name="chevron" size={14} />
        </span>
      </button>
      {open ? <div className="records-row__detail">{children}</div> : null}
    </li>
  );
}

function EmptyState({ sentence, onOpenChat }: { sentence: string; onOpenChat?: () => void }) {
  return (
    <div className="records-empty" role="status">
      <Icon name="folder" size={18} />
      <strong>Nothing here yet.</strong>
      <p>{sentence}</p>
      {onOpenChat ? (
        <button type="button" className="btn btn--dark btn--small" onClick={onOpenChat}>
          Ask a hand in chat
        </button>
      ) : null}
    </div>
  );
}

function NoMatches({ onClear }: { onClear: () => void }) {
  return (
    <div className="records-empty" role="status">
      <Icon name="eye" size={18} />
      <strong>Nothing matches your search.</strong>
      <p>Try a different word, or clear the search to see every record.</p>
      <button type="button" className="btn btn--dark btn--small" onClick={onClear}>
        Clear search
      </button>
    </div>
  );
}

function Section({ title, count, children }: { title: string; count: number; children: ReactNode }) {
  return (
    <section className="records-section" aria-label={title}>
      <header className="records-section__head">
        <h2>{title}</h2>
        <span className="mini-pill">{count}</span>
      </header>
      {children}
    </section>
  );
}

/**
 * Read-only records for each hand role. Sales, Support, Finance and Ops each
 * have their own tab: search, plain empty states, row details and readable
 * money and dates. Records are written by the hands through their tools.
 */
export function Records({
  state,
  focus,
  onOpenCard,
  onOpenChat,
}: {
  state: CompanyState;
  focus?: RecordsFocus | null;
  onOpenCard?: (id: number) => void;
  onOpenChat?: () => void;
}) {
  const [tab, setTab] = useState<RecordsTab>(focus?.tab ?? 'sales');
  const [search, setSearch] = useState('');
  const [openKey, setOpenKey] = useState<string | null>(null);
  const [focusKey, setFocusKey] = useState<string | null>(null);
  const lastFocus = useRef<RecordsFocus | null>(null);

  const sales = state.sales ?? { contacts: [], deals: [] };
  const support = state.support ?? { tickets: [], refunds: [] };
  const finance = state.finance ?? { spend: [], invoices: [] };
  const ops = state.ops ?? { suppliers: [], orders: [], schedules: [], blocker: { line: '', updatedAt: 0, updatedBy: '' } };

  // A row opened from the Audit page switches the tab and opens that record.
  useEffect(() => {
    if (!focus || lastFocus.current === focus) return;
    lastFocus.current = focus;
    setTab(focus.tab);
    setSearch('');
    const key = `${focus.refKind}:${focus.refId}`;
    setFocusKey(key);
    setOpenKey(key);
    const elementId = focus.refKind === 'blocker' ? 'record-blocker-current' : `record-${focus.refKind}-${focus.refId}`;
    const timer = window.setTimeout(() => {
      const el = document.getElementById(elementId);
      if (el) {
        el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
        el.classList.add('is-focused');
      }
    }, 60);
    const clear = window.setTimeout(() => setFocusKey(null), 2600);
    return () => {
      window.clearTimeout(timer);
      window.clearTimeout(clear);
    };
  }, [focus]);

  const query = search.trim();
  const today = todayIso();

  const counts = useMemo(() => {
    const salesCount = sales.contacts.length + sales.deals.length;
    const supportCount = support.tickets.length + support.refunds.length;
    const financeCount = finance.spend.length + finance.invoices.length;
    const opsCount = ops.suppliers.length + ops.orders.length + ops.schedules.length;
    return { sales: salesCount, support: supportCount, finance: financeCount, ops: opsCount };
  }, [sales, support, finance, ops]);

  const toggle = (key: string) => setOpenKey((current) => (current === key ? null : key));

  const isOpen = (key: string) => openKey === key;
  const isFocused = (key: string) => focusKey === key;

  /* ------------------------------------------------------------------ sales */

  const salesDeals = useMemo(() => {
    const list = sales.deals.filter((d) =>
      matches([d.title, d.contactName, d.stage, d.quote, d.nextFollowUp], query),
    );
    return [...list].sort((a, b) => {
      const aEmpty = !a.nextFollowUp;
      const bEmpty = !b.nextFollowUp;
      if (aEmpty !== bEmpty) return aEmpty ? 1 : -1;
      if (a.nextFollowUp !== b.nextFollowUp) return a.nextFollowUp < b.nextFollowUp ? -1 : 1;
      return a.id - b.id;
    });
  }, [sales.deals, query]);

  const salesContacts = useMemo(
    () =>
      sales.contacts
        .filter((c) => matches([c.name, c.company, c.email, c.phone, c.notes, c.nextFollowUp], query))
        .sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id),
    [sales.contacts, query],
  );

  const salesQuotes = useMemo(
    () =>
      sales.deals
        .filter((d) => d.quote.trim().length > 0)
        .filter((d) => matches([d.title, d.contactName, d.quote, d.stage], query))
        .sort((a, b) => a.id - b.id),
    [sales.deals, query],
  );

  const renderSales = () => {
    if (counts.sales === 0) {
      return <EmptyState sentence="No sales records yet. When the Sales hand adds contacts, deals or quotes, they show here." onOpenChat={onOpenChat} />;
    }
    if (salesDeals.length + salesContacts.length + salesQuotes.length === 0) {
      return <NoMatches onClear={() => setSearch('')} />;
    }
    const dealRow = (deal: SalesDeal, quoteView = false) => {
      const overdue = dealIsOverdue(deal, today);
      const key = `${quoteView ? 'quote' : 'deal'}:${deal.id}`;
      const elementId = quoteView ? `record-dealquote-${deal.id}` : `record-deal-${deal.id}`;
      return (
        <Row
          key={key}
          rowKey={key}
          elementId={elementId}
          title={deal.title}
          meta={
            <>
              {deal.contactName || 'No contact'} · {money(deal.value)} · Follow-up: {readableDate(deal.nextFollowUp)}
            </>
          }
          badges={
            <>
              {overdue ? <Badge kind="overdue">Overdue</Badge> : null}
              <Badge kind={`stage-${deal.stage}`}>{stageLabel(deal.stage)}</Badge>
            </>
          }
          open={isOpen(key)}
          focused={isFocused(key)}
          onToggle={() => toggle(key)}
        >
          <Fields
            items={[
              { label: 'Contact', value: deal.contactName || 'No contact' },
              { label: 'Stage', value: stageLabel(deal.stage) },
              { label: 'Value', value: money(deal.value) },
              {
                label: 'Next follow-up',
                value: (
                  <>
                    {readableDate(deal.nextFollowUp)}
                    {overdue ? (
                      <>
                        {' '}
                        <Badge kind="overdue">Overdue</Badge>
                      </>
                    ) : null}
                  </>
                ),
              },
              ...(deal.quote.trim()
                ? [{ label: 'Quote', value: <span className="records-quote">{deal.quote}</span> }]
                : []),
            ]}
          />
        </Row>
      );
    };
    const contactRow = (contact: SalesContact) => {
      const key = `contact:${contact.id}`;
      return (
        <Row
          key={key}
          rowKey={key}
          elementId={`record-contact-${contact.id}`}
          title={contact.name}
          meta={
            <>
              {contact.company || 'No company'} · Last contact: {readableDate(contact.lastContact)} · Next follow-up:{' '}
              {readableDate(contact.nextFollowUp)}
            </>
          }
          open={isOpen(key)}
          focused={isFocused(key)}
          onToggle={() => toggle(key)}
        >
          <Fields
            items={[
              { label: 'Company', value: contact.company || 'Not set' },
              { label: 'Email', value: contact.email || 'Not set' },
              { label: 'Phone', value: contact.phone || 'Not set' },
              { label: 'Last contact', value: readableDate(contact.lastContact) },
              { label: 'Next follow-up', value: readableDate(contact.nextFollowUp) },
              { label: 'Notes', value: contact.notes || 'No notes.' },
            ]}
          />
        </Row>
      );
    };
    return (
      <>
        <Section title="Deals" count={salesDeals.length}>
          {salesDeals.length === 0 ? (
            <p className="records-none">No deals match.</p>
          ) : (
            <ul className="records-list">{salesDeals.map((deal) => dealRow(deal))}</ul>
          )}
        </Section>
        <Section title="Contacts" count={salesContacts.length}>
          {salesContacts.length === 0 ? (
            <p className="records-none">No contacts match.</p>
          ) : (
            <ul className="records-list">{salesContacts.map((contact) => contactRow(contact))}</ul>
          )}
        </Section>
        <Section title="Quotes" count={salesQuotes.length}>
          {salesQuotes.length === 0 ? (
            <p className="records-none">No quotes yet. A deal with quote text shows here.</p>
          ) : (
            <ul className="records-list">{salesQuotes.map((deal) => dealRow(deal, true))}</ul>
          )}
        </Section>
      </>
    );
  };

  /* ---------------------------------------------------------------- support */

  const supportTickets = useMemo(
    () =>
      support.tickets
        .filter((t) =>
          matches(
            [t.subject, t.requester, t.status, t.openedDate, ...t.notes.map((n) => n.content), ...t.notes.map((n) => n.author)],
            query,
          ),
        )
        .sort((a, b) => {
          const rank = (s: string) => (s === 'open' ? 0 : s === 'waiting' ? 1 : 2);
          const diff = rank(a.status) - rank(b.status);
          if (diff !== 0) return diff;
          return b.id - a.id;
        }),
    [support.tickets, query],
  );

  const supportRefunds = useMemo(
    () =>
      support.refunds
        .filter((r) => matches([r.note, r.actor, `ticket ${r.ticketId}`, r.amount.toFixed(2)], query))
        .sort((a, b) => b.id - a.id),
    [support.refunds, query],
  );

  const renderSupport = () => {
    if (counts.support === 0) {
      return <EmptyState sentence="No support records yet. When the Support hand opens tickets or logs refunds, they show here." onOpenChat={onOpenChat} />;
    }
    if (supportTickets.length + supportRefunds.length === 0) {
      return <NoMatches onClear={() => setSearch('')} />;
    }
    return (
      <>
        <Section title="Tickets" count={supportTickets.length}>
          {supportTickets.length === 0 ? (
            <p className="records-none">No tickets match.</p>
          ) : (
            <ul className="records-list">
              {supportTickets.map((ticket: SupportTicket) => {
                const key = `ticket:${ticket.id}`;
                return (
                  <Row
                    key={key}
                    rowKey={key}
                    elementId={`record-ticket-${ticket.id}`}
                    title={ticket.subject}
                    meta={
                      <>
                        {ticket.requester || 'Unknown requester'} · Opened {readableDate(ticket.openedDate)} ·{' '}
                        {ticket.notes.length} {ticket.notes.length === 1 ? 'note' : 'notes'}
                      </>
                    }
                    badges={
                      <>
                        {ticket.escalated ? <Badge kind="escalated">Escalated</Badge> : null}
                        <Badge kind={`ticket-${ticket.status}`}>{ticketStatusLabel(ticket.status)}</Badge>
                      </>
                    }
                    open={isOpen(key)}
                    focused={isFocused(key)}
                    onToggle={() => toggle(key)}
                  >
                    <Fields
                      items={[
                        { label: 'Requester', value: ticket.requester || 'Not set' },
                        { label: 'Opened', value: readableDate(ticket.openedDate) },
                        { label: 'Status', value: ticketStatusLabel(ticket.status) },
                        {
                          label: 'Escalation',
                          value: ticket.escalated ? (
                            <span className="records-escalation">
                              Escalated to the owner
                              {ticket.escalationApprovalId != null ? (
                                <>
                                  {' '}
                                  on card #{ticket.escalationApprovalId}{' '}
                                  {onOpenCard ? (
                                    <button
                                      type="button"
                                      className="btn btn--dark btn--small records-open-card"
                                      onClick={() => onOpenCard(ticket.escalationApprovalId as number)}
                                    >
                                      Open card
                                    </button>
                                  ) : (
                                    <span>— card #{ticket.escalationApprovalId}</span>
                                  )}
                                </>
                              ) : null}
                            </span>
                          ) : (
                            'Not escalated'
                          ),
                        },
                      ]}
                    />
                    <div className="records-thread">
                      <span className="field__label">Thread of notes</span>
                      {ticket.notes.length === 0 ? (
                        <p className="records-none">No notes on this ticket yet.</p>
                      ) : (
                        <ol className="records-notes">
                          {[...ticket.notes]
                            .sort((a, b) => a.createdAt - b.createdAt || a.id - b.id)
                            .map((note: TicketNote) => (
                              <li key={note.id} className="records-note">
                                <div className="records-note__head">
                                  <b>{note.author || 'Support'}</b>
                                  <span>{formatWhen(note.createdAt)}</span>
                                </div>
                                <p>{note.content}</p>
                              </li>
                            ))}
                        </ol>
                      )}
                    </div>
                  </Row>
                );
              })}
            </ul>
          )}
        </Section>
        <Section title="Refunds" count={supportRefunds.length}>
          {supportRefunds.length === 0 ? (
            <p className="records-none">No refunds logged.</p>
          ) : (
            <ul className="records-list">
              {supportRefunds.map((refund: SupportRefund) => {
                const key = `refund:${refund.id}`;
                return (
                  <Row
                    key={key}
                    rowKey={key}
                    elementId={`record-refund-${refund.id}`}
                    title={`Refund ${money(refund.amount)} · Ticket #${refund.ticketId}`}
                    meta={
                      <>
                        {refund.note || 'No note'} · {refund.actor || 'Support'}
                      </>
                    }
                    badges={<Badge kind="refund">Under $250</Badge>}
                    open={isOpen(key)}
                    focused={isFocused(key)}
                    onToggle={() => toggle(key)}
                  >
                    <Fields
                      items={[
                        { label: 'Amount', value: money(refund.amount) },
                        { label: 'Ticket', value: `Ticket #${refund.ticketId}` },
                        { label: 'Logged by', value: refund.actor || 'Support' },
                        { label: 'When', value: formatWhen(refund.createdAt) },
                        { label: 'Note', value: refund.note || 'No note.' },
                      ]}
                    />
                  </Row>
                );
              })}
            </ul>
          )}
        </Section>
      </>
    );
  };

  /* ---------------------------------------------------------------- finance */

  const monthKey = today.slice(0, 7);
  const monthSpend = useMemo(
    () => finance.spend.filter((entry) => (entry.date ?? '').startsWith(monthKey)).reduce((sum, entry) => sum + (Number.isFinite(entry.amount) ? entry.amount : 0), 0),
    [finance.spend, monthKey],
  );

  const financeSpend = useMemo(
    () =>
      finance.spend
        .filter((entry) => matches([entry.vendor, entry.category, entry.note, entry.date, entry.actor], query))
        .sort((a, b) => (a.date === b.date ? b.id - a.id : a.date < b.date ? 1 : -1)),
    [finance.spend, query],
  );

  const financeInvoices = useMemo(
    () =>
      finance.invoices
        .filter((inv) => matches([inv.number, inv.client, inv.status, inv.dueDate], query))
        .sort((a, b) => b.id - a.id),
    [finance.invoices, query],
  );

  const renderFinance = () => {
    if (counts.finance === 0) {
      return <EmptyState sentence="No finance records yet. When the Finance hand adds spend or invoices, they show here." onOpenChat={onOpenChat} />;
    }
    if (financeSpend.length + financeInvoices.length === 0) {
      return <NoMatches onClear={() => setSearch('')} />;
    }
    return (
      <>
        <div className="records-total" id="records-month-total" aria-label="Spend this month">
          <span className="records-total__label">Spent this month</span>
          <strong className="records-total__value">{money(monthSpend)}</strong>
          <span className="records-total__hint">
            {finance.spend.filter((e) => (e.date ?? '').startsWith(monthKey)).length} entries in {monthKey}
          </span>
        </div>
        <Section title="Spend" count={financeSpend.length}>
          {financeSpend.length === 0 ? (
            <p className="records-none">No spend entries match.</p>
          ) : (
            <ul className="records-list">
              {financeSpend.map((entry: SpendEntry) => {
                const key = `spend:${entry.id}`;
                return (
                  <Row
                    key={key}
                    rowKey={key}
                    elementId={`record-spend-${entry.id}`}
                    title={entry.vendor}
                    meta={
                      <>
                        {money(entry.amount)} · {readableDate(entry.date)} · {entry.category || 'Uncategorised'}
                      </>
                    }
                    badges={<Badge kind="spend">{entry.category || 'Other'}</Badge>}
                    open={isOpen(key)}
                    focused={isFocused(key)}
                    onToggle={() => toggle(key)}
                  >
                    <Fields
                      items={[
                        { label: 'Vendor', value: entry.vendor || 'Not set' },
                        { label: 'Amount', value: money(entry.amount) },
                        { label: 'Date', value: readableDate(entry.date) },
                        { label: 'Category', value: entry.category || 'Uncategorised' },
                        { label: 'Logged by', value: entry.actor || 'Finance' },
                        ...(entry.note ? [{ label: 'Note', value: entry.note }] : []),
                      ]}
                    />
                  </Row>
                );
              })}
            </ul>
          )}
        </Section>
        <Section title="Invoices" count={financeInvoices.length}>
          {financeInvoices.length === 0 ? (
            <p className="records-none">No invoices match.</p>
          ) : (
            <ul className="records-list">
              {financeInvoices.map((invoice: Invoice) => {
                const key = `invoice:${invoice.id}`;
                return (
                  <Row
                    key={key}
                    rowKey={key}
                    elementId={`record-invoice-${invoice.id}`}
                    title={`Invoice ${invoice.number || `#${invoice.id}`}`}
                    meta={
                      <>
                        {invoice.client || 'No client'} · {money(invoice.amount)}
                        {invoice.dueDate ? <> · Due {readableDate(invoice.dueDate)}</> : null}
                      </>
                    }
                    badges={<Badge kind={`invoice-${invoice.status}`}>{invoiceStatusLabel(invoice.status)}</Badge>}
                    open={isOpen(key)}
                    focused={isFocused(key)}
                    onToggle={() => toggle(key)}
                  >
                    <Fields
                      items={[
                        { label: 'Number', value: invoice.number || 'Not set' },
                        { label: 'Client', value: invoice.client || 'Not set' },
                        { label: 'Amount', value: money(invoice.amount) },
                        { label: 'Payment status', value: invoiceStatusLabel(invoice.status) },
                        { label: 'Due date', value: readableDate(invoice.dueDate) },
                        { label: 'Logged by', value: invoice.actor || 'Finance' },
                      ]}
                    />
                  </Row>
                );
              })}
            </ul>
          )}
        </Section>
      </>
    );
  };

  /* -------------------------------------------------------------------- ops */

  const opsSuppliers = useMemo(
    () =>
      ops.suppliers
        .filter((s) => matches([s.name, s.contact, s.terms], query))
        .sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id),
    [ops.suppliers, query],
  );
  const opsOrders = useMemo(
    () =>
      ops.orders
        .filter((o) => matches([o.item, o.supplier, o.status, o.note, o.expectedDate], query))
        .sort((a, b) => {
          const aEmpty = !a.expectedDate;
          const bEmpty = !b.expectedDate;
          if (aEmpty !== bEmpty) return aEmpty ? 1 : -1;
          if (a.expectedDate !== b.expectedDate) return a.expectedDate < b.expectedDate ? -1 : 1;
          return a.id - b.id;
        }),
    [ops.orders, query],
  );
  const opsSchedules = useMemo(
    () =>
      ops.schedules
        .filter((s) => matches([s.title, s.date, s.time, s.owner, s.note], query))
        .sort((a, b) => (a.date === b.date ? a.id - b.id : a.date < b.date ? -1 : 1)),
    [ops.schedules, query],
  );

  const renderOps = () => {
    if (counts.ops === 0) {
      return <EmptyState sentence="No ops records yet. When the Ops hand adds suppliers, orders or schedules, they show here." onOpenChat={onOpenChat} />;
    }
    if (opsSuppliers.length + opsOrders.length + opsSchedules.length === 0) {
      return <NoMatches onClear={() => setSearch('')} />;
    }
    return (
      <>
        <Section title="Suppliers" count={opsSuppliers.length}>
          {opsSuppliers.length === 0 ? (
            <p className="records-none">No suppliers match.</p>
          ) : (
            <ul className="records-list">
              {opsSuppliers.map((supplier: Supplier) => {
                const key = `supplier:${supplier.id}`;
                return (
                  <Row
                    key={key}
                    rowKey={key}
                    elementId={`record-supplier-${supplier.id}`}
                    title={supplier.name}
                    meta={supplier.contact || 'No contact yet'}
                    open={isOpen(key)}
                    focused={isFocused(key)}
                    onToggle={() => toggle(key)}
                  >
                    <Fields
                      items={[
                        { label: 'Supplier', value: supplier.name || 'Not set' },
                        { label: 'Contact', value: supplier.contact || 'Not set' },
                        { label: 'Terms', value: supplier.terms || 'No terms noted.' },
                      ]}
                    />
                  </Row>
                );
              })}
            </ul>
          )}
        </Section>
        <Section title="Orders" count={opsOrders.length}>
          {opsOrders.length === 0 ? (
            <p className="records-none">No orders match.</p>
          ) : (
            <ul className="records-list">
              {opsOrders.map((order: OpsOrder) => {
                const key = `order:${order.id}`;
                const late =
                  order.expectedDate &&
                  order.expectedDate < today &&
                  order.status !== 'received' &&
                  order.status !== 'cancelled';
                return (
                  <Row
                    key={key}
                    rowKey={key}
                    elementId={`record-order-${order.id}`}
                    title={order.item}
                    meta={
                      <>
                        {order.supplier || 'No supplier'} · Expected {readableDate(order.expectedDate)}
                      </>
                    }
                    badges={
                      <>
                        {late ? <Badge kind="overdue">Late</Badge> : null}
                        <Badge kind={`order-${order.status}`}>{orderStatusLabel(order.status)}</Badge>
                      </>
                    }
                    open={isOpen(key)}
                    focused={isFocused(key)}
                    onToggle={() => toggle(key)}
                  >
                    <Fields
                      items={[
                        { label: 'Item', value: order.item || 'Not set' },
                        { label: 'Supplier', value: order.supplier || 'Not set' },
                        { label: 'Expected date', value: readableDate(order.expectedDate) },
                        { label: 'Status', value: orderStatusLabel(order.status) },
                        ...(order.note ? [{ label: 'Note', value: order.note }] : []),
                      ]}
                    />
                  </Row>
                );
              })}
            </ul>
          )}
        </Section>
        <Section title="Schedules" count={opsSchedules.length}>
          {opsSchedules.length === 0 ? (
            <p className="records-none">No schedules match.</p>
          ) : (
            <ul className="records-list">
              {opsSchedules.map((item: OpsSchedule) => {
                const key = `schedule:${item.id}`;
                return (
                  <Row
                    key={key}
                    rowKey={key}
                    elementId={`record-schedule-${item.id}`}
                    title={item.title}
                    meta={
                      <>
                        {readableDate(item.date)}
                        {item.time ? ` · ${item.time}` : ''}
                        {item.owner ? ` · ${item.owner}` : ''}
                      </>
                    }
                    open={isOpen(key)}
                    focused={isFocused(key)}
                    onToggle={() => toggle(key)}
                  >
                    <Fields
                      items={[
                        { label: 'Title', value: item.title || 'Not set' },
                        { label: 'Date', value: readableDate(item.date) },
                        { label: 'Time', value: item.time || 'Not set' },
                        { label: 'Owner', value: item.owner || 'Not set' },
                        { label: 'Note', value: item.note || 'No note.' },
                      ]}
                    />
                  </Row>
                );
              })}
            </ul>
          )}
        </Section>
      </>
    );
  };

  const total = counts[tab];
  const tabLabel = TABS.find((t) => t.id === tab)?.label ?? tab;

  return (
    <main className="main-pane records-page" aria-label="Records">
      <header className="records-head">
        <div>
          <h1>Records</h1>
          <p className="records-sub">
            Read only. The real work records each hand keeps for its role. Hands write them with their tools, and
            every write lands on the Audit page.
          </p>
        </div>
        <div className="records-controls">
          <div className="records-tabs" role="tablist" aria-label="Record areas">
            {TABS.map((item) => (
              <button
                key={item.id}
                type="button"
                role="tab"
                aria-selected={tab === item.id}
                className={`records-tab ${tab === item.id ? 'is-active' : ''}`}
                onClick={() => {
                  setTab(item.id);
                  setSearch('');
                  setOpenKey(null);
                }}
              >
                <span>{item.label}</span>
                <i className="records-tab__count">{counts[item.id]}</i>
              </button>
            ))}
          </div>
          <div className="records-search">
            <Icon name="eye" size={14} />
            <input
              type="search"
              className="field__input field__input--tiny records-search__input"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={`Search ${tabLabel.toLowerCase()} records`}
              aria-label={`Search ${tabLabel.toLowerCase()} records`}
            />
            <span className="mini-pill records-count" role="status">
              {total} {total === 1 ? 'record' : 'records'}
            </span>
          </div>
        </div>
      </header>

      {tab === 'ops' && ops.blocker.line.trim() ? (
        <div
          className={`records-blocker ${isFocused('blocker:current') ? 'is-focused' : ''}`}
          id="record-blocker-current"
          role="status"
        >
          <span className="records-blocker__icon">
            <Icon name="alert" size={16} />
          </span>
          <div>
            <strong>Blocked: {ops.blocker.line}</strong>
            <small>
              {ops.blocker.updatedBy ? `Set by ${ops.blocker.updatedBy}` : 'Set by Ops'}
              {ops.blocker.updatedAt ? ` · ${formatWhen(ops.blocker.updatedAt)}` : ''}
            </small>
          </div>
        </div>
      ) : null}

      <div className="records-body" role="tabpanel" aria-label={`${tabLabel} records`}>
        {tab === 'sales' ? renderSales() : null}
        {tab === 'support' ? renderSupport() : null}
        {tab === 'finance' ? renderFinance() : null}
        {tab === 'ops' ? renderOps() : null}
      </div>
    </main>
  );
}
