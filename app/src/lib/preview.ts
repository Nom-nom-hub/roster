/**
 * Browser preview backend.
 *
 * The desktop app always talks to Rust (Tauri commands). When the UI is opened
 * in a plain browser (for design review or the hosted preview) there is no
 * Rust side, so this small adapter keeps the company in localStorage. It does
 * every local action for real and refuses model calls with a clear error. It
 * never invents a model reply.
 */
import type {
  AllowedSite,
  Approval,
  AuditEntry,
  BackupResult,
  Bootstrap,
  JobSchedule,
  Playbook,
  PlaybookRun,
  PlaybookStep,
  RunStep,
  Channel,
  ChatEvent,
  CompanyState,
  CustomRoleInput,
  Hand,
  Job,
  JobStatus,
  MachineInspect,
  MachineView,
  Message,
  NewCompany,
  OrgChart,
  OrgDept,
  OrgHand,
  PositionView,
  RestoreResult,
  Settings,
  SettingsInput,
  StarterApplyResult,
  StartFreshResult,
  TestResult,
  Tone,
  UpdateInfo,
} from '../types';
import type { RosterApi } from './api';
import { findStarter, type StarterCompany } from './starters';

const STORE_KEY = 'roster-browser-preview-v1';
const MACHINE_KEY = 'roster-browser-preview-machines-v1';
const DELETED_CHAT_KEY = 'roster-browser-preview-deleted-chats-v1';
const COMPANY_BACKUP_KEY = 'roster-browser-preview-company-backups-v1';

function loadDeletedChats(): Set<string> {
  try {
    const raw = localStorage.getItem(DELETED_CHAT_KEY);
    return new Set(raw ? (JSON.parse(raw) as string[]) : []);
  } catch {
    return new Set();
  }
}

function saveDeletedChats(ids: Set<string>) {
  try {
    localStorage.setItem(DELETED_CHAT_KEY, JSON.stringify([...ids]));
  } catch {
    /* storage is full or blocked */
  }
}

interface VirtualFile {
  name: string;
  size: number;
  modifiedAt: number;
  data?: string;
}

interface VirtualMachine {
  handId: number;
  folder: string;
  enabled: boolean;
  createdAt: number;
  missing: boolean;
  files: VirtualFile[];
}

function loadMachines(): Record<string, VirtualMachine> {
  try {
    const raw = localStorage.getItem(MACHINE_KEY);
    return raw ? (JSON.parse(raw) as Record<string, VirtualMachine>) : {};
  } catch {
    return {};
  }
}

function storeMachines(map: Record<string, VirtualMachine>) {
  try {
    localStorage.setItem(MACHINE_KEY, JSON.stringify(map));
  } catch {
    /* storage is full or blocked */
  }
}

interface PreviewCompanyBackup {
  at: number;
  state: CompanyState;
  machines: Record<string, VirtualMachine>;
}

function loadCompanyBackups(): Record<string, PreviewCompanyBackup> {
  try {
    const raw = localStorage.getItem(COMPANY_BACKUP_KEY);
    return raw ? (JSON.parse(raw) as Record<string, PreviewCompanyBackup>) : {};
  } catch {
    return {};
  }
}

function storeCompanyBackups(map: Record<string, PreviewCompanyBackup>) {
  try {
    localStorage.setItem(COMPANY_BACKUP_KEY, JSON.stringify(map));
  } catch {
    /* storage is full or blocked */
  }
}

function virtualFolder(_companyName: string, handName: string): string {
  return `hands/${slugify(handName)}`;
}

function normalizeFolder(folder: string, handName: string): string {
  return folder.startsWith('hands/') ? folder : `hands/${slugify(handName)}`;
}

const ALL_TOOLS = ['add_job', 'move_job', 'assign_job', 'edit_job', 'remove_job', 'clear_done', 'request_approval', 'draft_approval', 'my_cards', 'propose_rule', 'report_incident', 'list_board', 'search_board', 'list_hands', 'get_settings', 'list_incidents', 'list_approvals', 'waiting_on_owner', 'retract_approval', 'amend_incident', 'read_rules', 'list_channel', 'add_comment', 'open_candidate', 'ask_candidate', 'propose_hire', 'endorse_hire', 'set_waiting', 'create_channel', 'start_direct_chat', 'sales_records', 'save_contact', 'save_deal', 'support_records', 'save_ticket', 'add_ticket_note', 'escalate_ticket', 'log_refund', 'finance_records', 'save_spend', 'save_invoice', 'ops_records', 'save_supplier', 'save_order', 'save_schedule', 'set_blocker', 'my_machine', 'list_my_files', 'read_my_file', 'write_my_file', 'edit_my_file', 'run_command', 'open_page', 'read_page'];
const RELEASES_API = 'https://api.github.com/repos/Nom-nom-hub/roster/releases/latest';
const RELEASES_PAGE = 'https://github.com/Nom-nom-hub/roster/releases';

const POSITIONS: PositionView[] = [
  {
    id: 'chief-of-staff', title: 'Chief of Staff', dept: 'Leadership', tone: 'purple', variant: 0,
    duties: ['Run the morning brief and keep the owner on the two things that matter.', 'Keep the job board moving and hand work to the right hand.', 'Turn what the team agrees on into jobs with one owner.', 'Hear hire proposals in # general and endorse or turn them down before a hire card goes to the owner.'],
    tools: ALL_TOOLS,
    signoff: ["Any message that leaves the company needs the owner's approval.", 'Never change a rule without saying why in # general.'],
  },
  {
    id: 'sales', title: 'Sales', dept: 'Revenue', tone: 'orange', variant: 2,
    duties: ['Draft quotes and follow-ups for open deals.', 'Track every deal as a job on the board.', 'Flag deals that go quiet for more than a week.'],
    tools: ALL_TOOLS,
    signoff: ["Every quote and outbound email needs the owner's sign-off.", 'No discount above 10% without the owner.'],
  },
  {
    id: 'finance', title: 'Finance', dept: 'Money', tone: 'green', variant: 1,
    duties: ['Watch spend against the cap and the invoices that are due.', 'Draft reminders and payment requests.', 'Flag anything that does not add up instead of guessing.'],
    tools: ALL_TOOLS,
    signoff: ["No payment, refund or invoice reminder leaves without the owner's sign-off.", 'Never invent a number, a balance or a tax figure.'],
  },
  {
    id: 'support', title: 'Support', dept: 'Customers', tone: 'blue', variant: 3,
    duties: ['Sort incoming customer messages and draft replies.', 'Track every open customer issue on the board.', 'Escalate angry customers and refunds above $250.'],
    tools: ALL_TOOLS,
    signoff: ["Every customer reply needs the owner's approval before it is sent.", 'Refunds above $250 always go to the owner.'],
  },
  {
    id: 'ops', title: 'Ops', dept: 'Operations', tone: 'brown', variant: 0,
    duties: ['Keep suppliers, orders and schedules on track.', 'Write down the steps for work that repeats.', 'Flag blockers early in # general.'],
    tools: ALL_TOOLS,
    signoff: ["No order, supplier message or payment leaves without the owner's sign-off."],
  },
  {
    id: 'marketing', title: 'Marketing', dept: 'Growth', tone: 'pink', variant: 1,
    duties: ['Draft posts, emails and campaign copy.', 'Plan launches as jobs with dates.', 'Report what worked and what did not.'],
    tools: ALL_TOOLS,
    signoff: ['Every post, ad or newsletter needs the owner’s approval before it goes out.', 'Never claim a result the company cannot show.'],
  },
];

const STARTER_RULES = [
  "Nothing leaves Roster without the owner's approval: no email, customer message, payment or post.",
  'Every job on the board has exactly one owner.',
  'Stay inside your tools.',
  'Say when you break a rule. Report it to the incident log only when it has real consequences.',
  'Ask when you are unsure. Never guess a number, a price or a client detail.',
];

const LOOKS_RULES = [
  'Calm colours and one accent colour. No rainbow, no loud neon, no stock gradients.',
  'Real text from the real company: real names, real services, real prices. No lorem ipsum, ever.',
  'Real content and real images, or none. No placeholder boxes, gray bars or fake logos.',
  'A clear headline that says what the company does, in plain words.',
  'Readable type: body text at least 15px, strong contrast, short lines and plenty of white space.',
  'Buttons do what their label says, and every link works. Never ship a dead button.',
];

const HANDS_TALK_RULES = [
  "One owner per topic: the hand whose job it is answers first, and everyone else stays out of the way.",
  "Pass work by name: say \"@Name, that's yours\" when a task belongs to another hand.",
  'No roll call: do not answer just to agree or repeat the room; speak only when you add something new.',
  'Do not repeat what another hand said. One line is enough, and the Chief of Staff wraps up once.',
];

function previewHas(text: string, words: string[]): boolean {
  const lower = text.toLowerCase();
  return words.some((w) => (w.includes(' ') ? lower.includes(w) : new RegExp(`(^|[^a-z0-9])${w.replace(/[^a-z0-9-]/g, '')}(s)?([^a-z0-9]|$)`, 'i').test(lower)));
}

function previewTopicPositions(text: string): string[] {
  const order: Array<[string, string[]]> = [
    ['finance', ['finance', 'invoice', 'invoices', 'spend', 'payment', 'payments', 'budget', 'refund', 'refunds', 'paid', 'unpaid']],
    ['support', ['support', 'ticket', 'tickets', 'complaint', 'complaints', 'requester']],
    ['sales', ['sales', 'deal', 'deals', 'quote', 'quotes', 'pipeline', 'follow-up', 'follow up', 'client', 'clients']],
    ['ops', ['ops', 'supplier', 'suppliers', 'order', 'orders', 'schedule', 'schedules', 'delivery', 'shipment', 'blocker']],
    ['marketing', ['marketing', 'post', 'posts', 'campaign', 'campaigns', 'launch', 'launches', 'newsletter', 'brand']],
  ];
  return order.filter(([, words]) => previewHas(text, words)).map(([pos]) => pos);
}

function previewBanter(text: string): boolean {
  const lower = text.toLowerCase();
  return ['fired', 'lol', 'haha', 'jk', 'kidding', 'joke', 'sarcasm', 'ugh', 'sigh', 'whatever'].some((w) => previewHas(lower, [w]))
    || lower.includes('does anybody') || lower.includes('anybody else');
}

function previewFailureLine(_hand: Hand): string {
  return 'I could not finish that. Try again.';
}

function previewHandLine(hand: Hand, state: CompanyState, text: string, opts: { group: boolean; wrap: boolean; banter: boolean; lead?: string }): string {
  if (opts.banter) {
    switch (hand.position) {
      case 'chief-of-staff': return 'Careful, I just got the board in order. What did you actually want fired?';
      case 'sales': return "Not me. I have follow-ups that actually like me.";
      case 'finance': return "I'd survive. The budget wouldn't.";
      case 'support': return "Please don't. The customers are finally calm.";
      case 'ops': return "Then who moves the orders? I'll pretend I didn't hear that.";
      case 'marketing': return "Fired? Bold campaign. Wrong audience.";
      default: return "I'd rather keep the job. What's the real question?";
    }
  }
  if (!opts.banter && /\b(browser|internet|machines?|tools?|abilities|ability)\b/i.test(text)) {
    const machine = (state.machines ?? []).find((m) => m.handId === hand.id);
    const folder = machine?.path || machine?.folderName || 'my machine folder';
    return hand.position === 'chief-of-staff'
      ? `Yes. I work on my own machine in ${folder} and can open pages on sites you allow, read and write files and run commands there. I'm a bot in this app, not a person.`
      : `I work on my own machine in ${folder}. I can open pages on sites you allow, read and write files and run commands there. I'm a bot in this app, not a person.`;
  }
  const openJobs = state.jobs.filter((j) => !j.archived && j.status !== 'done');
  const invoices = state.finance?.invoices?.length ?? 0;
  const deals = state.sales?.deals?.length ?? 0;
  const tickets = state.support?.tickets?.length ?? 0;
  const orders = state.ops?.orders?.length ?? 0;
  if (opts.group) {
    if (opts.wrap) {
      return opts.lead
        ? `That's the picture. ${opts.lead} owns the next step; I'll keep the board moving.`
        : "That's the picture. I'll keep the board moving and flag the next step here.";
    }
    switch (hand.position) {
      case 'finance':
        return invoices > 0
          ? `${invoices} invoice${invoices === 1 ? '' : 's'} on file. I'll check which are still unpaid and flag anything overdue.`
          : "No invoices are logged yet. Send me the numbers and I'll chase what is unpaid.";
      case 'sales':
        return deals > 0
          ? `I'll work the ${deals} deal${deals === 1 ? '' : 's'} on file and follow up on anything quiet.`
          : "Nothing is in the sales log yet. I'll add deals as they come and chase the quiet ones.";
      case 'support':
        return tickets > 0
          ? `${tickets} ticket${tickets === 1 ? '' : 's'} open on my side. I'll sort them and flag anything that needs your approval.`
          : "No tickets are logged yet. I'll keep the next customer reply calm and short.";
      case 'ops':
        return orders > 0
          ? `${orders} order${orders === 1 ? '' : 's'} moving on my side. I'll shout if a supplier slips.`
          : "No orders are logged yet. I'll keep suppliers and schedules in one place.";
      case 'marketing':
        return "I'll draft the next post and bring it to you for sign-off before it goes anywhere.";
      case 'chief-of-staff':
        return `I'll keep the board moving: ${openJobs.length} open job${openJobs.length === 1 ? '' : 's'} and each one has a clear owner.`;
      default:
        return `I'll take the ${hand.title} side and report back in a line or two.`;
    }
  }
  // Single-hand answer, short and in role.
  switch (hand.position) {
    case 'chief-of-staff':
      return openJobs.length > 0
        ? `There ${openJobs.length === 1 ? 'is' : 'are'} ${openJobs.length} open job${openJobs.length === 1 ? '' : 's'} on the board. I'll keep the owners moving and flag the next step.`
        : "The board is clear right now. Give me the next job and I'll put one owner on it.";
    case 'finance':
      return invoices > 0
        ? `I have ${invoices} invoice${invoices === 1 ? '' : 's'} on file. I'll check what is still unpaid and tell you plainly.`
        : "No invoices are logged yet. Once one lands I'll tell you what is unpaid and what needs your sign-off.";
    case 'sales':
      return deals > 0
        ? `I have ${deals} deal${deals === 1 ? '' : 's'} in the log. I'll follow up on the quiet ones and bring you any quote before it goes out.`
        : "Nothing is in the sales log yet. Point me at the first deal and I'll keep the follow-up short.";
    case 'support':
      return tickets > 0
        ? `There ${tickets === 1 ? 'is' : 'are'} ${tickets} ticket${tickets === 1 ? '' : 's'} on my side. I'll sort what needs a reply and flag anything for you.`
        : "No tickets are logged yet. When a customer writes, I'll keep the reply calm and bring it to you first.";
    case 'ops':
      return orders > 0
        ? `I have ${orders} order${orders === 1 ? '' : 's'} moving. I'll flag the first supplier slip before it becomes a blocker.`
        : "No orders are logged yet. Give me the first supplier or schedule and I'll keep it tracked.";
    case 'marketing':
      return "I'll draft the next post in plain words and bring it to you before anything goes out.";
    default:
      return `I'll take the ${hand.title} work and report back in a line or two.`;
  }
}

interface Store {
  state: CompanyState;
}

function defaultSettings(): Settings {
  return {
    baseUrl: 'https://api.openai.com/v1',
    model: 'gpt-4o-mini',
    apiKey: '',
    spendCapUsd: 5,
    spentUsd: 0,
    priceInPerMtok: 0.15,
    priceOutPerMtok: 0.6,
  };
}

function load(): CompanyState | null {
  try {
    const raw = localStorage.getItem(STORE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Store;
    const state = parsed.state ?? null;
    if (!state) return null;
    if (typeof state.company.ownerName !== 'string') state.company.ownerName = '';
    state.hands = (state.hands ?? []).map((h) => ({ ...h, tools: [...ALL_TOOLS] }));
    state.jobs = (state.jobs ?? []).map((j) => ({
      ...j,
      dueDate: j.dueDate ?? '',
      archived: j.archived ?? false,
      archiveReason: j.archiveReason ?? '',
      waitingOn: j.waitingOn ?? '',
      hasUpdate: j.hasUpdate ?? false,
      comments: j.comments ?? [],
      schedule: j.schedule ?? null,
    }));
    state.playbooks = state.playbooks ?? [];
    state.playbookRuns = state.playbookRuns ?? [];
    state.allowedSites = state.allowedSites ?? [];
    state.machines = state.machines ?? [];
    state.org = state.org ?? null;
    state.incidents = (state.incidents ?? []).map((i) => ({ ...i, amended: i.amended ?? false, originalDetail: i.originalDetail ?? '' }));
    state.approvals = (state.approvals ?? []).map((a) => ({
      ...a,
      channel: a.channel ?? null,
      hasUpdate: a.hasUpdate ?? false,
      originalContent: a.originalContent ?? '',
      doneAt: a.doneAt ?? null,
      jobId: a.jobId ?? null,
      jobTitle: a.jobTitle ?? '',
      chatChannel: a.chatChannel ?? '',
      facts: a.facts ?? [],
      playbookRunId: a.playbookRunId ?? null,
    }));
    state.channels = normalizeChannels(state);
    state.archivedJobs = state.jobs.filter((j) => j.archived);
    state.notifications = state.notifications ?? [];
    state.audit = state.audit ?? [];
    state.sales = { contacts: state.sales?.contacts ?? [], deals: state.sales?.deals ?? [] };
    state.support = { tickets: (state.support?.tickets ?? []).map((t) => ({ ...t, escalated: t.escalated ?? false, escalationApprovalId: t.escalationApprovalId ?? null, notes: t.notes ?? [] })), refunds: state.support?.refunds ?? [] };
    state.finance = { spend: state.finance?.spend ?? [], invoices: state.finance?.invoices ?? [] };
    state.ops = {
      suppliers: state.ops?.suppliers ?? [],
      orders: state.ops?.orders ?? [],
      schedules: state.ops?.schedules ?? [],
      blocker: state.ops?.blocker ?? { line: '', updatedAt: 0, updatedBy: '' },
    };
    return state;
  } catch {
    return null;
  }
}

function normalizeChannels(state: CompanyState): Channel[] {
  const list: Channel[] = [...(state.channels ?? [])];
  if (!list.some((c) => c.id === 'general')) {
    list.unshift({ id: 'general', name: 'general', kind: 'channel', handIds: [], position: 0, createdAt: state.company.createdAt || Date.now() });
  }
  let pos = list.reduce((max, c) => Math.max(max, c.position), 0);
  const deletedChats = loadDeletedChats();
  for (const hand of state.hands ?? []) {
    const id = `hand-${hand.id}`;
    if (deletedChats.has(id)) continue;
    const existing = list.find((c) => c.id === id);
    if (!existing) {
      pos += 1;
      list.push({ id, name: hand.name, kind: 'direct', handIds: [hand.id], position: pos, createdAt: hand.hiredAt });
    } else if (existing.kind === 'direct') {
      existing.name = hand.name;
    }
  }
  return [...list].sort((a, b) => a.position - b.position || a.createdAt - b.createdAt || a.id.localeCompare(b.id));
}

function save(state: CompanyState) {
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify({ state }));
  } catch {
    /* storage is full or blocked: the preview still works for this session */
  }
}

function ownerOf(state: CompanyState): string {
  return state.company.ownerName?.trim() || 'the owner';
}

function nextId(items: Array<{ id: number }>): number {
  return items.reduce((max, item) => Math.max(max, item.id), 0) + 1;
}

function nameHash(input: string): number {
  let hash = 0;
  for (let i = 0; i < input.length; i += 1) hash = (hash * 31 + input.charCodeAt(i)) | 0;
  return Math.abs(hash);
}

function slugify(name: string): string {
  const slug = name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
  return slug || 'my-company';
}

function customPositionId(title: string): string {
  const slug = slugify(title);
  return slug === 'my-company' ? 'custom-role' : `custom-${slug}`;
}

function isNewer(candidate: string, current: string): boolean {
  const parts = (v: string) =>
    v
      .trim()
      .replace(/^[vV]/, '')
      .split(/[^0-9]+/)
      .filter(Boolean)
      .map((n) => Number(n) || 0);
  const a = parts(candidate);
  const b = parts(current);
  const len = Math.max(a.length, b.length);
  for (let i = 0; i < len; i += 1) {
    const x = a[i] ?? 0;
    const y = b[i] ?? 0;
    if (x !== y) return x > y;
  }
  return false;
}

export function createPreviewApi(): RosterApi {
  const handlers = new Set<(event: ChatEvent) => void>();
  const tokens = new Map<string, boolean>();
  const activeRoom = new Map<string, string>();
  const cancelled = new Set<string>();
  const emit = (event: ChatEvent) => handlers.forEach((handler) => handler(event));

  const require = (): CompanyState => {
    const state = load();
    if (!state) throw new Error('No company is open yet.');
    return state;
  };
  const commit = (state: CompanyState): CompanyState => {
    const next: CompanyState = {
      ...state,
      channels: normalizeChannels(state),
      archivedJobs: (state.jobs ?? []).filter((j) => j.archived),
      notifications: state.notifications ?? [],
      audit: state.audit ?? [],
      sales: { contacts: state.sales?.contacts ?? [], deals: state.sales?.deals ?? [] },
      support: { tickets: state.support?.tickets ?? [], refunds: state.support?.refunds ?? [] },
      finance: { spend: state.finance?.spend ?? [], invoices: state.finance?.invoices ?? [] },
      ops: {
        suppliers: state.ops?.suppliers ?? [],
        orders: state.ops?.orders ?? [],
        schedules: state.ops?.schedules ?? [],
        blocker: state.ops?.blocker ?? { line: '', updatedAt: 0, updatedBy: '' },
      },
      playbooks: state.playbooks ?? [],
      playbookRuns: state.playbookRuns ?? [],
      allowedSites: state.allowedSites ?? [],
    };
    const map = ensureWorkshop(next);
    next.machines = buildMachines(next, map);
    next.org = buildOrg(next, next.machines);
    save(next);
    return next;
  };
  const ensureWorkshop = (state: CompanyState): Record<string, VirtualMachine> => {
    const map = loadMachines();
    let changed = false;
    for (const hand of state.hands ?? []) {
      const key = String(hand.id);
      if (!map[key]) {
        map[key] = {
          handId: hand.id,
          folder: virtualFolder(state.company.name, hand.name),
          enabled: true,
          createdAt: Date.now(),
          missing: false,
          files: [],
        };
        changed = true;
      }
    }
    if (changed) storeMachines(map);
    return map;
  };
  const machinePath = (state: CompanyState, folder: string) =>
    `~/Documents/Roster/${slugify(state.company.name)}/${folder.startsWith('hands/') ? folder : `hands/${folder.split('/').pop() ?? folder}`}`;
  const buildMachines = (state: CompanyState, map: Record<string, VirtualMachine>): MachineView[] =>
    (state.hands ?? []).map((hand) => {
      const vm = map[String(hand.id)];
      const rel = normalizeFolder(vm?.folder ?? virtualFolder(state.company.name, hand.name), hand.name);
      const path = machinePath(state, rel);
      const base = { handId: hand.id, handName: hand.name, folderName: rel, path };
      if (!vm) {
        return { ...base, hasMachine: false, exists: false, enabled: false, files: 0, bytes: 0, browserState: 'No machine yet', error: null };
      }
      const files = vm.files ?? [];
      const bytes = files.reduce((sum, f) => sum + f.size, 0);
      const shots = files
        .filter((f) => f.name.startsWith('screenshots/'))
        .sort((a, b) => b.modifiedAt - a.modifiedAt || b.name.localeCompare(a.name));
      const latestScreenshot = vm.missing || shots.length === 0 ? null : shots[0].name;
      const active = (state.playbookRuns ?? [])
        .filter((r) => r.handId === hand.id && (r.status === 'running' || r.status === 'paused'))
        .sort((a, b) => b.id - a.id)[0];
      let browserState = vm.enabled ? 'Idle' : 'Off';
      if (vm.enabled && !vm.missing && active) {
        const at = Math.min(active.currentStep + 1, Math.max(1, active.totalSteps));
        browserState = active.status === 'running'
          ? `Running step ${at} of ${active.totalSteps} in playbook "${active.playbookName}"`
          : `Paused at step ${at} of ${active.totalSteps} in playbook "${active.playbookName}"`;
      }
      return {
        ...base,
        hasMachine: true,
        exists: !vm.missing,
        enabled: vm.enabled,
        files: vm.missing ? 0 : files.length,
        bytes: vm.missing ? 0 : bytes,
        fileList: vm.missing ? [] : [...files].sort((a, b) => a.name.localeCompare(b.name)).map((f) => ({ name: f.name, size: f.size, modifiedAt: f.modifiedAt })),
        latestScreenshot,
        browserState,
        error: vm.missing ? `The folder ${rel} was deleted outside Roster.` : null,
      };
    });
  const buildOrg = (state: CompanyState, machines: MachineView[]): OrgChart => {
    const hands: OrgHand[] = (state.hands ?? []).map((hand) => {
      const machine = machines.find((m) => m.handId === hand.id) ?? {
        handId: hand.id, handName: hand.name, folderName: '', path: '', hasMachine: false, exists: false,
        enabled: false, files: 0, bytes: 0, browserState: 'No machine yet', error: null, latestScreenshot: null,
      };
      const mine = (state.jobs ?? []).filter((j) => j.ownerId === hand.id && !j.archived);
      const active = (state.playbookRuns ?? [])
        .filter((r) => r.handId === hand.id && (r.status === 'running' || r.status === 'paused'))
        .sort((a, b) => b.id - a.id)[0];
      const workingOn = [
        ...mine.filter((j) => j.status === 'doing').map((j) => `Job #${j.id}: ${j.title}`),
        ...(active ? [active.status === 'running' ? `Running step ${active.currentStep + 1} of ${active.totalSteps} in playbook "${active.playbookName}"` : `Paused at step ${active.currentStep + 1} of ${active.totalSteps} in playbook "${active.playbookName}"`] : []),
      ];
      const records = {
        jobs: mine.length,
        jobsDone: mine.filter((j) => j.status === 'done').length,
        comments: (state.jobs ?? []).reduce((n, j) => n + j.comments.filter((c) => c.handId === hand.id).length, 0),
        cards: (state.approvals ?? []).filter((a) => a.handId === hand.id).length,
        messages: (state.messages ?? []).filter((m) => m.handId === hand.id).length,
        playbooks: (state.playbooks ?? []).filter((p) => p.handId === hand.id).length,
        runs: (state.playbookRuns ?? []).filter((r) => r.handId === hand.id).length,
        audit: (state.audit ?? []).filter((a) => a.handId === hand.id).length,
      };
      const hiredBy = (hand.hiredBy ?? '').trim();
      return {
        id: hand.id,
        name: hand.name,
        title: hand.title,
        dept: hand.dept,
        tone: hand.tone,
        variant: hand.variant,
        position: hand.position,
        hiredBy,
        joinedAt: hand.hiredAt,
        joinedLine: hiredBy ? `${hand.name} joined the team, hired by ${hiredBy}` : 'Hired by you',
        duties: hand.duties ?? [],
        workingOn,
        machine,
        records,
        isChief: hand.position === 'chief-of-staff',
      };
    });
    const chief = hands.find((h) => h.isChief) ?? null;
    const deptNames: string[] = [];
    for (const hand of hands) if (!hand.isChief && !deptNames.includes(hand.dept)) deptNames.push(hand.dept);
    const order = ['Leadership', 'Revenue', 'Money', 'Customers', 'Operations', 'Growth'];
    deptNames.sort((a, b) => {
      const ia = order.indexOf(a);
      const ib = order.indexOf(b);
      return (ia < 0 ? 99 : ia) - (ib < 0 ? 99 : ib) || a.localeCompare(b);
    });
    const departments: OrgDept[] = deptNames.map((name) => ({
      name,
      hands: hands.filter((h) => !h.isChief && h.dept === name),
    }));
    return {
      ownerName: state.company.ownerName?.trim() || 'the owner',
      companyName: state.company.name,
      chief,
      departments,
      handCount: hands.length,
      hands,
    };
  };
  const previewScreenshot = (title: string, url: string): string => {
    try {
      const canvas = document.createElement('canvas');
      canvas.width = 480;
      canvas.height = 270;
      const ctx = canvas.getContext('2d');
      if (!ctx) return '';
      ctx.fillStyle = '#10151c';
      ctx.fillRect(0, 0, 480, 270);
      ctx.fillStyle = '#1c2633';
      ctx.fillRect(0, 0, 480, 34);
      ctx.fillStyle = '#7f8a99';
      ctx.fillRect(12, 12, 8, 8);
      ctx.fillRect(26, 12, 8, 8);
      ctx.fillRect(40, 12, 8, 8);
      ctx.fillStyle = '#26364a';
      ctx.fillRect(64, 9, 404, 18);
      ctx.fillStyle = '#cfd8e3';
      ctx.font = '11px sans-serif';
      ctx.fillText(url.slice(0, 60), 72, 22);
      ctx.font = 'bold 15px sans-serif';
      ctx.fillText(title.slice(0, 44), 20, 78);
      ctx.fillStyle = '#6f7d8c';
      ctx.font = '12px sans-serif';
      ctx.fillText('Browser preview · saved frame', 20, 104);
      return canvas.toDataURL('image/jpeg', 0.6);
    } catch {
      return '';
    }
  };
  const saveVirtualFile = (state: CompanyState, handId: number, name: string, data: string, size: number) => {
    const map = loadMachines();
    const key = String(handId);
    const hand = state.hands.find((h) => h.id === handId);
    if (!map[key] && hand) {
      map[key] = {
        handId,
        folder: virtualFolder(state.company.name, hand.name),
        enabled: true,
        createdAt: Date.now(),
        missing: false,
        files: [],
      };
    }
    if (!map[key]) return;
    if (hand) map[key].folder = normalizeFolder(map[key].folder, hand.name);
    map[key].files = [...(map[key].files ?? []).filter((f) => f.name !== name), { name, size, modifiedAt: Date.now(), data }];
    const shots = map[key].files.filter((f) => f.name.startsWith('screenshots/')).sort((a, b) => a.modifiedAt - b.modifiedAt || a.name.localeCompare(b.name));
    if (shots.length > 20) {
      const drop = new Set(shots.slice(0, shots.length - 20).map((f) => f.name));
      map[key].files = map[key].files.filter((f) => !drop.has(f.name));
    }
    storeMachines(map);
  };
  const auditRow = (
    state: CompanyState,
    actor: string,
    handId: number | null,
    kind: string,
    action: string,
    summary: string,
    refKind: string,
    refId: string,
  ): AuditEntry => ({
    id: nextId(state.audit ?? []),
    at: Date.now(),
    actor,
    handId,
    kind,
    action,
    summary,
    refKind,
    refId,
  });

  const uniqueFromSet = (base: string, taken: Set<string>, maxLen: number): string => {
    const clean = base.trim();
    if (!taken.has(clean.toLowerCase())) {
      taken.add(clean.toLowerCase());
      return clean;
    }
    let n = 2;
    for (;;) {
      const suffix = ` ${n}`;
      const stem = [...clean].slice(0, Math.max(1, maxLen - suffix.length)).join('');
      const candidate = `${stem}${suffix}`;
      if (!taken.has(candidate.toLowerCase())) {
        taken.add(candidate.toLowerCase());
        return candidate;
      }
      n += 1;
    }
  };
  const applyStarterToState = (base: CompanyState, starter: StarterCompany) => {
    const now = Date.now();
    const hands = [...base.hands];
    const jobs = [...base.jobs];
    const channels = [...base.channels];
    const takenNames = new Set(hands.map((h) => h.name.trim().toLowerCase()));
    const takenTitles = new Set(jobs.map((j) => j.title.trim().toLowerCase()));
    const takenChannels = new Set(channels.map((c) => c.name.trim().toLowerCase()));
    const lookup = new Map<string, Hand>();
    const renamed: string[] = [];
    let addedHands = 0;
    let addedChannels = 0;
    let addedJobs = 0;
    for (const sh of starter.hands) {
      const unique = uniqueFromSet(sh.name, takenNames, 32);
      if (unique.toLowerCase() !== sh.name.trim().toLowerCase()) renamed.push(`${sh.name} -> ${unique}`);
      const hand: Hand = {
        id: nextId(hands),
        name: unique,
        position: sh.position,
        title: sh.title,
        dept: sh.dept,
        tone: sh.tone as Tone,
        variant: nameHash(unique) % 4,
        duties: [...sh.duties],
        tools: [...ALL_TOOLS],
        signoff: [sh.signoff],
        model: '',
        hiredAt: now,
        hiredBy: '',
      };
      hands.push(hand);
      lookup.set(sh.name, hand);
      addedHands += 1;
    }
    for (const raw of starter.channels) {
      const clean = raw.trim().replace(/^#/, '').trim();
      if (!clean || takenChannels.has(clean.toLowerCase())) continue;
      const baseId = `ch-${slugify(clean)}`;
      let id = baseId;
      let n = 2;
      while (channels.some((c) => c.id === id)) {
        id = `${baseId}-${n}`;
        n += 1;
      }
      channels.push({
        id,
        name: clean,
        kind: 'channel',
        handIds: [],
        position: Math.max(0, ...channels.map((c) => c.position)) + 1,
        createdAt: now,
      });
      takenChannels.add(clean.toLowerCase());
      addedChannels += 1;
    }
    for (const sj of starter.jobs) {
      const owner = lookup.get(sj.owner);
      if (!owner) continue;
      const title = uniqueFromSet(sj.title, takenTitles, 140);
      jobs.push({
        id: nextId(jobs),
        title,
        detail: sj.detail,
        status: 'open',
        ownerId: owner.id,
        ownerName: owner.name,
        ownerTitle: owner.title,
        ownerTone: owner.tone,
        ownerVariant: owner.variant,
        createdAt: now,
        updatedAt: now,
        dueDate: '',
        archived: false,
        archiveReason: '',
        waitingOn: '',
        hasUpdate: false,
        comments: [],
        files: [],
        schedule: null,
      });
      addedJobs += 1;
    }
    const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
    let message = `Added ${starter.name}: ${count(addedHands, 'hand', 'hands')}, ${count(addedChannels, 'channel', 'channels')} and ${count(addedJobs, 'open job', 'open jobs')}.`;
    if (renamed.length > 0) {
      message += ` Renamed because the name was already on the team: ${renamed.join('; ')}.`;
    }
    const nextState: CompanyState = {
      ...base,
      hands,
      channels,
      jobs,
      audit: [auditRow(base, ownerOf(base), null, 'settings', 'starter_added', message, 'settings', starter.id), ...(base.audit ?? [])],
    };
    return { state: nextState, message, addedHands, addedChannels, addedJobs, renamed };
  };

  /* ------------------------------------------- playbooks and schedules */
  const BROWSER_OFF = 'No browser surface is connected. Turn on the embedded web view feature to run browser steps.';
  const normalizeHost = (input: string): string => {
    let value = input.trim().toLowerCase();
    if (value.includes('://')) value = value.split('://')[1];
    value = value.split('/')[0] ?? '';
    const at = value.lastIndexOf('@');
    if (at >= 0) value = value.slice(at + 1);
    return (value.split(':')[0] ?? '').trim();
  };
  const siteAllowed = (state: CompanyState, host: string) => (state.allowedSites ?? []).some((s) => s.host === normalizeHost(host));
  const actionText = (step: PlaybookStep): string => {
    switch (step.kind) {
      case 'open_site': return `Open ${step.target}`;
      case 'read_text': return 'Read the page text';
      case 'fill_field': return `Fill "${step.target}" with "${step.value}"`;
      case 'click_button': return `Click "${step.target}"`;
      case 'wait_for': return `Wait for "${step.target}" to show on the page`;
      case 'read_number': return `Read the number from "${step.target}"`;
      case 'write_record': return `Write the record: ${step.target || step.value}`;
      default: return `Run step type ${step.kind}`;
    }
  };
  const nextRunAfter = (kind: string, everyHours: number, atTime: string, tzOffsetMin: number, now: number): number => {
    if (kind === 'hours') return now + Math.min(168, Math.max(1, everyHours)) * 60 * 60 * 1000;
    const [h, m] = atTime.split(':').map((n) => Number(n) || 0);
    const day = 24 * 60 * 60 * 1000;
    const localNow = now + tzOffsetMin * 60 * 1000;
    const localMidnight = localNow - (((localNow % day) + day) % day);
    let target = localMidnight + (h * 60 + m) * 60 * 1000;
    if (target <= localNow) target += day;
    return target - tzOffsetMin * 60 * 1000;
  };
  const runListeners = new Set<(run: PlaybookRun) => void>();
  const stopFlags = new Set<number>();
  const sleep = (ms: number) => new Promise<void>((resolve) => window.setTimeout(resolve, ms));
  const emitRun = (run: PlaybookRun) => {
    runListeners.forEach((fn) => fn({ ...run, steps: run.steps.map((s) => ({ ...s })) }));
  };
  /** Text of a public page the browser preview can show. example.com is a fixed
   *  IANA page, so the preview demo can wait for its words; every other page
   *  fails honestly because the preview has no real browser engine. */
  const previewPageText = (url: string): string => {
    if (normalizeHost(url) === 'example.com') {
      return 'Example Domain This domain is for use in illustrative examples in documents. You may use this domain in literature without prior coordination or asking for permission.';
    }
    return '';
  };
  const previewError = (what: string, url: string): string => {
    const host = normalizeHost(url);
    if (host === 'example.com') return `The browser preview cannot find ${what} on example.com. Use the desktop app on Windows to drive real pages.`;
    return `The browser preview has no real browser to drive ${host || 'this page'}. Use the desktop app on Windows.`;
  };
  const executePreviewRun = async (
    playbook: Playbook,
    runId: number,
    approvedStep: number | null,
  ): Promise<CompanyState> => {
    const readDraft = (): CompanyState => require();
    const saveRun = (draft: PlaybookRun): CompanyState => {
      const current = readDraft();
      const next = commit({
        ...current,
        playbookRuns: (current.playbookRuns ?? []).map((r) => (r.id === runId ? { ...draft, steps: draft.steps } : r)),
      });
      emitRun(draft);
      return next;
    };
    const addAudit = (handName: string, handId: number, action: string, summary: string) => {
      const current = readDraft();
      return commit({
        ...current,
        audit: [auditRow(current, handName, handId, 'playbook', action, summary, 'hand', String(handId)), ...(current.audit ?? [])],
      });
    };
    let index = Math.max(0, readDraft().playbookRuns?.find((r) => r.id === runId)?.currentStep ?? 0);
    while (index < playbook.steps.length) {
      const state = readDraft();
      const base = state.playbookRuns?.find((r) => r.id === runId);
      if (!base || base.status !== 'running') return state;
      const draft: PlaybookRun = { ...base, steps: base.steps.map((s) => ({ ...s })) };
      const hand = state.hands.find((h) => h.id === draft.handId);
      const handName = hand?.name ?? 'A hand';
      // A hand whose machine is off does no work until it is turned on.
      const vm = loadMachines()[String(draft.handId)];
      if (vm && !vm.enabled) {
        draft.status = 'stopped';
        draft.result = 'Stopped: the machine was turned off.';
        draft.finishedAt = Date.now();
        draft.steps[index] = { ...draft.steps[index], status: 'stopped', detail: 'Stopped: the machine was turned off.', at: Date.now() };
        saveRun(draft);
        return addAudit(handName, draft.handId, 'run_stopped', `Stopped playbook "${playbook.name}" at step ${index + 1}: the machine was turned off`);
      }
      const job = draft.jobId != null ? state.jobs.find((j) => j.id === draft.jobId) : undefined;
      const step = playbook.steps[index];
      index = Math.max(0, draft.currentStep);
      if (step.askFirst && approvedStep !== index) {
        const page = draft.currentUrl.trim() || step.target;
        const cardId = nextId(state.approvals);
        const card: Approval = {
          id: cardId,
          handId: draft.handId,
          handName,
          kind: 'playbook',
          title: `Playbook "${playbook.name}": step ${index + 1} — ${step.title}`,
          recipient: null,
          content: `Playbook: ${playbook.name}\nStep ${index + 1}: ${step.title}\nPage: ${page.trim() || 'No page open yet'}\nAction: ${actionText(step)}`,
          originalContent: '',
          status: 'pending',
          createdAt: Date.now(),
          decidedAt: null,
          decidedBy: null,
          doneAt: null,
          jobId: draft.jobId,
          jobTitle: job?.title ?? '',
          chatChannel: 'general',
          facts: [
            { label: 'Page', value: page.trim() || 'No page open yet' },
            { label: 'Action', value: actionText(step) },
          ],
          hasUpdate: false,
          playbookRunId: runId,
        };
        draft.status = 'paused';
        draft.currentStep = index;
        draft.approvalId = cardId;
        draft.result = `Waiting for your approval before step ${index + 1} (${step.title}).`;
        draft.steps[index] = { ...draft.steps[index], status: 'paused', detail: 'Waiting for your approval.', at: Date.now() };
        const paused = commit({ ...state, approvals: [card, ...state.approvals], playbookRuns: state.playbookRuns!.map((r) => (r.id === runId ? { ...draft, steps: draft.steps } : r)) });
        emitRun(draft);
        return addAudit(handName, draft.handId, 'run_paused', `Paused playbook "${playbook.name}" at step ${index + 1} (${step.title}): needs your approval`);
      }
      const host = step.kind === 'open_site' ? normalizeHost(step.target) : step.kind === 'write_record' ? '' : normalizeHost(draft.currentUrl);
      if (host && !siteAllowed(state, host)) {
        draft.status = 'refused';
        draft.failedStep = `${index + 1}. ${step.title}`;
        draft.needsAllowHost = host;
        draft.result = `Step ${index + 1} (${step.title}) refused: ${host} is not on the allowed sites list. Allow the site, then run again.`;
        draft.finishedAt = Date.now();
        draft.steps[index] = { ...draft.steps[index], status: 'refused', detail: `${host} is not on the allowed sites list.`, url: step.kind === 'open_site' ? step.target : draft.currentUrl, at: Date.now() };
        saveRun(draft);
        return addAudit(handName, draft.handId, 'run_refused', `Refused playbook "${playbook.name}" at step ${index + 1} (${step.title}): ${host} is not on the allowed sites list`);
      }
      // Live: show the step in progress and the page it is on.
      draft.currentStep = index;
      draft.result = `Step ${index + 1} (${step.title}): in progress`;
      draft.steps[index] = {
        ...draft.steps[index],
        status: 'running',
        detail: 'In progress…',
        url: step.kind === 'open_site' ? step.target : draft.currentUrl,
        at: Date.now(),
      };
      saveRun(draft);
      await sleep(step.kind === 'wait_for' ? 1400 : 850);
      if (stopFlags.has(runId)) {
        stopFlags.delete(runId);
        draft.status = 'stopped';
        draft.result = `Stopped at step ${index + 1} (${step.title}): you pressed Discard.`;
        draft.finishedAt = Date.now();
        draft.steps[index] = { ...draft.steps[index], status: 'stopped', detail: 'Stopped: you pressed Discard.', at: Date.now() };
        saveRun(draft);
        return addAudit(handName, draft.handId, 'run_stopped', `Stopped playbook "${playbook.name}" at step ${index + 1}: you pressed Discard`);
      }
      let error: string | null = null;
      let detail = '';
      if (step.kind === 'open_site') {
        const parsedHost = checkHttpUrl(step.target);
        if (!parsedHost) {
          error = 'Only http and https addresses can be opened. Local files and file paths are blocked.';
        } else {
          draft.currentUrl = step.target;
          detail = `Opened ${step.target}`;
        }
      } else if (step.kind === 'read_text') {
        const text = previewPageText(draft.currentUrl);
        if (!text) error = previewError('any text', draft.currentUrl);
        else detail = `Read: "${text.slice(0, 160)}${text.length > 160 ? '…' : ''}"`;
      } else if (step.kind === 'wait_for') {
        const text = previewPageText(draft.currentUrl);
        if (!text) error = previewError('that text', draft.currentUrl);
        else if (text.toLowerCase().includes(step.target.trim().toLowerCase())) detail = `Saw "${step.target}" on the page`;
        else error = `The page did not show "${step.target}" within 15 seconds.`;
      } else if (step.kind === 'fill_field') {
        error = previewError(`the field "${step.target}"`, draft.currentUrl);
      } else if (step.kind === 'click_button') {
        error = previewError(`the button "${step.target}"`, draft.currentUrl);
      } else if (step.kind === 'read_number') {
        error = previewError(`the number "${step.target}"`, draft.currentUrl);
      } else if (step.kind === 'write_record') {
        if (draft.jobId != null) {
          const comment = {
            id: nextId(state.jobs.flatMap((j) => j.comments)),
            jobId: draft.jobId,
            author: handName,
            handId: draft.handId,
            content: `Playbook "${playbook.name}": ${step.target || step.value}`,
            createdAt: Date.now(),
          };
          const current = readDraft();
          commit({ ...current, jobs: current.jobs.map((j) => (j.id === draft.jobId ? { ...j, comments: [...j.comments, comment], updatedAt: Date.now() } : j)) });
          detail = `Wrote a record on job #${draft.jobId}`;
        } else {
          error = 'Link a job to this run to write a record.';
        }
      }
      if (error) {
        draft.status = 'failed';
        draft.failedStep = `${index + 1}. ${step.title}`;
        draft.result = `Step ${index + 1} (${step.title}) failed: ${error}`;
        draft.finishedAt = Date.now();
        draft.steps[index] = { ...draft.steps[index], status: 'failed', detail: draft.result, url: step.kind === 'open_site' ? step.target : draft.currentUrl, at: Date.now() };
        saveRun(draft);
        return addAudit(handName, draft.handId, 'run_failed', `Playbook "${playbook.name}" stopped at step ${index + 1} (${step.title}): ${draft.result}`);
      }
      draft.result = detail;
      let shot = '';
      if (step.kind !== 'write_record') {
        const data = previewScreenshot(step.title, draft.currentUrl);
        if (data) {
          shot = `screenshots/run-${runId}-step-${index + 1}.jpg`;
          saveVirtualFile(state, draft.handId, shot, data, data.length);
        }
      }
      draft.steps[index] = { ...draft.steps[index], status: 'done', detail, url: draft.currentUrl, at: Date.now(), screenshot: shot };
      index += 1;
      draft.currentStep = index;
      saveRun(draft);
      addAudit(handName, draft.handId, 'step_done', `Playbook "${playbook.name}" step ${index} (${step.title}): ${detail}`);
    }
    const finalState = readDraft();
    const finalRun = finalState.playbookRuns?.find((r) => r.id === runId);
    if (finalRun && finalRun.status === 'running') {
      const done: PlaybookRun = {
        ...finalRun,
        status: 'done',
        currentStep: playbook.steps.length,
        result: `Finished ${playbook.steps.length} of ${playbook.steps.length} steps.`,
        finishedAt: Date.now(),
        steps: finalRun.steps.map((s) => ({ ...s })),
      };
      saveRun(done);
      const hand = finalState.hands.find((h) => h.id === done.handId);
      return addAudit(hand?.name ?? 'A hand', done.handId, 'run_finished', `Finished playbook "${playbook.name}" with ${playbook.steps.length} of ${playbook.steps.length} steps`);
    }
    return finalState;
  };
  const checkHttpUrl = (url: string): string | null => {
    const raw = url.trim();
    if (!/^https?:\/\//i.test(raw)) return null;
    if (raw.startsWith('/') || raw.toLowerCase().startsWith('file:')) return null;
    try {
      return new URL(raw).hostname.toLowerCase();
    } catch {
      return null;
    }
  };

  const api: RosterApi = {
    inTauri: false,
    async bootstrap(): Promise<Bootstrap> {
      const stored = load();
      const state = stored
        ? (() => {
            const map = ensureWorkshop(stored);
            const machines = buildMachines(stored, map);
            return { ...stored, machines, org: buildOrg(stored, machines) };
          })()
        : null;
      return {
        version: '0.1.8',
        state,
        positions: POSITIONS,
        defaultDir: `~/Documents/Roster/${slugify('')}`,
        pointerError: null,
        fatalError: null,
        dataFolder: null,
        webviewEnabled: true,
        webviewError: null,
      };
    },
    async defaultCompanyDir(name: string) {
      return `~/Documents/Roster/${slugify(name)}`;
    },
    async createCompany(input: NewCompany) {
      const now = Date.now();
      storeMachines({});
      let state: CompanyState = {
        company: {
          name: input.name.trim(),
          does: input.does.trim(),
          offPlate: input.offPlate.trim(),
          folder: input.folder.trim() || `~/Documents/Roster/${slugify(input.name)}`,
          createdAt: now,
          ownerName: (input.ownerName ?? '').trim(),
        },
        hands: [],
        messages: [],
        jobs: [],
        approvals: [],
        log: [],
        rules: [
          ...STARTER_RULES.map((text, index) => ({ id: index + 1, text, source: 'Starter', createdAt: now })),
          ...HANDS_TALK_RULES.map((text, index) => ({ id: STARTER_RULES.length + index + 1, text, source: 'How hands talk', createdAt: now })),
          ...LOOKS_RULES.map((text, index) => ({ id: STARTER_RULES.length + HANDS_TALK_RULES.length + index + 1, text, source: 'How a real company looks', createdAt: now })),
        ],
        incidents: [],
        settings: defaultSettings(),
        channels: [],
        archivedJobs: [],
        notifications: [],
        audit: [],
        sales: { contacts: [], deals: [] },
        support: { tickets: [], refunds: [] },
        finance: { spend: [], invoices: [] },
        ops: { suppliers: [], orders: [], schedules: [], blocker: { line: '', updatedAt: 0, updatedBy: '' } },
        playbooks: [],
        playbookRuns: [],
        allowedSites: [],
      };
      const starterId = input.starter?.trim();
      if (starterId) {
        const starter = findStarter(starterId);
        if (!starter) throw new Error(`There is no starter company called "${starterId}". Pick Studio, Shop or Agency.`);
        state = applyStarterToState(state, starter).state;
      }
      return commit(state);
    },
    async applyStarter(starterId: string): Promise<StarterApplyResult> {
      const state = require();
      const starter = findStarter(starterId);
      if (!starter) throw new Error(`There is no starter company called "${starterId.trim()}". Pick Studio, Shop or Agency.`);
      const applied = applyStarterToState(state, starter);
      const next = commit(applied.state);
      return {
        state: next,
        message: applied.message,
        addedHands: applied.addedHands,
        addedChannels: applied.addedChannels,
        addedJobs: applied.addedJobs,
        renamed: applied.renamed,
      };
    },
    async loadState() {
      return require();
    },
    async hireHand(name: string, position: string, model: string, custom?: CustomRoleInput | null) {
      const state = require();
      const trimmed = name.trim();
      if (!trimmed) throw new Error('Give the hand a name.');
      let hand: Hand;
      const nextHandId = nextId(state.hands);
      if (custom) {
        const title = custom.title.trim();
        if (!title) throw new Error('Give the custom role a title.');
        const duties = custom.duties.map((d) => d.trim()).filter(Boolean);
        if (duties.length === 0) duties.push(`Own ${title} work on the board and report clearly.`);
        const tools = [...ALL_TOOLS];
        hand = {
          id: nextHandId,
          name: trimmed,
          position: customPositionId(title),
          title,
          dept: custom.dept.trim() || 'Team',
          tone: (custom.tone || 'blue') as Tone,
          variant: nameHash(trimmed) % 4,
          duties,
          tools,
          signoff: ["Anything that leaves the company needs the owner's approval."],
          model: model.trim(),
          hiredAt: Date.now(),
          hiredBy: '',
        };
      } else {
        const def = POSITIONS.find((p) => p.id === position);
        if (!def) throw new Error(`Unknown position: ${position}`);
        hand = {
          id: nextHandId,
          name: trimmed,
          position: def.id,
          title: def.title,
          dept: def.dept,
          tone: def.tone as Tone,
          variant: (def.variant + (nameHash(trimmed) % 2)) % 4,
          duties: def.duties,
          tools: [...ALL_TOOLS],
          signoff: def.signoff,
          model: model.trim(),
          hiredAt: Date.now(),
          hiredBy: '',
        };
      }
      const channel: Channel = {
        id: `hand-${hand.id}`,
        name: hand.name,
        kind: 'direct',
        handIds: [hand.id],
        position: Math.max(0, ...state.channels.map((c) => c.position)) + 1,
        createdAt: hand.hiredAt,
      };
      const map = loadMachines();
      const folder = virtualFolder(state.company.name, hand.name);
      map[String(hand.id)] = { handId: hand.id, folder, enabled: true, createdAt: hand.hiredAt, missing: false, files: [] };
      storeMachines(map);
      return commit({
        ...state,
        hands: [...state.hands, hand],
        channels: [...state.channels, channel],
        audit: [
          auditRow(state, hand.name, hand.id, 'machine', 'created', `Created the machine folder ${folder} for ${hand.name}`, 'hand', String(hand.id)),
          ...(state.audit ?? []),
        ],
      });
    },
    async addJob(title: string, detail: string, ownerId: number) {
      const state = require();
      if (!title.trim()) throw new Error('Give the job a title.');
      const owner = state.hands.find((h) => h.id === ownerId);
      if (!owner) throw new Error('A job needs one owner. Pick a hand first.');
      const duplicate = state.jobs.find((j) => !j.archived && j.title.trim().toLowerCase() === title.trim().toLowerCase());
      if (duplicate) throw new Error(`A job with this title already exists: #${duplicate.id} "${duplicate.title}" (${duplicate.status}). Update the existing job instead of adding a duplicate.`);
      const now = Date.now();
      const job: Job = {
        id: nextId(state.jobs),
        title: title.trim(),
        detail: detail.trim(),
        status: 'open',
        ownerId: owner.id,
        ownerName: owner.name,
        ownerTitle: owner.title,
        ownerTone: owner.tone,
        ownerVariant: owner.variant,
        createdAt: now,
        updatedAt: now,
        dueDate: '',
        archived: false,
        archiveReason: '',
        waitingOn: '',
        hasUpdate: false,
        comments: [],
      };
      return commit({
        ...state,
        jobs: [...state.jobs, job],
        audit: [auditRow(state, ownerOf(state), null, 'job', 'created', `Created job #${job.id} "${job.title}"`, 'job', String(job.id)), ...(state.audit ?? [])],
      });
    },
    async updateJob(jobId: number, patch) {
      const state = require();
      if (patch.ownerId !== undefined && !state.hands.some((h) => h.id === patch.ownerId)) {
        throw new Error('A job needs one hand owner.');
      }
      if (patch.title !== undefined && !patch.title.trim()) throw new Error('Give the job a title.');
      const current = state.jobs.find((j) => j.id === jobId);
      if (!current) throw new Error(`Job ${jobId} does not exist.`);
      if (patch.status === 'waiting' && current.status !== 'waiting') {
        throw new Error('Use set_waiting to move a job to waiting and say who it waits on.');
      }
      return commit({
        ...state,
        jobs: state.jobs.map((job) => {
          if (job.id !== jobId) return job;
          const owner = patch.ownerId !== undefined ? state.hands.find((h) => h.id === patch.ownerId) : undefined;
          return {
            ...job,
            ...(patch.title !== undefined ? { title: patch.title.trim() } : {}),
            ...(patch.detail !== undefined ? { detail: patch.detail.trim() } : {}),
            ...(patch.status !== undefined ? { status: patch.status, waitingOn: patch.status === 'waiting' ? job.waitingOn : '' } : {}),
            ...(patch.dueDate !== undefined ? { dueDate: patch.dueDate.trim() } : {}),
            ...(owner ? { ownerId: owner.id, ownerName: owner.name, ownerTitle: owner.title, ownerTone: owner.tone, ownerVariant: owner.variant } : {}),
            updatedAt: Date.now(),
          };
        }),
      });
    },
    async addJobComment(jobId: number, content: string) {
      const state = require();
      if (!content.trim()) throw new Error('Write a comment first.');
      const job = state.jobs.find((j) => j.id === jobId);
      if (!job) throw new Error(`Job ${jobId} does not exist.`);
      const now = Date.now();
      const comment = {
        id: nextId(state.jobs.flatMap((j) => j.comments)),
        jobId,
        author: ownerOf(state),
        handId: null,
        content: content.trim(),
        createdAt: now,
      };
      return commit({
        ...state,
        jobs: state.jobs.map((j) => (j.id === jobId ? { ...j, comments: [...j.comments, comment], updatedAt: now } : j)),
      });
    },
    async archiveJob(jobId: number, reason: string) {
      const state = require();
      if (!reason.trim()) throw new Error('Give a reason for archiving this job.');
      const job = state.jobs.find((j) => j.id === jobId);
      if (!job) throw new Error(`Job ${jobId} does not exist.`);
      const now = Date.now();
      return commit({
        ...state,
        jobs: state.jobs.map((j) => (j.id === jobId ? { ...j, archived: true, archiveReason: reason.trim(), updatedAt: now } : j)),
      });
    },
    async clearDone() {
      const state = require();
      return commit({
        ...state,
        jobs: state.jobs.map((j) => (j.status === 'done' && !j.archived ? { ...j, archived: true, archiveReason: 'Cleared done', updatedAt: Date.now() } : j)),
      });
    },
    async moveJob(jobId: number, status: JobStatus) {
      const state = require();
      return commit({
        ...state,
        jobs: state.jobs.map((job) => (job.id === jobId ? { ...job, status, waitingOn: status === 'waiting' ? job.waitingOn : '', updatedAt: Date.now() } : job)),
      });
    },
    async restoreJob(jobId: number) {
      const state = require();
      const job = state.jobs.find((j) => j.id === jobId);
      if (!job) throw new Error(`Job ${jobId} does not exist.`);
      if (!job.archived) throw new Error('That job is already on the board.');
      return commit({
        ...state,
        jobs: state.jobs.map((j) => (j.id === jobId ? { ...j, archived: false, archiveReason: '', updatedAt: Date.now() } : j)),
      });
    },
    async addChannel(name: string) {
      const state = require();
      const clean = name.trim().replace(/^#+/, '').trim();
      if (!clean) throw new Error('Give the channel a name.');
      if (clean.length > 40) throw new Error('Keep the channel name to 40 characters or fewer.');
      if (state.channels.some((c) => c.name.toLowerCase() === clean.toLowerCase())) {
        throw new Error(`A channel named "${clean}" already exists.`);
      }
      const base = `ch-${slugify(clean)}`;
      let id = base;
      let n = 2;
      while (state.channels.some((c) => c.id === id)) { id = `${base}-${n}`; n += 1; }
      const channel: Channel = {
        id,
        name: clean,
        kind: 'channel',
        handIds: [],
        position: Math.max(0, ...state.channels.map((c) => c.position)) + 1,
        createdAt: Date.now(),
      };
      return commit({
        ...state,
        channels: [...state.channels, channel],
        audit: [auditRow(state, ownerOf(state), null, 'channel', 'created', `Created channel #${clean}`, 'channel', id), ...(state.audit ?? [])],
      });
    },
    async renameChannel(id: string, name: string) {
      const state = require();
      const current = state.channels.find((c) => c.id === id);
      if (!current) throw new Error(`Channel ${id} does not exist.`);
      if (current.kind !== 'channel') throw new Error('Direct chats are named after their hands and cannot be renamed.');
      const clean = name.trim().replace(/^#+/, '').trim();
      if (!clean) throw new Error('Give the channel a name.');
      if (clean.length > 40) throw new Error('Keep the channel name to 40 characters or fewer.');
      if (state.channels.some((c) => c.id !== id && c.name.toLowerCase() === clean.toLowerCase())) {
        throw new Error(`A channel named "${clean}" already exists.`);
      }
      return commit({ ...state, channels: state.channels.map((c) => (c.id === id ? { ...c, name: clean } : c)) });
    },
    async deleteChannel(id: string) {
      const state = require();
      const current = state.channels.find((c) => c.id === id);
      if (!current) throw new Error(`Channel ${id} does not exist.`);
      if (current.kind !== 'channel') throw new Error('Direct chats cannot be deleted.');
      if (state.channels.filter((c) => c.kind === 'channel').length <= 1) throw new Error('This is the last channel and cannot be deleted.');
      if (current.id === 'general') throw new Error('# general is the main room and cannot be deleted.');
      const removed = state.messages.filter((m) => m.channel === id).length;
      return commit({
        ...state,
        channels: state.channels.filter((c) => c.id !== id),
        messages: state.messages.filter((m) => m.channel !== id),
        audit: [
          auditRow(state, ownerOf(state), null, 'channel', 'deleted', `Deleted channel #${current.name} with ${removed} ${removed === 1 ? 'message' : 'messages'}`, 'channel', id),
          ...(state.audit ?? []).filter((entry) => !(entry.kind === 'message' && entry.refKind === 'chat' && entry.refId === id)),
        ],
      });
    },
    async deleteChat(id: string) {
      const state = require();
      const current = state.channels.find((c) => c.id === id);
      if (!current) throw new Error(`Chat ${id} does not exist.`);
      if (current.kind !== 'direct' && current.kind !== 'hand') throw new Error('Only direct chats can be deleted here.');
      if (current.kind === 'direct') {
        const deleted = loadDeletedChats();
        deleted.add(id);
        saveDeletedChats(deleted);
      }
      const removed = state.messages.filter((m) => m.channel === id).length;
      return commit({
        ...state,
        channels: state.channels.filter((c) => c.id !== id),
        messages: state.messages.filter((m) => m.channel !== id),
        audit: [
          auditRow(state, ownerOf(state), null, 'channel', 'deleted', `Deleted chat ${current.name} with ${removed} ${removed === 1 ? 'message' : 'messages'}`, 'channel', id),
          ...(state.audit ?? []).filter((entry) => !(entry.kind === 'message' && entry.refKind === 'chat' && entry.refId === id)),
        ],
      });
    },
    async startHandChat(handId: number) {
      const state = require();
      if (!state.hands.some((h) => h.id === handId)) throw new Error('That hand is no longer on the team.');
      const deleted = loadDeletedChats();
      deleted.delete(`hand-${handId}`);
      saveDeletedChats(deleted);
      return commit({ ...state, channels: [...state.channels] });
    },
    async searchChatMessages(query: string) {
      const state = require();
      const clean = query.trim().toLowerCase();
      if (!clean) return [];
      const live = new Set(state.channels.map((c) => c.id));
      return state.messages.filter((m) => live.has(m.channel) && m.content.toLowerCase().includes(clean));
    },
    async reorderChannels(ids: string[]) {
      const state = require();
      for (const id of ids) {
        if (!state.channels.some((c) => c.id === id)) throw new Error(`Channel ${id} does not exist.`);
      }
      const order = [...ids.filter((id) => state.channels.some((c) => c.id === id))];
      for (const c of state.channels) if (!order.includes(c.id)) order.push(c.id);
      return commit({
        ...state,
        channels: state.channels.map((c) => ({ ...c, position: order.indexOf(c.id) + 1 })),
      });
    },
    async clearChat(channel: string) {
      const state = require();
      if (!state.channels.some((c) => c.id === channel)) throw new Error(`Channel ${channel} does not exist.`);
      return commit({
        ...state,
        messages: state.messages.filter((m) => m.channel !== channel),
        audit: (state.audit ?? []).filter((entry) => !(entry.kind === 'message' && entry.refKind === 'chat' && entry.refId === channel)),
      });
    },
    async approveApproval(id: number) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval) throw new Error('That approval does not exist.');
      if (approval.status !== 'pending') throw new Error(`This approval is already ${approval.status}.`);
      const now = Date.now();
      // A playbook card resumes its paused run from the exact step.
      if (approval.kind === 'playbook' && approval.playbookRunId != null) {
        const run = state.playbookRuns?.find((r) => r.id === approval.playbookRunId);
        const playbook = run ? state.playbooks?.find((p) => p.id === run.playbookId) : undefined;
        if (!run || !playbook) throw new Error('The paused run for this card is gone.');
        const actor = ownerOf(state);
        const resumeAt = Math.max(0, run.currentStep);
        const updatedRun: PlaybookRun = {
          ...run,
          status: 'running',
          approvalId: null,
          steps: run.steps.map((s, i) => (i === resumeAt ? { ...s, status: 'pending' as const, detail: 'Approved. The hand continues from this step.' } : s)),
        };
        let next: CompanyState = {
          ...state,
          approvals: state.approvals.map((a) => (a.id === id ? { ...a, status: 'approved' as const, decidedAt: now, decidedBy: actor, doneAt: null } : a)),
          playbookRuns: state.playbookRuns!.map((r) => (r.id === run.id ? updatedRun : r)),
          log: [
            { id: nextId(state.log), at: now, actor, action: 'approved', approvalId: id, detail: `Approved playbook "${playbook.name}" step ${resumeAt + 1} for ${approval.handName}` },
            ...state.log,
          ],
        };
        next = {
          ...next,
          audit: [
            auditRow(next, actor, run.handId, 'playbook', 'run_approved', `Approved playbook "${playbook.name}" at step ${resumeAt + 1}; the hand continues`, 'hand', String(run.handId)),
            auditRow(next, actor, null, 'card', 'approved', `Approved playbook "${playbook.name}"`, 'card', String(id)),
            ...next.audit,
          ],
        };
        commit(next);
        emitRun(updatedRun);
        return await executePreviewRun(playbook, run.id, resumeAt);
      }
      const updated: Approval = { ...approval, status: 'approved', decidedAt: now, decidedBy: ownerOf(state), doneAt: null };
      let next: CompanyState = {
        ...state,
        approvals: state.approvals.map((a) => (a.id === id ? updated : a)),
        log: [
          { id: nextId(state.log), at: now, actor: ownerOf(state), action: 'approved', approvalId: id, detail: `Approved ${approval.kind} "${approval.title}"${approval.recipient ? ` to ${approval.recipient}` : ''} for ${approval.handName}` },
          ...state.log,
        ],
      };
      // Approving a channel card creates the channel only now.
      if (approval.kind === 'channel' && approval.channel) {
        const clean = approval.channel.name.trim().replace(/^#+/, '').trim();
        if (clean && !next.channels.some((c) => c.name.toLowerCase() === clean.toLowerCase())) {
          const base = `ch-${slugify(clean)}`;
          let cid = base;
          let n = 2;
          while (next.channels.some((c) => c.id === cid)) { cid = `${base}-${n}`; n += 1; }
          const channel: Channel = {
            id: cid,
            name: clean,
            kind: 'channel',
            handIds: [],
            position: Math.max(0, ...next.channels.map((c) => c.position)) + 1,
            createdAt: now,
          };
          next = {
            ...next,
            channels: [...next.channels, channel],
            audit: [auditRow(next, ownerOf(state), null, 'channel', 'created', `Created channel #${clean}`, 'channel', cid), ...next.audit],
          };
        }
      }
      // Approving a hire card creates the hand for real, straight away.
      if (approval.kind === 'hire' && approval.hire) {
        const draft = approval.hire;
        const def = POSITIONS.find((p) => p.id === draft.position);
        const isCustom = Boolean(draft.tone || draft.duties?.length || draft.dept);
        if (def || isCustom) {
          const hand: Hand = {
            id: nextId(state.hands),
            name: draft.name,
            position: def && !isCustom ? def.id : draft.position || customPositionId(draft.title),
            title: draft.title || def?.title || 'Hand',
            dept: draft.dept || def?.dept || 'Team',
            tone: (draft.tone || def?.tone || 'blue') as Tone,
            variant: (draft.variant ?? def?.variant ?? 0) + (nameHash(draft.name) % 2),
            duties: draft.duties?.length ? draft.duties : def?.duties ?? [],
            tools: [...ALL_TOOLS],
            signoff: draft.signoff?.length ? draft.signoff : def?.signoff ?? ["Anything that leaves the company needs the owner's approval."],
            model: '',
            hiredAt: now,
            hiredBy: approval.handName,
          };
          const map = loadMachines();
          const folder = virtualFolder(state.company.name, hand.name);
          map[String(hand.id)] = { handId: hand.id, folder, enabled: true, createdAt: now, missing: false, files: [] };
          storeMachines(map);
          next = { ...next, audit: [auditRow(next, hand.name, hand.id, 'machine', 'created', `Created the machine folder ${folder} for ${hand.name}`, 'hand', String(hand.id)), ...next.audit] };
          const welcome: Message = {
            id: nextId(state.messages),
            channel: 'general',
            role: 'hand',
            author: hand.name,
            handId: hand.id,
            content: `Hi, I'm ${hand.name} — your new ${hand.title}. ${hand.duties[0] ?? ''} Approved by ${ownerOf(state)}.`,
            createdAt: now,
          };
          const channel: Channel = {
            id: `hand-${hand.id}`,
            name: hand.name,
            kind: 'direct',
            handIds: [hand.id],
            position: Math.max(0, ...next.channels.map((c) => c.position)) + 1,
            createdAt: now,
          };
          next = { ...next, hands: [...state.hands, hand], channels: [...next.channels, channel], messages: [...state.messages, welcome] };
        }
      }
      next = {
        ...next,
        audit: [
          auditRow(next, ownerOf(state), null, 'card', 'approved', `Approved ${approval.kind} "${approval.title}"${approval.recipient ? ` to ${approval.recipient}` : ''}`, 'card', String(id)),
          ...next.audit,
        ],
      };
      return commit(next);
    },
    async editHireApproval(id: number, name?: string, position?: string) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval || !approval.hire) throw new Error('That hire card does not exist.');
      if (approval.status !== 'pending') throw new Error(`This approval is already ${approval.status}. It can no longer be edited.`);
      const draft = { ...approval.hire };
      if (name !== undefined) {
        if (!name.trim()) throw new Error('Give the hand a name.');
        draft.name = name.trim();
      }
      if (position !== undefined) {
        const def = POSITIONS.find((p) => p.id === position);
        if (!def) throw new Error(`Unknown position: ${position}`);
        draft.position = def.id;
        draft.title = def.title;
      }
      const title = `Hire ${draft.name} as ${draft.title}`;
      const content = [
        `Hire: ${draft.name}`,
        `Role: ${draft.title} (${draft.position})`,
        `Why: ${draft.why}`,
        ...(draft.chiefAgreed ? ['Chief of Staff agreed.'] : []),
        ...(draft.interview.length ? ['', 'Interview:', ...draft.interview.flatMap((qa) => [`Q: ${qa.question}`, `A: ${qa.answer}`])] : []),
      ].join('\n');
      const now = Date.now();
      return commit({
        ...state,
        approvals: state.approvals.map((a) => (a.id === id ? { ...a, originalContent: a.originalContent || a.content, title, content, hire: draft } : a)),
        log: [
          { id: nextId(state.log), at: now, actor: ownerOf(state), action: 'edited', approvalId: id, detail: `Edited hire card to ${draft.name} as ${draft.title}` },
          ...state.log,
        ],
        audit: [auditRow(state, ownerOf(state), null, 'card', 'edited', `Edited the text of hire card #${id} "${approval.title}"`, 'card', String(id)), ...(state.audit ?? [])],
      });
    },
    async editApproval(id: number, content: string) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval) throw new Error('That approval does not exist.');
      if (approval.status !== 'pending') throw new Error(`This approval is already ${approval.status}.`);
      if (!content.trim()) throw new Error('The content cannot be empty. Use Discard to drop it.');
      const now = Date.now();
      return commit({
        ...state,
        approvals: state.approvals.map((a) =>
          a.id === id ? { ...a, originalContent: a.originalContent || a.content, content: content.trim() } : a,
        ),
        log: [
          { id: nextId(state.log), at: now, actor: ownerOf(state), action: 'edited', approvalId: id, detail: `Edited ${approval.kind} "${approval.title}" for ${approval.handName}` },
          ...state.log,
        ],
        audit: [auditRow(state, ownerOf(state), null, 'card', 'edited', `Edited the text of ${approval.kind} card #${id} "${approval.title}"`, 'card', String(id)), ...(state.audit ?? [])],
      });
    },
    async discardApproval(id: number) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval) throw new Error('That approval does not exist.');
      if (approval.status !== 'pending') throw new Error(`This approval is already ${approval.status}.`);
      const now = Date.now();
      if (approval.kind === 'playbook' && approval.playbookRunId != null) {
        const run = state.playbookRuns?.find((r) => r.id === approval.playbookRunId);
        if (run) {
          const actor = ownerOf(state);
          const stoppedAt = Math.max(0, run.currentStep);
          const stopped: PlaybookRun = {
            ...run,
            status: 'stopped',
            finishedAt: now,
            result: `Stopped at step ${stoppedAt + 1} (${run.steps[stoppedAt]?.title ?? ''}): you discarded the approval card.`,
            steps: run.steps.map((s, i) => (i === stoppedAt ? { ...s, status: 'stopped' as const, detail: 'You discarded the card. The run stopped here.', at: now } : s)),
          };
          return commit({
            ...state,
            approvals: state.approvals.map((a) => (a.id === id ? { ...a, status: 'discarded' as const, decidedAt: now, decidedBy: actor, doneAt: null } : a)),
            playbookRuns: state.playbookRuns!.map((r) => (r.id === run.id ? stopped : r)),
            audit: [
              auditRow(state, actor, run.handId, 'playbook', 'run_stopped', `Stopped playbook "${run.playbookName}" at step ${stoppedAt + 1}: you discarded the approval card`, 'hand', String(run.handId)),
              auditRow(state, actor, null, 'card', 'discarded', `Discarded playbook card #${id} "${approval.title}". Nothing was done.`, 'card', String(id)),
              ...(state.audit ?? []),
            ],
          });
        }
      }
      return commit({
        ...state,
        approvals: state.approvals.map((a) => (a.id === id ? { ...a, status: 'discarded', decidedAt: now, decidedBy: ownerOf(state), doneAt: null } : a)),
        log: [
          { id: nextId(state.log), at: now, actor: ownerOf(state), action: 'discarded', approvalId: id, detail: `Discarded ${approval.kind} "${approval.title}" from ${approval.handName}` },
          ...state.log,
        ],
        audit: [auditRow(state, ownerOf(state), null, 'card', 'discarded', `Discarded ${approval.kind} card #${id} "${approval.title}". Nothing was done.`, 'card', String(id)), ...(state.audit ?? [])],
      });
    },
    async undoApproval(id: number) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval) throw new Error('That approval does not exist.');
      if (approval.status === 'pending') throw new Error('This card is still pending. There is nothing to undo.');
      if (approval.decidedAt === null || Date.now() - approval.decidedAt > 10_000) {
        throw new Error('More than ten seconds have passed since this card was decided. It is locked.');
      }
      const before = state.audit ?? [];
      let next: CompanyState = {
        ...state,
        approvals: state.approvals.map((a) =>
          a.id === id ? { ...a, status: 'pending', decidedAt: null, decidedBy: null, doneAt: null } : a,
        ),
        log: state.log.filter((entry) => !(entry.approvalId === id && (entry.action === 'approved' || entry.action === 'discarded' || entry.action === 'done' || entry.action === 'edited' && entry.at > (approval.decidedAt ?? 0)))),
      };
      // Undo removes the channel or hand the approval created, so nothing is left recorded.
      if (approval.status === 'approved' && approval.kind === 'channel' && approval.channel) {
        const clean = approval.channel.name.trim().replace(/^#+/, '').trim().toLowerCase();
        const created = state.channels.find((c) => c.kind === 'channel' && c.name.toLowerCase() === clean && c.createdAt >= (approval.decidedAt ?? 0));
        if (created) {
          next = {
            ...next,
            channels: next.channels.filter((c) => c.id !== created.id),
            messages: next.messages.filter((m) => m.channel !== created.id),
          };
        }
      }
      if (approval.status === 'approved' && approval.kind === 'hire' && approval.hire) {
        const hiredAt = approval.decidedAt ?? 0;
        const hand = state.hands.find((h) => h.name === approval.hire?.name && h.hiredAt >= hiredAt);
        if (hand) {
          next = {
            ...next,
            hands: next.hands.filter((h) => h.id !== hand.id),
            channels: next.channels.filter((c) => c.id !== `hand-${hand.id}`),
            messages: next.messages.filter((m) => m.handId !== hand.id && m.channel !== `hand-${hand.id}`),
          };
        }
      }
      next = {
        ...next,
        audit: [
          auditRow(next, ownerOf(state), null, 'card', 'undone', `Undid the decision on ${approval.kind} card #${id} "${approval.title}". It is pending again.`, 'card', String(id)),
          ...before,
        ],
      };
      return commit(next);
    },
    async markApprovalDone(id: number) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval) throw new Error('That approval does not exist.');
      if (approval.status !== 'approved') throw new Error('Only an approved card can be marked as done.');
      if (approval.doneAt) return state;
      const now = Date.now();
      return commit({
        ...state,
        approvals: state.approvals.map((a) => (a.id === id ? { ...a, doneAt: now } : a)),
        log: [
          { id: nextId(state.log), at: now, actor: ownerOf(state), action: 'done', approvalId: id, detail: `Marked ${approval.kind} "${approval.title}" as done by the owner` },
          ...state.log,
        ],
        audit: [auditRow(state, ownerOf(state), null, 'card', 'marked_done', `Marked ${approval.kind} card #${id} "${approval.title}" as done by the owner`, 'card', String(id)), ...(state.audit ?? [])],
      });
    },
    async deleteApproval(id: number) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval) throw new Error('That approval does not exist.');
      return commit({
        ...state,
        approvals: state.approvals.filter((a) => a.id !== id),
        log: [
          { id: nextId(state.log), at: Date.now(), actor: ownerOf(state), action: 'discarded', approvalId: id, detail: `Deleted ${approval.kind} "${approval.title}" from history` },
          ...state.log,
        ],
      });
    },
    async addRule(text: string) {
      const state = require();
      if (!text.trim()) throw new Error('Write the rule first.');
      return commit({
        ...state,
        rules: [...state.rules, { id: nextId(state.rules), text: text.trim(), source: ownerOf(state), createdAt: Date.now() }],
      });
    },
    async editRule(id: number, text: string) {
      const state = require();
      if (!text.trim()) throw new Error('A rule cannot be empty. Delete it instead.');
      return commit({ ...state, rules: state.rules.map((r) => (r.id === id ? { ...r, text: text.trim() } : r)) });
    },
    async deleteRule(id: number) {
      const state = require();
      return commit({ ...state, rules: state.rules.filter((r) => r.id !== id) });
    },
    async createPlaybook(handId: number, name: string, steps: PlaybookStep[]) {
      const state = require();
      if (!name.trim()) throw new Error('Give the playbook a name.');
      const hand = state.hands.find((h) => h.id === handId);
      if (!hand) throw new Error('That hand is not on the team.');
      if (steps.length === 0) throw new Error('Add at least one step to the playbook.');
      const now = Date.now();
      const playbook: Playbook = {
        id: nextId(state.playbooks ?? []),
        handId,
        name: name.trim(),
        steps: steps.map((s, i) => ({ ...s, id: s.id || `step-${i + 1}`, title: s.title.trim(), target: s.target.trim(), value: s.value.trim() })),
        createdAt: now,
        updatedAt: now,
      };
      return commit({
        ...state,
        playbooks: [...(state.playbooks ?? []), playbook],
        audit: [auditRow(state, hand.name, hand.id, 'playbook', 'playbook_saved', `Saved playbook "${playbook.name}" with ${playbook.steps.length} steps`, 'hand', String(hand.id)), ...(state.audit ?? [])],
      });
    },
    async updatePlaybook(id: number, name: string, steps: PlaybookStep[]) {
      const state = require();
      const current = state.playbooks?.find((p) => p.id === id);
      if (!current) throw new Error(`Playbook ${id} does not exist.`);
      if (!name.trim()) throw new Error('Give the playbook a name.');
      if (steps.length === 0) throw new Error('Add at least one step to the playbook.');
      const hand = state.hands.find((h) => h.id === current.handId);
      const clean = steps.map((s, i) => ({ ...s, id: s.id || `step-${i + 1}`, title: s.title.trim(), target: s.target.trim(), value: s.value.trim() }));
      return commit({
        ...state,
        playbooks: state.playbooks!.map((p) => (p.id === id ? { ...p, name: name.trim(), steps: clean, updatedAt: Date.now() } : p)),
        audit: [auditRow(state, hand?.name ?? 'A hand', current.handId, 'playbook', 'playbook_saved', `Updated playbook "${name.trim()}" with ${clean.length} steps`, 'hand', String(current.handId)), ...(state.audit ?? [])],
      });
    },
    async deletePlaybook(id: number) {
      const state = require();
      const current = state.playbooks?.find((p) => p.id === id);
      if (!current) throw new Error(`Playbook ${id} does not exist.`);
      const hand = state.hands.find((h) => h.id === current.handId);
      return commit({
        ...state,
        playbooks: state.playbooks!.filter((p) => p.id !== id),
        jobs: state.jobs.map((j) => (j.schedule?.playbookId === id ? { ...j, schedule: null } : j)),
        audit: [auditRow(state, hand?.name ?? 'A hand', current.handId, 'playbook', 'playbook_deleted', `Deleted playbook "${current.name}"`, 'hand', String(current.handId)), ...(state.audit ?? [])],
      });
    },
    async runPlaybook(playbookId: number, jobId?: number | null) {
      const state = require();
      const playbook = state.playbooks?.find((p) => p.id === playbookId);
      if (!playbook) throw new Error('That playbook does not exist.');
      const hand = state.hands.find((h) => h.id === playbook.handId);
      const vm = loadMachines()[String(playbook.handId)];
      if (vm && !vm.enabled) {
        throw new Error(`The machine for ${hand?.name ?? 'this hand'} is off. Turn it on in Machines to run a playbook.`);
      }
      const job = jobId != null ? state.jobs.find((j) => j.id === jobId) : undefined;
      const now = Date.now();
      const steps: RunStep[] = playbook.steps.map((s, i) => ({ index: i, title: s.title, kind: s.kind, status: 'pending', detail: '', url: '', at: 0, screenshot: '' }));
      const run: PlaybookRun = {
        id: nextId(state.playbookRuns ?? []),
        playbookId,
        handId: playbook.handId,
        jobId: jobId ?? null,
        playbookName: playbook.name,
        status: 'running',
        currentStep: 0,
        totalSteps: steps.length,
        currentUrl: '',
        result: '',
        failedStep: '',
        needsAllowHost: null,
        late: false,
        trigger: 'manual',
        approvalId: null,
        startedAt: now,
        finishedAt: null,
        steps,
      };
      commit({
        ...state,
        playbookRuns: [run, ...(state.playbookRuns ?? [])],
        audit: [auditRow(state, hand?.name ?? 'A hand', playbook.handId, 'playbook', 'run_started', `Started playbook "${playbook.name}"${job ? ` on job "${job.title}"` : ''}`, 'hand', String(playbook.handId)), ...(state.audit ?? [])],
      });
      emitRun(run);
      return await executePreviewRun(playbook, run.id, null);
    },
    async stopRun(runId: number) {
      const state = require();
      const run = state.playbookRuns?.find((r) => r.id === runId);
      if (!run) throw new Error(`Playbook run ${runId} does not exist.`);
      if (run.status === 'running') {
        stopFlags.add(runId);
        return state;
      }
      if (run.status === 'paused') {
        const now = Date.now();
        const stoppedAt = Math.max(0, run.currentStep);
        const stopped: PlaybookRun = {
          ...run,
          status: 'stopped',
          finishedAt: now,
          result: `Stopped at step ${stoppedAt + 1} (${run.steps[stoppedAt]?.title ?? ''}): you pressed Discard.`,
          approvalId: null,
          steps: run.steps.map((s, i) => (i === stoppedAt ? { ...s, status: 'stopped' as const, detail: 'Stopped: you pressed Discard.', at: now } : s)),
        };
        const next = commit({
          ...state,
          approvals: run.approvalId != null ? state.approvals.map((a) => (a.id === run.approvalId ? { ...a, status: 'discarded' as const, decidedAt: now, decidedBy: ownerOf(state), doneAt: null } : a)) : state.approvals,
          playbookRuns: state.playbookRuns!.map((r) => (r.id === runId ? stopped : r)),
          audit: [auditRow(state, ownerOf(state), run.handId, 'playbook', 'run_stopped', `Stopped playbook "${run.playbookName}" at step ${stoppedAt + 1}: you pressed Discard`, 'hand', String(run.handId)), ...(state.audit ?? [])],
        });
        emitRun(stopped);
        return next;
      }
      return state;
    },
    async allowSite(site: string) {
      const state = require();
      const host = normalizeHost(site);
      if (!host) throw new Error('Type a site first, for example example.com.');
      if ((state.allowedSites ?? []).some((s) => s.host === host)) return state;
      const entry: AllowedSite = { host, addedAt: Date.now() };
      return commit({
        ...state,
        allowedSites: [...(state.allowedSites ?? []), entry].sort((a, b) => a.host.localeCompare(b.host)),
        audit: [auditRow(state, ownerOf(state), null, 'playbook', 'site_allowed', `Allowed ${host} for playbook steps`, 'settings', host), ...(state.audit ?? [])],
      });
    },
    async removeAllowedSite(site: string) {
      const state = require();
      const host = normalizeHost(site);
      return commit({
        ...state,
        allowedSites: (state.allowedSites ?? []).filter((s) => s.host !== host),
        audit: [auditRow(state, ownerOf(state), null, 'playbook', 'site_removed', `Removed ${host} from the allowed sites`, 'settings', host), ...(state.audit ?? [])],
      });
    },
    async allowPageSite(handId: number, channel: string, url: string) {
      const state = require();
      const host = normalizeHost(url);
      if (!host) throw new Error('That page address is not valid.');
      const now = Date.now();
      let next = state;
      if (!(state.allowedSites ?? []).some((s) => s.host === host)) {
        next = await commit({
          ...state,
          allowedSites: [...(state.allowedSites ?? []), { host, addedAt: now }].sort((a, b) => a.host.localeCompare(b.host)),
          audit: [auditRow(state, ownerOf(state), handId, 'playbook', 'site_allowed', `Allowed ${host} so a hand can open ${url}`, 'settings', host), ...(state.audit ?? [])],
        });
      }
      const fresh = require();
      const hand = fresh.hands.find((h) => h.id === handId);
      const map = loadMachines();
      const vm = map[String(handId)];
      if (vm && !vm.missing) {
        const shotData = previewScreenshot('Allowed page', url);
        vm.files = [
          ...(vm.files ?? []),
          { name: `screenshots/page-${now}.jpg`, size: shotData.length || 2048, modifiedAt: now, data: shotData },
        ];
        storeMachines(map);
      }
      const rel = vm?.folder ?? virtualFolder(fresh.company.name, hand?.name ?? 'hand');
      const base = machinePath(fresh, rel);
      const message: Message = {
        id: nextId(fresh.messages),
        channel,
        role: 'hand',
        author: hand?.name ?? 'Hand',
        handId,
        content: `Allowed ${host} and opened ${url} on my machine in ${base}. Screenshot saved at screenshots/page-${now}.jpg.`,
        createdAt: now,
        tools: [{ kind: 'page', id: null, label: `opened ${url}` }],
      };
      return commit({
        ...fresh,
        messages: [...fresh.messages, message],
        audit: [auditRow(fresh, hand?.name ?? 'A hand', handId, 'machine', 'page_opened', `Opened ${url} from machine ${rel}`, 'hand', String(handId)), ...(fresh.audit ?? [])],
      });
    },
    async chooseBackupDestination(defaultName: string) {
      const state = require();
      return `${state.company.folder}/${defaultName}`;
    },
    async chooseBackupFile() {
      const backups = loadCompanyBackups();
      const keys = Object.keys(backups);
      if (keys.length > 0) return keys[keys.length - 1];
      return `${require().company.folder}/roster-backup-missing.zip`;
    },
    async saveBackup(destination: string): Promise<BackupResult> {
      const state = require();
      const backups = loadCompanyBackups();
      backups[destination] = { at: Date.now(), state, machines: loadMachines() };
      try {
        localStorage.setItem(COMPANY_BACKUP_KEY, JSON.stringify(backups));
      } catch {
        throw new Error('The backup could not be saved in the browser preview.');
      }
      const name = destination.split(/[\\/]/).pop() || destination;
      return { path: destination, changedDuringCopy: false, message: `Saved ${name}.` };
    },
    async restoreBackup(path: string): Promise<RestoreResult> {
      const backups = loadCompanyBackups();
      const snap = backups[path];
      if (!snap) throw new Error('That file is not a Roster backup, or it is damaged.');
      const current = require();
      const parts = current.company.folder.split(/[\\/]/);
      parts.pop();
      const safetyPath = `${parts.join('/')}/roster-safety-${Date.now()}.zip`;
      backups[safetyPath] = { at: Date.now(), state: current, machines: loadMachines() };
      storeCompanyBackups(backups);
      const restored: CompanyState = {
        ...snap.state,
        settings: { ...snap.state.settings, apiKey: current.settings.apiKey },
      };
      storeMachines(snap.machines ?? {});
      const next = commit(restored);
      const zipName = path.split(/[\\/]/).pop() || path;
      const safetyName = safetyPath.split('/').pop() || safetyPath;
      return {
        state: next,
        safetyBackupPath: safetyPath,
        message: `Restored the company from ${zipName}. The previous company was saved as ${safetyName}.`,
      };
    },
    async startFresh(confirm: string): Promise<StartFreshResult> {
      if (confirm.trim().toLowerCase() !== 'start fresh') throw new Error('Start fresh needs the typed confirmation: type start fresh.');
      const state = require();
      const now = Date.now();
      const backupName = `roster-backup-${now}.zip`;
      const backupPath = `${state.company.folder}/${backupName}`;
      try {
        const raw = localStorage.getItem('roster-browser-preview-backups-v1');
        const backups = raw ? (JSON.parse(raw) as unknown[]) : [];
        backups.push({ path: backupPath, at: now, hands: state.hands.length, jobs: state.jobs.length });
        localStorage.setItem('roster-browser-preview-backups-v1', JSON.stringify(backups));
      } catch {
        /* preview only: backup marker is best effort in the browser */
      }
      storeMachines({});
      const audit = auditRow(state, ownerOf(state), null, 'settings', 'start_fresh', `Started fresh. Cleared hands, chats, jobs, records, machines and runs. Backup saved at ${backupName}.`, 'settings', backupName);
      const cleared: CompanyState = {
        ...state,
        hands: [],
        jobs: [],
        messages: [],
        approvals: [],
        log: [],
        incidents: [],
        notifications: [],
        rules: [],
        channels: [],
        allowedSites: [],
        playbooks: [],
        playbookRuns: [],
        archivedJobs: [],
        sales: { contacts: [], deals: [] },
        support: { tickets: [], refunds: [] },
        finance: { spend: [], invoices: [] },
        ops: { suppliers: [], orders: [], schedules: [], blocker: { line: '', updatedAt: 0, updatedBy: '' } },
        machines: [],
        org: null,
        audit: [audit],
      };
      const next = commit(cleared);
      return { backupPath, state: next };
    },
    async saveJobSchedule(jobId: number, playbookId: number, kind: 'hours' | 'daily', everyHours: number, atTime: string, tzOffsetMin: number) {
      const state = require();
      const job = state.jobs.find((j) => j.id === jobId);
      if (!job) throw new Error(`Job ${jobId} does not exist.`);
      const playbook = state.playbooks?.find((p) => p.id === playbookId);
      if (!playbook) throw new Error('Pick a playbook for this job.');
      if (playbook.handId !== job.ownerId) throw new Error('Pick a playbook that belongs to the hand who owns this job.');
      if (kind === 'hours' && !(everyHours >= 1 && everyHours <= 168)) throw new Error('Run every 1 to 168 hours.');
      const now = Date.now();
      const schedule: JobSchedule = {
        jobId,
        playbookId,
        playbookName: playbook.name,
        kind,
        everyHours: Math.max(1, everyHours),
        atTime: atTime.trim(),
        tzOffsetMin,
        nextRunAt: nextRunAfter(kind, everyHours, atTime.trim(), tzOffsetMin, now),
        lastRunAt: null,
        lastStatus: '',
        lastResult: '',
        lastStep: '',
      };
      const when = kind === 'hours' ? `every ${schedule.everyHours} hours` : `every day at ${schedule.atTime}`;
      return commit({
        ...state,
        jobs: state.jobs.map((j) => (j.id === jobId ? { ...j, schedule } : j)),
        audit: [auditRow(state, ownerOf(state), job.ownerId, 'playbook', 'schedule_saved', `Set a schedule on job #${jobId}: playbook "${playbook.name}" ${when}`, 'job', String(jobId)), ...(state.audit ?? [])],
      });
    },
    async deleteJobSchedule(jobId: number) {
      const state = require();
      return commit({
        ...state,
        jobs: state.jobs.map((j) => (j.id === jobId ? { ...j, schedule: null } : j)),
        audit: [auditRow(state, ownerOf(state), null, 'playbook', 'schedule_removed', `Removed the schedule from job #${jobId}`, 'job', String(jobId)), ...(state.audit ?? [])],
      });
    },
    async tickSchedules() {
      const state = require();
      const now = Date.now();
      const due = state.jobs.filter((j) => j.schedule && j.schedule.nextRunAt <= now);
      if (due.length === 0) return state;
      let next = state;
      for (const job of due) {
        const schedule = job.schedule!;
        const playbook = next.playbooks?.find((p) => p.id === schedule.playbookId);
        if (!playbook) {
          next = { ...next, jobs: next.jobs.map((j) => (j.id === job.id && j.schedule ? { ...j, schedule: { ...j.schedule, nextRunAt: nextRunAfter(schedule.kind, schedule.everyHours, schedule.atTime, schedule.tzOffsetMin, now) } } : j)) };
          continue;
        }
        const actor = ownerOf(state);
        const steps: RunStep[] = playbook.steps.map((s, i) => ({ index: i, title: s.title, kind: s.kind, status: 'pending', detail: '', url: '', at: 0, screenshot: '' }));
        const run: PlaybookRun = {
          id: nextId(next.playbookRuns ?? []), playbookId: playbook.id, handId: playbook.handId, jobId: job.id,
          playbookName: playbook.name, status: 'running', currentStep: 0, totalSteps: steps.length, currentUrl: '',
          result: '', failedStep: '', needsAllowHost: null, late: false, trigger: 'schedule', approvalId: null,
          startedAt: now, finishedAt: null, steps,
        };
        next = {
          ...next,
          playbookRuns: [run, ...(next.playbookRuns ?? [])],
          audit: [auditRow(next, playbook.handId ? next.hands.find((h) => h.id === playbook.handId)?.name ?? 'A hand' : 'A hand', playbook.handId, 'playbook', 'run_started', `Started playbook "${playbook.name}" on job "${job.title}"`, 'hand', String(playbook.handId)), ...(next.audit ?? [])],
        };
        next = await executePreviewRun(playbook, run.id, null);
        const finished = next.playbookRuns!.find((r) => r.id === run.id)!;
        const resultText = finished.result;
        next = {
          ...next,
          jobs: next.jobs.map((j) => (j.id === job.id && j.schedule ? {
            ...j,
            schedule: { ...j.schedule, nextRunAt: nextRunAfter(schedule.kind, schedule.everyHours, schedule.atTime, schedule.tzOffsetMin, now), lastRunAt: now, lastStatus: finished.status, lastResult: resultText, lastStep: finished.failedStep },
            comments: [...j.comments, { id: nextId(next.jobs.flatMap((x) => x.comments)), jobId: j.id, author: 'Schedule', handId: null, content: `Scheduled playbook "${playbook.name}" ran: ${resultText}`, createdAt: now }],
          } : j)),
          audit: [auditRow(next, actor, null, 'playbook', 'schedule_ran', `Schedule on job #${job.id} ran playbook "${playbook.name}": ${resultText}`, 'job', String(job.id)), ...(next.audit ?? [])],
        };
      }
      return commit(next);
    },
    async createMachine(handId: number) {
      const state = require();
      const hand = state.hands.find((h) => h.id === handId);
      if (!hand) throw new Error('That hand is not on the team.');
      const map = ensureWorkshop(state);
      const key = String(handId);
      let action = '';
      let summary = '';
      if (!map[key]) {
        const folder = virtualFolder(state.company.name, hand.name);
        map[key] = { handId, folder, enabled: true, createdAt: Date.now(), missing: false, files: [] };
        action = 'created';
        summary = `Created the machine folder ${folder} for ${hand.name}`;
      } else if (map[key].missing) {
        map[key].missing = false;
        action = 'recreated';
        summary = `Recreated the machine folder ${map[key].folder} for ${hand.name}`;
      } else {
        return state;
      }
      storeMachines(map);
      return commit({
        ...state,
        audit: [auditRow(state, ownerOf(state), handId, 'machine', action, summary, 'hand', String(handId)), ...(state.audit ?? [])],
      });
    },
    async openMachineFolder(handId: number) {
      const state = require();
      const view = buildMachines(state, loadMachines()).find((m) => m.handId === handId);
      if (!view || !view.hasMachine) throw new Error('This hand has no machine yet. Create it first.');
      if (!view.exists) throw new Error(`The machine folder ${view.folderName} is missing. Recreate it first.`);
      return view.path;
    },
    async openHandFile(handId: number, path: string) {
      const state = require();
      const map = loadMachines();
      const view = buildMachines(state, map).find((m) => m.handId === handId);
      if (!view || !view.hasMachine) throw new Error('This hand has no machine yet. Create it first.');
      if (!view.exists) throw new Error(`The hand folder ${view.folderName} is missing. Recreate it first.`);
      const root = view.path;
      if (!path.startsWith(`${root}/`)) {
        throw new Error(`Path refused: ${path} is outside the hand folder ${view.folderName}.`);
      }
      const rel = path.slice(root.length + 1);
      const file = (map[String(handId)]?.files ?? []).find((f) => f.name === rel);
      if (!file) throw new Error(`The file ${rel} is missing from the hand folder ${view.folderName}.`);
      return path;
    },
    async inspectMachine(handId: number): Promise<MachineInspect> {
      const state = require();
      const hand = state.hands.find((h) => h.id === handId);
      if (!hand) throw new Error('That hand is not on the team.');
      const map = loadMachines();
      const machines = buildMachines(state, map);
      const machine = machines.find((m) => m.handId === handId);
      if (!machine) throw new Error('That hand is not on the team.');
      const vm = map[String(handId)];
      const files = vm && !vm.missing
        ? (vm.files ?? []).map((f) => ({ name: f.name, size: f.size, modifiedAt: f.modifiedAt })).sort((a, b) => a.name.localeCompare(b.name))
        : [];
      const runs = (state.playbookRuns ?? []).filter((r) => r.handId === handId).sort((a, b) => b.id - a.id).slice(0, 10);
      return { machine, files, runs };
    },
    async resetMachine(handId: number) {
      const state = require();
      const hand = state.hands.find((h) => h.id === handId);
      if (!hand) throw new Error('That hand is not on the team.');
      const map = loadMachines();
      const vm = map[String(handId)];
      const label = vm?.folder ?? virtualFolder(state.company.name, hand.name);
      if (vm) {
        vm.files = [];
        vm.missing = false;
        if (!vm.folder) vm.folder = label;
        storeMachines(map);
      }
      return commit({
        ...state,
        playbookRuns: (state.playbookRuns ?? []).filter((r) => r.handId !== handId),
        approvals: (state.approvals ?? []).map((a) =>
          a.kind === 'playbook' && a.handId === handId && a.status === 'pending'
            ? { ...a, status: 'discarded' as const, decidedAt: Date.now(), decidedBy: ownerOf(state), doneAt: null }
            : a,
        ),
        audit: [
          auditRow(state, ownerOf(state), handId, 'machine', 'reset', `Reset the machine ${label}: cleared its folder and run history for ${hand.name}`, 'hand', String(handId)),
          ...(state.audit ?? []),
        ],
      });
    },
    async setMachineEnabled(handId: number, enabled: boolean) {
      const state = require();
      const hand = state.hands.find((h) => h.id === handId);
      if (!hand) throw new Error('That hand is not on the team.');
      const map = ensureWorkshop(state);
      const key = String(handId);
      if (!map[key]) {
        map[key] = { handId, folder: virtualFolder(state.company.name, hand.name), enabled, createdAt: Date.now(), missing: false, files: [] };
      } else {
        map[key].enabled = enabled;
      }
      storeMachines(map);
      const now = Date.now();
      const stoppedRuns = enabled
        ? state.playbookRuns ?? []
        : (state.playbookRuns ?? []).map((run) => {
            if (run.handId !== handId || (run.status !== 'running' && run.status !== 'paused')) return run;
            const at = Math.max(0, run.currentStep);
            return {
              ...run,
              status: 'stopped' as const,
              approvalId: null,
              finishedAt: now,
              result: 'Stopped: the machine was turned off.',
              steps: run.steps.map((s, i) => (i === at ? { ...s, status: 'stopped' as const, detail: `Stopped: the machine for ${hand.name} was turned off.`, at: now } : s)),
            };
          });
      const approvals = enabled
        ? state.approvals
        : (state.approvals ?? []).map((a) =>
            a.kind === 'playbook' && a.handId === handId && a.status === 'pending'
              ? { ...a, status: 'discarded' as const, decidedAt: now, decidedBy: ownerOf(state), doneAt: null }
              : a,
          );
      return commit({
        ...state,
        playbookRuns: stoppedRuns,
        approvals,
        audit: [
          auditRow(state, ownerOf(state), handId, 'machine', enabled ? 'switched_on' : 'switched_off', `Turned ${enabled ? 'on' : 'off'} the machine ${map[key].folder} for ${hand.name}`, 'hand', String(handId)),
          ...(state.audit ?? []),
        ],
      });
    },
    async readScreenshot(handId: number, path: string) {
      const map = loadMachines();
      const file = (map[String(handId)]?.files ?? []).find((f) => f.name === path);
      if (!file || !file.data) throw new Error('That screenshot is no longer in the machine folder.');
      return file.data;
    },
    async saveSettings(input: SettingsInput) {
      const state = require();
      if (!input.baseUrl.trim().startsWith('http')) throw new Error('The base URL must start with http:// or https://.');
      if (!input.model.trim()) throw new Error('Enter a model name.');
      if (!(input.spendCapUsd > 0) || !Number.isFinite(input.spendCapUsd)) throw new Error('The spend cap must be more than $0.');
      if (!(input.priceInPerMtok >= 0) || !Number.isFinite(input.priceInPerMtok)) throw new Error('The input price cannot be negative.');
      if (!(input.priceOutPerMtok >= 0) || !Number.isFinite(input.priceOutPerMtok)) throw new Error('The output price cannot be negative.');
      return commit({ ...state, company: { ...state.company, ownerName: (input.ownerName ?? state.company.ownerName ?? '').trim() }, settings: { ...state.settings, ...input, baseUrl: input.baseUrl.trim().replace(/\/+$/, ''), apiKey: input.apiKey.trim() } });
    },
    async testProvider(): Promise<TestResult> {
      return {
        ok: false,
        message: 'The key test needs the desktop app. It runs from Rust on your computer.',
        reply: '',
        model: '',
        latencyMs: 0,
      };
    },
    async checkUpdate(): Promise<UpdateInfo> {
      const current = '0.1.8';
      try {
        const res = await fetch(RELEASES_API, { headers: { Accept: 'application/vnd.github+json' } });
        if (res.status === 404) {
          return { status: 'none', currentVersion: current, latestVersion: null, url: RELEASES_PAGE, message: `Update check: no release published yet. You are on v${current}.` };
        }
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const body = (await res.json()) as {
          tag_name?: string;
          html_url?: string;
          body?: string;
          assets?: Array<{ name?: string; browser_download_url?: string }>;
        };
        const tag = (body.tag_name ?? '').trim();
        const latest = tag.replace(/^[vV]/, '');
        let setupUrl: string | null = null;
        let setupName: string | null = null;
        let portableUrl: string | null = null;
        for (const asset of body.assets ?? []) {
          const name = (asset.name ?? '').toLowerCase();
          const url = asset.browser_download_url ?? '';
          if (!url) continue;
          if (name.includes('portable') && name.endsWith('.exe')) portableUrl = portableUrl ?? url;
          else if (name.endsWith('.exe') && (name.includes('setup') || name.includes('installer'))) {
            if (!setupUrl || name.includes('x64')) {
              setupUrl = url;
              setupName = asset.name ?? null;
            }
          }
        }
        const notes = (body.body ?? '').trim() || null;
        const shaFor = (text: string, assetName: string): string | null => {
          const needle = assetName.toLowerCase();
          for (const line of text.split('\n')) {
            if (!line.toLowerCase().includes(needle)) continue;
            const found = line.toLowerCase().match(/[0-9a-f]{64}/);
            if (found) return found[0];
          }
          return null;
        };
        const setupSha256 = setupName && notes ? shaFor(notes, setupName) : null;
        if (!tag) {
          return { status: 'none', currentVersion: current, latestVersion: null, url: body.html_url ?? RELEASES_PAGE, notes, portable: false, message: `Update check: no version tag found. You are on v${current}.` };
        }
        if (isNewer(latest, current)) {
          const message = !setupUrl
            ? `Update available: v${latest} (you are on v${current}). The release has no Windows setup file; download from the release page.`
            : !setupSha256
              ? `Update available: v${latest} (you are on v${current}). The release lists no SHA-256 for its setup file; download from the release page.`
              : `Update available: v${latest} (you are on v${current}).`;
          return {
            status: 'available',
            currentVersion: current,
            latestVersion: latest,
            url: body.html_url ?? RELEASES_PAGE,
            notes,
            setupUrl,
            setupName,
            setupSha256,
            portableUrl,
            portable: false,
            message,
          };
        }
        return { status: 'current', currentVersion: current, latestVersion: latest, url: body.html_url ?? RELEASES_PAGE, notes, portable: false, message: `Update check: v${current} is the latest version.` };
      } catch {
        return { status: 'error', currentVersion: current, latestVersion: null, url: RELEASES_PAGE, message: `Update check: offline. You are on v${current}.` };
      }
    },
    async downloadUpdate(_url: string, _sha256: string) {
      throw new Error('Update install needs the desktop app on Windows.');
    },
    async installUpdate(_setupPath: string) {
      throw new Error('Update install needs the desktop app on Windows.');
    },
    async restartApp() {
      throw new Error('Restart needs the desktop app on Windows.');
    },
    async openExternal(url: string) {
      window.open(url, '_blank', 'noopener,noreferrer');
    },
    async openDataFolder() {
      const state = require();
      return state.company.folder;
    },
    async sendMessage(requestId: string, channel: string, text: string, recipients?: number[]) {
      const state = require();
      if (!text.trim()) return;
      const previous = activeRoom.get(channel);
      if (previous && previous !== requestId) cancelled.add(previous);
      activeRoom.set(channel, requestId);
      cancelled.delete(requestId);
      tokens.set(requestId, false);
      const cleanText = text.trim();
      const lower = cleanText.toLowerCase();
      const message: Message = {
        id: nextId(state.messages),
        channel,
        role: 'user',
        author: ownerOf(state),
        handId: null,
        content: cleanText,
        createdAt: Date.now(),
      };
      commit({ ...state, messages: [...state.messages, message] });
      emit({ type: 'message', requestId, message });

      const hands = state.hands;
      let picked: Hand[] = [];
      const direct = channel.startsWith('hand-') ? hands.find((h) => channel === `hand-${h.id}`) : undefined;
      if (channel.startsWith('dm-')) {
        picked = [];
      } else if (direct) {
        picked = [direct];
      } else if (recipients && recipients.length > 0) {
        picked = recipients.map((id) => hands.find((h) => h.id === id)).filter(Boolean) as Hand[];
      } else {
        const tokensInText = cleanText.split(/\s+/).filter((t) => t.startsWith('@'));
        for (const raw of tokensInText) {
          const token = raw.toLowerCase().replace(/^@/, '').replace(/[^a-z0-9-]/g, '');
          const found = hands.find((h) => {
            const first = h.name.split(/\s+/)[0].toLowerCase();
            const full = h.name.toLowerCase().replace(/\s+/g, '');
            const pos = h.position.toLowerCase();
            const title = h.title.toLowerCase().replace(/\s+/g, '-');
            return [first, full, pos, title].includes(token);
          });
          if (found && !picked.some((p) => p.id === found.id)) picked.push(found);
        }
        const topicPositions = previewTopicPositions(cleanText);
        const chief = hands.find((h) => h.position === 'chief-of-staff');
        if (picked.length === 0) {
          // A plain message goes to the whole room: the topic desk leads, the
          // rest get a turn, and the Chief of Staff wraps up last.
          const ordered: Hand[] = [];
          const lead = topicPositions.map((pos) => hands.find((h) => h.position === pos)).find(Boolean);
          if (lead) ordered.push(lead);
          for (const h of hands) {
            if (h.position !== 'chief-of-staff' && !ordered.some((x) => x.id === h.id)) ordered.push(h);
          }
          if (chief && !ordered.some((x) => x.id === chief.id)) ordered.push(chief);
          picked = ordered.slice(0, 8);
        }
      }
      if (picked.length === 0) {
        emit({
          type: 'error',
          requestId,
          message: channel.startsWith('dm-')
            ? 'This direct chat is between two hands. The owner can read it but not post in it.'
            : hands.length === 0
              ? 'No hands yet. Hire your first hand, then ask again.'
              : 'That channel has no hand behind it anymore.',
        });
        emit({ type: 'done', requestId });
        tokens.delete(requestId);
        activeRoom.delete(channel);
        return;
      }

      const isGroup = picked.length > 1;
      const banter = previewBanter(cleanText);
      const failTrigger = previewHas(cleanText, ['fail', 'crash', 'offline', 'broken']);
      const slowTrigger = previewHas(cleanText, ['slow', 'busy']);
      const failHandId = failTrigger
        ? (isGroup ? ([...picked].reverse().find((h) => h.position !== 'chief-of-staff') ?? picked[picked.length - 1]) : picked[0]).id
        : null;
      const slowHandId = !failTrigger && isGroup
        ? ([...picked].reverse().find((h) => h.position !== 'chief-of-staff' && h.id !== failHandId) ?? picked[0]).id
        : null;
      const delays = picked.map((hand, index) => {
        if (hand.id === failHandId) return 1400;
        if (hand.id === slowHandId) return 4600;
        if (!isGroup) return slowTrigger ? 4600 : 650;
        return 650 + index * 420;
      });
      if (isGroup) {
        const chiefIndex = picked.findIndex((h) => h.position === 'chief-of-staff');
        if (chiefIndex === picked.length - 1) {
          const maxOther = Math.max(0, ...delays.filter((_, i) => i !== chiefIndex));
          delays[chiefIndex] = maxOther + 450;
        }
      }
      for (const hand of picked) {
        emit({ type: 'turnStart', requestId, handId: hand.id, handName: hand.name });
      }
      const wait = async (ms: number) => {
        const end = Date.now() + ms;
        while (Date.now() < end) {
          if (cancelled.has(requestId) || tokens.get(requestId)) return false;
          await new Promise<void>((resolve) => window.setTimeout(resolve, Math.min(100, Math.max(1, end - Date.now()))));
        }
        return !(cancelled.has(requestId) || tokens.get(requestId));
      };
      const tasks = picked.map(async (hand, index) => {
        const isWrap = isGroup && hand.position === 'chief-of-staff' && index === picked.length - 1;
        const delay = delays[index];
        const fails = hand.id === failHandId;
        const slow = hand.id === slowHandId || (!isGroup && slowTrigger && hand.id !== failHandId);
        if (slow && delay > 1500) {
          if (!(await wait(1150))) return;
          emit({ type: 'stillThinking', requestId, handId: hand.id, handName: hand.name });
          if (!(await wait(delay - 1150))) return;
        } else {
          if (!(await wait(delay))) return;
        }
        if (cancelled.has(requestId) || tokens.get(requestId)) return;
        const fresh = require();
        let line: string;
        let tools: Message['tools'] = [];
        let jobsPatch: Job[] | null = null;
        const siteBuild = picked.length === 1 && (previewHas(cleanText, ['website', 'web site']) || (previewHas(cleanText, ['one page', 'small site', 'landing page']) && previewHas(cleanText, ['build', 'make', 'create', 'save'])));
        const domainMatch = cleanText.match(/\b((?:[a-z0-9-]+\.)+(?:com|org|net|io|dev|app|co|ai|example|test|site|xyz))\b/i);
        const wantsOpen = previewHas(cleanText, ['open', 'visit', 'go to', 'check out']) && domainMatch;
        if (fails) {
          line = previewFailureLine(hand);
        } else if (siteBuild) {
          const view = (fresh.machines ?? []).find((m) => m.handId === hand.id);
          const rel = normalizeFolder(view?.folderName ?? virtualFolder(fresh.company.name, hand.name), hand.name);
          const base = machinePath(fresh, rel);
          const now = Date.now();
          const map = loadMachines();
          const key = String(hand.id);
          const vm = map[key] ?? { handId: hand.id, folder: rel, enabled: true, createdAt: now, missing: false, files: [] };
          vm.folder = rel;
          const files: Array<[string, string]> = [
            ['index.html', '<!doctype html><html><head><link rel="stylesheet" href="styles.css"><title>Pine Cafe</title></head><body><h1>Pine Cafe</h1><p>Fresh coffee on Oak Street.</p><img src="picture.svg" alt="A cup of coffee"></body></html>'],
            ['styles.css', 'body { margin: 0; background: #12161c; color: #f4f1ea; font-family: sans-serif; }'],
            ['picture.svg', '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180"><rect width="320" height="180" fill="#c98b4a"/></svg>'],
            [`screenshots/page-${now}.jpg`, previewScreenshot('Pine Cafe', 'index.html')],
          ];
          const kept = (vm.files ?? []).filter((f) => !files.some(([name]) => name === f.name));
          vm.files = [...kept, ...files.map(([name, data]) => ({ name, size: data.length, modifiedAt: now, data }))];
          map[key] = vm;
          storeMachines(map);
          const newFiles = files.map(([name, data], i) => ({
            id: now + i,
            jobId: 0,
            handId: hand.id,
            handName: hand.name,
            name,
            size: data.length,
            fullPath: `${base}/${name}`,
            action: name.startsWith('screenshots/') ? 'screenshot' : 'wrote',
            createdAt: now + i,
          }));
          const activeJob = fresh.jobs.find((j) => j.ownerId === hand.id && !j.archived && ['doing', 'waiting', 'open'].includes(j.status));
          if (activeJob) {
            jobsPatch = fresh.jobs.map((j) => j.id === activeJob.id
              ? { ...j, files: [...(j.files ?? []).filter((f) => !newFiles.some((n) => n.name === f.name)), ...newFiles.map((f) => ({ ...f, jobId: activeJob.id }))] }
              : j);
          }
          tools = [
            ...files.slice(0, 3).map(([name, data]) => ({ kind: 'file', id: null, label: `wrote ${name}`, path: `${base}/${name}`, size: data.length })),
            { kind: 'page', id: null, label: 'opened index.html' },
            ...newFiles.filter((f) => f.action === 'screenshot').map((f) => ({ kind: 'file', id: null, label: `saved screenshot ${f.name}`, path: f.fullPath, size: f.size })),
          ];
          line = `Done. I built the one-page site on my machine in ${base} with index.html, styles.css and picture.svg, opened it, read it and saved a screenshot at screenshots/page-${now}.jpg.`;
        } else if (wantsOpen && domainMatch) {
          const host = domainMatch[1].toLowerCase();
          const urlMatch = cleanText.match(/https?:\/\/[^\s]+/i);
          const pageUrl = urlMatch ? urlMatch[0] : `https://${host}/`;
          if (!(fresh.allowedSites ?? []).some((s) => s.host === host)) {
            emit({ type: 'siteRequest', requestId, handId: hand.id, handName: hand.name, host, url: pageUrl, channel });
            tools = [{ kind: 'note', id: null, label: `asked the owner to allow ${host}` }];
            line = `I need your okay to open ${host}. Press Allow and I'll open it on my machine and show you the page.`;
          } else {
            const view = (fresh.machines ?? []).find((m) => m.handId === hand.id);
            const rel = normalizeFolder(view?.folderName ?? virtualFolder(fresh.company.name, hand.name), hand.name);
            const base = machinePath(fresh, rel);
            const now = Date.now();
            const map = loadMachines();
            const key = String(hand.id);
            const shotName = `screenshots/page-${now}.jpg`;
            const shotData = previewScreenshot('Page opened', pageUrl);
            if (map[key]) {
              map[key].folder = rel;
              map[key].files = [
                ...(map[key].files ?? []),
                { name: shotName, size: shotData.length || 2048, modifiedAt: now, data: shotData },
              ];
              storeMachines(map);
              const activeJob = fresh.jobs.find((j) => j.ownerId === hand.id && !j.archived && ['doing', 'waiting', 'open'].includes(j.status));
              if (activeJob) {
                const shotFile = {
                  id: now,
                  jobId: activeJob.id,
                  handId: hand.id,
                  handName: hand.name,
                  name: shotName,
                  size: shotData.length || 2048,
                  fullPath: `${base}/${shotName}`,
                  action: 'screenshot',
                  createdAt: now,
                };
                jobsPatch = fresh.jobs.map((j) => j.id === activeJob.id
                  ? { ...j, files: [...(j.files ?? []).filter((f) => f.name !== shotName), shotFile] }
                  : j);
              }
            }
            tools = [
              { kind: 'page', id: null, label: `opened ${pageUrl}` },
              { kind: 'file', id: null, label: `saved screenshot ${shotName}`, path: `${base}/${shotName}`, size: shotData.length || 2048 },
            ];
            line = `Opened ${pageUrl} in the browser on my machine in ${base} and saved a screenshot at ${shotName}.`;
          }
        } else {
          const topicHand = hands.find((h) => previewTopicPositions(cleanText).includes(h.position) && h.id !== hand.id && h.position !== 'chief-of-staff');
          const leads = picked.find((h) => h.position !== 'chief-of-staff' && h.id !== hand.id);
          line = previewHandLine(hand, fresh, cleanText, {
            group: isGroup,
            wrap: isWrap,
            banter,
            lead: `@${(topicHand ?? leads)?.name ?? hand.name}`,
          });
        }
        const next: Message = {
          id: nextId(fresh.messages),
          channel,
          role: 'hand',
          author: hand.name,
          handId: hand.id,
          content: line,
          createdAt: Date.now(),
          tools,
        };
        commit({ ...fresh, jobs: jobsPatch ?? fresh.jobs, messages: [...fresh.messages, next] });
        if (!fails) emit({ type: 'delta', requestId, handId: hand.id, text: line });
        emit({ type: 'message', requestId, message: next });
        emit({ type: 'turnEnd', requestId, handId: hand.id });
        emit({ type: 'refresh' });
      });
      await Promise.all(tasks);
      if (tokens.get(requestId) && !cancelled.has(requestId)) {
        emit({ type: 'stopped', requestId });
      } else {
        emit({ type: 'refresh' });
      }
      emit({ type: 'done', requestId });
      tokens.delete(requestId);
      cancelled.delete(requestId);
      if (activeRoom.get(channel) === requestId) activeRoom.delete(channel);
    },
    async stopChat(requestId: string) {
      tokens.set(requestId, true);
    },
    onChatEvent(handler) {
      handlers.add(handler);
      return () => handlers.delete(handler);
    },
    onPlaybookEvent(handler) {
      runListeners.add(handler);
      return () => runListeners.delete(handler);
    },
  };
  return api;
}
