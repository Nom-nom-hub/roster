export function formatMoney(value: number, decimals = 2): string {
  const sign = value < 0 ? '-' : '';
  const fixed = Math.abs(value).toFixed(decimals);
  const [whole, frac] = fixed.split('.');
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  return frac ? `${sign}$${grouped}.${frac}` : `${sign}$${grouped}`;
}

/** Money with a currency symbol and exactly two decimals: $1,234.50, -$5.00. */
export function money(value: number): string {
  const safe = Number.isFinite(value) ? value : 0;
  return formatMoney(safe, 2);
}

/** YYYY-MM-DD to a readable day such as Dec 24, 2026. Empty stays plain. */
export function readableDate(day: string): string {
  const clean = (day ?? '').trim();
  if (!clean) return 'Not set';
  const parts = /^(\d{4})-(\d{2})-(\d{2})$/.exec(clean);
  if (!parts) return clean;
  const date = new Date(Number(parts[1]), Number(parts[2]) - 1, Number(parts[3]));
  if (Number.isNaN(date.getTime())) return clean;
  return date.toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
}

/** Today's local date as YYYY-MM-DD. */
export function todayIso(): string {
  const d = new Date();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${d.getFullYear()}-${m}-${day}`;
}

export function formatTime(ms: number): string {
  const d = new Date(ms);
  return d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
}

export function formatDay(ms: number): string {
  const d = new Date(ms);
  return d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' });
}

export function formatShortDay(ms: number): string {
  const d = new Date(ms);
  return d.toLocaleDateString([], { day: 'numeric', month: 'short' });
}

export function formatWhen(ms: number): string {
  const diff = Date.now() - ms;
  if (diff < 60_000) return 'just now';
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)}m ago`;
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)}h ago`;
  return `${formatShortDay(ms)}, ${formatTime(ms)}`;
}

export function firstName(name: string): string {
  return name.trim().split(/\s+/)[0] || name;
}

export function initial(name: string): string {
  return (name.trim()[0] || '?').toUpperCase();
}

export function makeId(): string {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 9)}`;
}

export const JOB_COLUMNS: Array<{ id: 'backlog' | 'open' | 'doing' | 'waiting' | 'done'; label: string; hint: string }> = [
  { id: 'backlog', label: 'Backlog', hint: 'Ideas and later work' },
  { id: 'open', label: 'Open', hint: 'Ready for a hand' },
  { id: 'doing', label: 'Doing', hint: 'In progress now' },
  { id: 'waiting', label: 'Waiting', hint: 'Blocked on someone else' },
  { id: 'done', label: 'Done', hint: 'Finished and checked' },
];

// Columns the owner can move or edit a job into. Waiting is set by a hand's tool.
export const MOVE_COLUMNS = JOB_COLUMNS.filter((col) => col.id !== 'waiting');

export const KIND_LABEL: Record<string, string> = {
  playbook: 'Playbook',
  email: 'Email',
  message: 'Message',
  payment: 'Payment',
  post: 'Post',
  other: 'Other',
  hire: 'Hire',
  channel: 'Channel',
  rule: 'Rule',
  spend: 'Spend',
  machine: 'Machine',
};

export function formatBytes(bytes: number): string {
  const safe = Math.max(0, Number.isFinite(bytes) ? bytes : 0);
  if (safe < 1024) return `${safe} B`;
  if (safe < 1024 * 1024) return `${(safe / 1024).toFixed(1)} KB`;
  if (safe < 1024 * 1024 * 1024) return `${(safe / (1024 * 1024)).toFixed(1)} MB`;
  return `${(safe / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export const TOOL_LABEL: Record<string, string> = {
  add_job: 'Add jobs',
  move_job: 'Move jobs',
  assign_job: 'Assign jobs',
  edit_job: 'Edit jobs',
  remove_job: 'Archive jobs',
  clear_done: 'Clear done jobs',
  request_approval: 'Raise an approval card',
  draft_approval: 'Draft an approval card',
  my_cards: 'Read own cards',
  propose_rule: 'Add a handbook rule',
  report_incident: 'Report an incident',
  list_board: 'Read the board',
  search_board: 'Search the board',
  list_hands: 'Read the team',
  get_settings: 'Read spend settings',
  list_incidents: 'Read incidents',
  list_approvals: 'Read approvals',
  waiting_on_owner: 'Read what is waiting on the owner',
  retract_approval: 'Retract or amend a card',
  amend_incident: 'Correct an incident',
  read_rules: 'Read the handbook',
  list_channel: 'Read a channel',
  add_comment: 'Comment on a job',
  open_candidate: 'Open a candidate',
  ask_candidate: 'Interview a candidate',
  propose_hire: 'Propose a hire',
  endorse_hire: 'Endorse a hire',
  set_waiting: 'Mark a job waiting',
  create_channel: 'Request a channel',
  start_direct_chat: 'Start a hand-to-hand chat',
  sales_records: 'Read sales records',
  save_contact: 'Add or update a contact',
  save_deal: 'Add or update a deal',
  support_records: 'Read support records',
  save_ticket: 'Add or update a ticket',
  add_ticket_note: 'Add a ticket note',
  escalate_ticket: 'Escalate a ticket to the owner',
  log_refund: 'Log a small refund',
  finance_records: 'Read finance records',
  save_spend: 'Add a spend entry',
  save_invoice: 'Add or update an invoice',
  ops_records: 'Read ops records',
  save_supplier: 'Add or update a supplier',
  save_order: 'Add or update an order',
  save_schedule: 'Add or update a schedule',
  set_blocker: 'Set or clear the blocker',
};

export const ALL_TOOLS = [
  'add_job',
  'move_job',
  'assign_job',
  'edit_job',
  'remove_job',
  'clear_done',
  'request_approval',
  'draft_approval',
  'my_cards',
  'propose_rule',
  'report_incident',
  'list_board',
  'search_board',
  'list_hands',
  'get_settings',
  'list_incidents',
  'list_approvals',
  'retract_approval',
  'amend_incident',
  'read_rules',
  'list_channel',
  'add_comment',
  'open_candidate',
  'ask_candidate',
  'propose_hire',
  'endorse_hire',
  'set_waiting',
  'create_channel',
  'start_direct_chat',
  'sales_records',
  'save_contact',
  'save_deal',
  'support_records',
  'save_ticket',
  'add_ticket_note',
  'escalate_ticket',
  'log_refund',
  'finance_records',
  'save_spend',
  'save_invoice',
  'ops_records',
  'save_supplier',
  'save_order',
  'save_schedule',
  'set_blocker',
] as const;

export const TONE_OPTIONS: Array<{ id: 'brown' | 'orange' | 'red' | 'green' | 'blue' | 'purple' | 'pink'; label: string }> = [
  { id: 'orange', label: 'Orange' },
  { id: 'purple', label: 'Purple' },
  { id: 'blue', label: 'Blue' },
  { id: 'green', label: 'Green' },
  { id: 'pink', label: 'Pink' },
  { id: 'brown', label: 'Brown' },
  { id: 'red', label: 'Red' },
];
