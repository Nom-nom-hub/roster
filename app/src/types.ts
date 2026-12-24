export type Tone = 'brown' | 'orange' | 'red' | 'green' | 'blue' | 'purple' | 'pink';
export type FaceState = 'idle' | 'working' | 'thinking' | 'happy' | 'tired';
export type JobStatus = 'backlog' | 'open' | 'doing' | 'done';
export type ApprovalKind = 'email' | 'message' | 'payment' | 'post' | 'other' | 'hire';

export interface Company {
  name: string;
  does: string;
  offPlate: string;
  folder: string;
  createdAt: number;
  ownerName: string;
}

export interface CustomRoleInput {
  title: string;
  dept: string;
  duties: string[];
  tone: Tone;
  tools: string[];
}

export interface Hand {
  id: number;
  name: string;
  position: string;
  title: string;
  dept: string;
  tone: Tone;
  variant: number;
  duties: string[];
  tools: string[];
  signoff: string[];
  model: string;
  hiredAt: number;
}

export interface PositionView {
  id: string;
  title: string;
  dept: string;
  tone: Tone;
  variant: number;
  duties: string[];
  tools: string[];
  signoff: string[];
}

export interface ToolChip {
  kind: 'job' | 'approval' | 'note' | string;
  id: number | null;
  label: string;
}

export interface Message {
  id: number;
  channel: string;
  role: 'user' | 'hand';
  author: string;
  handId: number | null;
  content: string;
  createdAt: number;
  tools?: ToolChip[];
}

export interface JobComment {
  id: number;
  jobId: number;
  author: string;
  handId: number | null;
  content: string;
  createdAt: number;
}

export interface Job {
  id: number;
  title: string;
  detail: string;
  status: JobStatus;
  ownerId: number;
  ownerName: string;
  ownerTitle: string;
  ownerTone: Tone;
  ownerVariant: number;
  createdAt: number;
  updatedAt: number;
  dueDate: string;
  archived: boolean;
  archiveReason: string;
  comments: JobComment[];
}

export interface JobPatch {
  title?: string;
  detail?: string;
  status?: JobStatus;
  ownerId?: number;
  dueDate?: string;
}

export interface InterviewQa {
  question: string;
  answer: string;
}

export interface HireDraft {
  candidateId: number;
  name: string;
  position: string;
  title: string;
  why: string;
  profile: string;
  interview: InterviewQa[];
  chiefAgreed?: boolean;
  dept?: string;
  tone?: Tone;
  variant?: number;
  duties?: string[];
  tools?: string[];
  signoff?: string[];
}

export interface Approval {
  id: number;
  handId: number | null;
  handName: string;
  kind: ApprovalKind;
  title: string;
  recipient: string | null;
  content: string;
  status: 'pending' | 'approved' | 'discarded';
  createdAt: number;
  decidedAt: number | null;
  decidedBy: string | null;
  hire?: HireDraft | null;
}

export interface LogEntry {
  id: number;
  at: number;
  actor: string;
  action: 'requested' | 'approved' | 'edited' | 'discarded';
  approvalId: number | null;
  detail: string;
}

export interface Rule {
  id: number;
  text: string;
  source: string;
  createdAt: number;
}

export interface Incident {
  id: number;
  ruleId: number | null;
  ruleText: string;
  handName: string;
  detail: string;
  at: number;
  amended: boolean;
  originalDetail: string;
}

export interface Settings {
  baseUrl: string;
  model: string;
  apiKey: string;
  spendCapUsd: number;
  spentUsd: number;
  priceInPerMtok: number;
  priceOutPerMtok: number;
}

export interface SettingsInput {
  baseUrl: string;
  model: string;
  apiKey: string;
  spendCapUsd: number;
  priceInPerMtok: number;
  priceOutPerMtok: number;
  ownerName: string;
}

export interface CompanyState {
  company: Company;
  hands: Hand[];
  messages: Message[];
  jobs: Job[];
  approvals: Approval[];
  log: LogEntry[];
  rules: Rule[];
  incidents: Incident[];
  settings: Settings;
}

export interface NewCompany {
  folder: string;
  name: string;
  does: string;
  offPlate: string;
  ownerName: string;
}

export interface TestResult {
  ok: boolean;
  message: string;
  reply: string;
  model: string;
  latencyMs: number;
}

export interface UpdateInfo {
  status: 'current' | 'available' | 'none' | 'error';
  currentVersion: string;
  latestVersion: string | null;
  url: string | null;
  notes?: string | null;
  setupUrl?: string | null;
  setupName?: string | null;
  portableUrl?: string | null;
  portable?: boolean;
  message: string;
}

export interface Bootstrap {
  version: string;
  state: CompanyState | null;
  positions: PositionView[];
  defaultDir: string | null;
  pointerError: string | null;
}

export type ChatEvent =
  | { type: 'message'; requestId: string; message: Message }
  | { type: 'turnStart'; requestId: string; handId: number; handName: string }
  | { type: 'delta'; requestId: string; handId: number; text: string }
  | { type: 'turnEnd'; requestId: string; handId: number }
  | { type: 'tool'; requestId: string; handName: string; summary: string; label: string; kind: string; targetId: number | null }
  | { type: 'refresh' }
  | { type: 'stopped'; requestId: string }
  | { type: 'error'; requestId: string; message: string }
  | { type: 'done'; requestId: string };

export interface Draft {
  requestId: string;
  handId: number;
  handName: string;
  channel: string;
  text: string;
  tools: ToolChip[];
}

export interface ChatError {
  id: string;
  channel: string;
  message: string;
  at: number;
}
