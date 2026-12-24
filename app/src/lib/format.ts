export function formatMoney(value: number, decimals = 2): string {
  const sign = value < 0 ? '-' : '';
  const fixed = Math.abs(value).toFixed(decimals);
  const [whole, frac] = fixed.split('.');
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  return frac ? `${sign}$${grouped}.${frac}` : `${sign}$${grouped}`;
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

export const JOB_COLUMNS: Array<{ id: 'backlog' | 'open' | 'doing' | 'done'; label: string; hint: string }> = [
  { id: 'backlog', label: 'Backlog', hint: 'Ideas and later work' },
  { id: 'open', label: 'Open', hint: 'Ready for a hand' },
  { id: 'doing', label: 'Doing', hint: 'In progress now' },
  { id: 'done', label: 'Done', hint: 'Finished and checked' },
];

export const KIND_LABEL: Record<string, string> = {
  email: 'Email',
  message: 'Message',
  payment: 'Payment',
  post: 'Post',
  other: 'Other',
  hire: 'Hire',
};

export const TOOL_LABEL: Record<string, string> = {
  add_job: 'Add jobs',
  move_job: 'Move jobs',
  assign_job: 'Assign jobs',
  request_approval: 'Ask for sign-off',
  propose_rule: 'Add a handbook rule',
  report_incident: 'Report an incident',
  list_board: 'Read the board',
  open_candidate: 'Open a candidate',
  ask_candidate: 'Interview a candidate',
  propose_hire: 'Propose a hire',
  endorse_hire: 'Endorse a hire',
};

export const ALL_TOOLS = [
  'add_job',
  'move_job',
  'assign_job',
  'request_approval',
  'propose_rule',
  'report_incident',
  'list_board',
  'open_candidate',
  'ask_candidate',
  'propose_hire',
  'endorse_hire',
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
