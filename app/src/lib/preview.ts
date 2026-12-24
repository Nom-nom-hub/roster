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
  Approval,
  Bootstrap,
  ChatEvent,
  CompanyState,
  Hand,
  Job,
  JobStatus,
  Message,
  NewCompany,
  PositionView,
  Settings,
  SettingsInput,
  TestResult,
  Tone,
  UpdateInfo,
} from '../types';
import type { RosterApi } from './api';

const STORE_KEY = 'roster-browser-preview-v1';

const ALL_TOOLS = ['add_job', 'move_job', 'request_approval', 'propose_rule', 'report_incident', 'list_board', 'open_candidate', 'ask_candidate', 'propose_hire', 'endorse_hire'];

const POSITIONS: PositionView[] = [
  {
    id: 'chief-of-staff', title: 'Chief of Staff', dept: 'Leadership', tone: 'purple', variant: 0,
    duties: ['Run the morning brief and keep Teck on the two things that matter.', 'Keep the job board moving and hand work to the right hand.', 'Turn what the team agrees on into jobs with one owner.', 'Hear hire proposals in # general and endorse or turn them down before a hire card goes to Teck.'],
    tools: ALL_TOOLS,
    signoff: ["Any message that leaves the company needs Teck's approval.", 'Never change a rule without saying why in # general.'],
  },
  {
    id: 'sales', title: 'Sales', dept: 'Revenue', tone: 'orange', variant: 2,
    duties: ['Draft quotes and follow-ups for open deals.', 'Track every deal as a job on the board.', 'Flag deals that go quiet for more than a week.'],
    tools: ALL_TOOLS,
    signoff: ["Every quote and outbound email needs Teck's sign-off.", 'No discount above 10% without Teck.'],
  },
  {
    id: 'finance', title: 'Finance', dept: 'Money', tone: 'green', variant: 1,
    duties: ['Watch spend against the cap and the invoices that are due.', 'Draft reminders and payment requests.', 'Flag anything that does not add up instead of guessing.'],
    tools: ALL_TOOLS,
    signoff: ["No payment, refund or invoice reminder leaves without Teck's sign-off.", 'Never invent a number, a balance or a tax figure.'],
  },
  {
    id: 'support', title: 'Support', dept: 'Customers', tone: 'blue', variant: 3,
    duties: ['Sort incoming customer messages and draft replies.', 'Track every open customer issue on the board.', 'Escalate angry customers and refunds above $250.'],
    tools: ALL_TOOLS,
    signoff: ["Every customer reply needs Teck's approval before it is sent.", 'Refunds above $250 always go to Teck.'],
  },
  {
    id: 'ops', title: 'Ops', dept: 'Operations', tone: 'brown', variant: 0,
    duties: ['Keep suppliers, orders and schedules on track.', 'Write down the steps for work that repeats.', 'Flag blockers early in # general.'],
    tools: ALL_TOOLS,
    signoff: ["No order, supplier message or payment leaves without Teck's sign-off."],
  },
  {
    id: 'marketing', title: 'Marketing', dept: 'Growth', tone: 'pink', variant: 1,
    duties: ['Draft posts, emails and campaign copy.', 'Plan launches as jobs with dates.', 'Report what worked and what did not.'],
    tools: ALL_TOOLS,
    signoff: ['Every post, ad or newsletter needs Teck’s approval before it goes out.', 'Never claim a result the company cannot show.'],
  },
];

const STARTER_RULES = [
  "Nothing leaves Roster without Teck's approval: no email, customer message, payment or post.",
  'Every job on the board has exactly one owner.',
  'Stay inside your tools. If a tool is not on your record, do not use it.',
  'Say when you break a rule. Report it to the incident log.',
  'Ask when you are unsure. Never guess a number, a price or a client detail.',
];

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
    return parsed.state ?? null;
  } catch {
    return null;
  }
}

function save(state: CompanyState) {
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify({ state }));
  } catch {
    /* storage is full or blocked: the preview still works for this session */
  }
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

export function createPreviewApi(): RosterApi {
  const handlers = new Set<(event: ChatEvent) => void>();
  const tokens = new Map<string, boolean>();
  const emit = (event: ChatEvent) => handlers.forEach((handler) => handler(event));

  const require = (): CompanyState => {
    const state = load();
    if (!state) throw new Error('No company is open yet.');
    return state;
  };
  const commit = (state: CompanyState): CompanyState => {
    save(state);
    return state;
  };

  const api: RosterApi = {
    inTauri: false,
    async bootstrap(): Promise<Bootstrap> {
      return {
        version: '0.0.3',
        state: load(),
        positions: POSITIONS,
        defaultDir: `~/Documents/Roster/${slugify('')}`,
        pointerError: null,
      };
    },
    async defaultCompanyDir(name: string) {
      return `~/Documents/Roster/${slugify(name)}`;
    },
    async createCompany(input: NewCompany) {
      const now = Date.now();
      const state: CompanyState = {
        company: {
          name: input.name.trim(),
          does: input.does.trim(),
          offPlate: input.offPlate.trim(),
          folder: input.folder.trim() || `~/Documents/Roster/${slugify(input.name)}`,
          createdAt: now,
        },
        hands: [],
        messages: [],
        jobs: [],
        approvals: [],
        log: [],
        rules: STARTER_RULES.map((text, index) => ({ id: index + 1, text, source: 'Starter', createdAt: now })),
        incidents: [],
        settings: defaultSettings(),
      };
      return commit(state);
    },
    async loadState() {
      return require();
    },
    async hireHand(name: string, position: string, model: string) {
      const state = require();
      const trimmed = name.trim();
      if (!trimmed) throw new Error('Give the hand a name.');
      const def = POSITIONS.find((p) => p.id === position);
      if (!def) throw new Error(`Unknown position: ${position}`);
      const hand: Hand = {
        id: nextId(state.hands),
        name: trimmed,
        position: def.id,
        title: def.title,
        tone: def.tone as Tone,
        variant: (def.variant + (nameHash(trimmed) % 2)) % 4,
        duties: def.duties,
        tools: def.tools,
        signoff: def.signoff,
        model: model.trim(),
        hiredAt: Date.now(),
      };
      return commit({ ...state, hands: [...state.hands, hand] });
    },
    async addJob(title: string, detail: string, ownerId: number) {
      const state = require();
      if (!title.trim()) throw new Error('Give the job a title.');
      const owner = state.hands.find((h) => h.id === ownerId);
      if (!owner) throw new Error('A job needs one owner. Pick a hand first.');
      const now = Date.now();
      const job: Job = {
        id: nextId(state.jobs),
        title: title.trim(),
        detail: detail.trim(),
        status: 'open',
        ownerId: owner.id,
        ownerName: owner.name,
        ownerTone: owner.tone,
        ownerVariant: owner.variant,
        createdAt: now,
        updatedAt: now,
      };
      return commit({ ...state, jobs: [...state.jobs, job] });
    },
    async moveJob(jobId: number, status: JobStatus) {
      const state = require();
      return commit({
        ...state,
        jobs: state.jobs.map((job) => (job.id === jobId ? { ...job, status, updatedAt: Date.now() } : job)),
      });
    },
    async approveApproval(id: number) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval) throw new Error('That approval does not exist.');
      if (approval.status !== 'pending') throw new Error(`This approval is already ${approval.status}.`);
      const now = Date.now();
      const updated: Approval = { ...approval, status: 'approved', decidedAt: now, decidedBy: 'Teck' };
      let next: CompanyState = {
        ...state,
        approvals: state.approvals.map((a) => (a.id === id ? updated : a)),
        log: [
          { id: nextId(state.log), at: now, actor: 'Teck', action: 'approved', approvalId: id, detail: `Approved ${approval.kind} "${approval.title}"${approval.recipient ? ` to ${approval.recipient}` : ''} for ${approval.handName}` },
          ...state.log,
        ],
      };
      // Approving a hire card creates the hand for real, straight away.
      if (approval.kind === 'hire' && approval.hire) {
        const draft = approval.hire;
        const def = POSITIONS.find((p) => p.id === draft.position);
        if (def) {
          const hand: Hand = {
            id: nextId(state.hands),
            name: draft.name,
            position: def.id,
            title: def.title,
            tone: def.tone as Tone,
            variant: (def.variant + (nameHash(draft.name) % 2)) % 4,
            duties: def.duties,
            tools: def.tools,
            signoff: def.signoff,
            model: '',
            hiredAt: now,
          };
          const welcome: Message = {
            id: nextId(state.messages),
            channel: 'general',
            role: 'hand',
            author: hand.name,
            handId: hand.id,
            content: `Hi Teck, I'm ${hand.name} — your new ${hand.title}. ${hand.duties[0] ?? ''} Approved by Teck.`,
            createdAt: now,
          };
          next = { ...next, hands: [...state.hands, hand], messages: [...state.messages, welcome] };
        }
      }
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
        approvals: state.approvals.map((a) => (a.id === id ? { ...a, title, content, hire: draft } : a)),
        log: [
          { id: nextId(state.log), at: now, actor: 'Teck', action: 'edited', approvalId: id, detail: `Edited hire card to ${draft.name} as ${draft.title}` },
          ...state.log,
        ],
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
        approvals: state.approvals.map((a) => (a.id === id ? { ...a, content: content.trim() } : a)),
        log: [
          { id: nextId(state.log), at: now, actor: 'Teck', action: 'edited', approvalId: id, detail: `Edited ${approval.kind} "${approval.title}" for ${approval.handName}` },
          ...state.log,
        ],
      });
    },
    async discardApproval(id: number) {
      const state = require();
      const approval = state.approvals.find((a) => a.id === id);
      if (!approval) throw new Error('That approval does not exist.');
      if (approval.status !== 'pending') throw new Error(`This approval is already ${approval.status}.`);
      const now = Date.now();
      return commit({
        ...state,
        approvals: state.approvals.map((a) => (a.id === id ? { ...a, status: 'discarded', decidedAt: now, decidedBy: 'Teck' } : a)),
        log: [
          { id: nextId(state.log), at: now, actor: 'Teck', action: 'discarded', approvalId: id, detail: `Discarded ${approval.kind} "${approval.title}" from ${approval.handName}` },
          ...state.log,
        ],
      });
    },
    async addRule(text: string) {
      const state = require();
      if (!text.trim()) throw new Error('Write the rule first.');
      return commit({
        ...state,
        rules: [...state.rules, { id: nextId(state.rules), text: text.trim(), source: 'Teck', createdAt: Date.now() }],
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
    async saveSettings(input: SettingsInput) {
      const state = require();
      if (!input.baseUrl.trim().startsWith('http')) throw new Error('The base URL must start with http:// or https://.');
      if (!input.model.trim()) throw new Error('Enter a model name.');
      if (!(input.spendCapUsd > 0)) throw new Error('The spend cap must be more than $0.');
      return commit({ ...state, settings: { ...state.settings, ...input, baseUrl: input.baseUrl.trim().replace(/\/+$/, ''), apiKey: input.apiKey.trim() } });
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
      return {
        status: 'error',
        currentVersion: '0.0.3',
        latestVersion: null,
        url: null,
        message: 'Update check runs in the desktop app.',
      };
    },
    async sendMessage(requestId: string, channel: string, text: string) {
      const state = require();
      if (!text.trim()) return;
      tokens.set(requestId, false);
      const message: Message = {
        id: nextId(state.messages),
        channel,
        role: 'user',
        author: 'Teck',
        handId: null,
        content: text.trim(),
        createdAt: Date.now(),
      };
      commit({ ...state, messages: [...state.messages, message] });
      emit({ type: 'message', requestId, message });
      window.setTimeout(() => {
        if (tokens.get(requestId)) {
          emit({ type: 'stopped', requestId });
          emit({ type: 'done', requestId });
          tokens.delete(requestId);
          return;
        }
        emit({
          type: 'error',
          requestId,
          message: 'Model calls need the desktop app. This browser preview keeps your data locally and does not call a model.',
        });
        emit({ type: 'done', requestId });
        tokens.delete(requestId);
      }, 250);
    },
    async stopChat(requestId: string) {
      tokens.set(requestId, true);
    },
    onChatEvent(handler) {
      handlers.add(handler);
      return () => handlers.delete(handler);
    },
  };
  return api;
}
