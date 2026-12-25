export type Tone = 'brown' | 'orange' | 'red' | 'green' | 'blue' | 'purple' | 'pink';
export type FaceState = 'idle' | 'working' | 'thinking' | 'happy' | 'tired';
export type JobStatus = 'backlog' | 'open' | 'doing' | 'waiting' | 'done';
export type ApprovalKind = 'email' | 'message' | 'payment' | 'post' | 'other' | 'hire' | 'channel' | 'rule' | 'spend' | 'playbook';
export type StepKind = 'open_site' | 'read_text' | 'fill_field' | 'click_button' | 'wait_for' | 'read_number' | 'write_record';

export interface PlaybookStep {
  id: string;
  title: string;
  kind: StepKind;
  target: string;
  value: string;
  askFirst: boolean;
}

export interface Playbook {
  id: number;
  handId: number;
  name: string;
  steps: PlaybookStep[];
  createdAt: number;
  updatedAt: number;
}

export interface RunStep {
  index: number;
  title: string;
  kind: StepKind | string;
  status: 'pending' | 'running' | 'done' | 'failed' | 'paused' | 'refused' | 'stopped';
  detail: string;
  url?: string;
  at: number;
  screenshot?: string;
}

export interface PlaybookRun {
  id: number;
  playbookId: number;
  handId: number;
  jobId: number | null;
  playbookName: string;
  status: 'running' | 'paused' | 'done' | 'failed' | 'refused' | 'stopped';
  currentStep: number;
  totalSteps: number;
  currentUrl: string;
  result: string;
  failedStep: string;
  needsAllowHost: string | null;
  late: boolean;
  trigger: 'manual' | 'schedule' | 'catchup' | string;
  approvalId: number | null;
  startedAt: number;
  finishedAt: number | null;
  steps: RunStep[];
}

export interface AllowedSite {
  host: string;
  addedAt: number;
}

export interface JobSchedule {
  jobId: number;
  playbookId: number;
  playbookName: string;
  kind: 'hours' | 'daily';
  everyHours: number;
  atTime: string;
  tzOffsetMin: number;
  nextRunAt: number;
  lastRunAt: number | null;
  lastStatus: string;
  lastResult: string;
  lastStep: string;
}

export interface CardFact {
  label: string;
  value: string;
}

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
  hiredBy?: string;
}

export interface MachineView {
  handId: number;
  handName: string;
  folderName: string;
  path: string;
  hasMachine: boolean;
  exists: boolean;
  enabled: boolean;
  files: number;
  bytes: number;
  browserState: string;
  error?: string | null;
  fileList?: MachineFile[];
  latestScreenshot?: string | null;
}

export interface MachineFile {
  name: string;
  size: number;
  modifiedAt: number;
}

export interface OllamaInfo {
  reachable: boolean;
  models: string[];
  message: string;
}

export interface ServiceHealth {
  running: boolean;
  port: number | null;
  pid: number | null;
  version: string | null;
  uptimeMs: number | null;
  databaseOpen: boolean | null;
  state: string | null;
  message: string;
}

export interface ServiceStatus extends ServiceHealth {
  dataFolder: string | null;
  databaseCheck: string | null;
  ollamaReachable: boolean | null;
  ollamaModels: string[];
  ollamaMessage: string | null;
  diskFreeBytes: number | null;
  autostart: boolean;
  platform: string;
  serviceExeFound: boolean;
  lastError: string | null;
}

export interface MachineInspect {
  machine: MachineView;
  files: MachineFile[];
  runs: PlaybookRun[];
}

export interface OrgRecords {
  jobs: number;
  jobsDone: number;
  comments: number;
  cards: number;
  messages: number;
  playbooks: number;
  runs: number;
  audit: number;
}

export interface OrgHand {
  id: number;
  name: string;
  title: string;
  dept: string;
  tone: Tone;
  variant: number;
  position: string;
  hiredBy: string;
  joinedAt: number;
  joinedLine: string;
  duties: string[];
  workingOn: string[];
  machine: MachineView;
  records: OrgRecords;
  isChief: boolean;
}

export interface OrgDept {
  name: string;
  hands: OrgHand[];
}

export interface OrgChart {
  ownerName: string;
  companyName: string;
  chief: OrgHand | null;
  departments: OrgDept[];
  handCount: number;
  hands: OrgHand[];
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
  kind: 'job' | 'approval' | 'note' | 'file' | 'page' | string;
  id: number | null;
  label: string;
  path?: string | null;
  size?: number | null;
}

export interface JobFile {
  id: number;
  jobId: number;
  handId: number;
  handName: string;
  name: string;
  size: number;
  fullPath: string;
  action: string;
  createdAt: number;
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
  waitingOn: string;
  hasUpdate: boolean;
  comments: JobComment[];
  files?: JobFile[];
  schedule?: JobSchedule | null;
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

export interface Channel {
  id: string;
  name: string;
  kind: 'channel' | 'direct' | 'hand';
  handIds: number[];
  position: number;
  createdAt: number;
}

export interface ChannelDraft {
  name: string;
  purpose: string;
}

export interface Notification {
  id: number;
  handId: number;
  kind: string;
  targetId: number;
  line: string;
  createdAt: number;
  read: boolean;
}

export interface Approval {
  id: number;
  handId: number | null;
  handName: string;
  kind: ApprovalKind;
  title: string;
  recipient: string | null;
  content: string;
  originalContent: string;
  status: 'pending' | 'approved' | 'discarded';
  createdAt: number;
  decidedAt: number | null;
  decidedBy: string | null;
  doneAt: number | null;
  jobId: number | null;
  jobTitle: string;
  chatChannel: string;
  facts: CardFact[];
  hire?: HireDraft | null;
  channel?: ChannelDraft | null;
  hasUpdate: boolean;
  playbookRunId?: number | null;
}

export interface AuditEntry {
  id: number;
  at: number;
  actor: string;
  handId: number | null;
  kind: 'card' | 'message' | 'job' | 'rule' | 'channel' | string;
  action: string;
  summary: string;
  refKind: 'card' | 'job' | 'chat' | 'rule' | 'channel' | string;
  refId: string;
}

export type DealStage = 'new' | 'talking' | 'quoted' | 'won' | 'lost';
export type TicketStatus = 'open' | 'waiting' | 'solved';
export type InvoiceStatus = 'unpaid' | 'paid' | 'overdue';
export type OrderStatus = 'planned' | 'ordered' | 'shipped' | 'received' | 'cancelled';

export interface SalesContact {
  id: number;
  name: string;
  company: string;
  email: string;
  phone: string;
  lastContact: string;
  nextFollowUp: string;
  notes: string;
  createdAt: number;
  updatedAt: number;
}

export interface SalesDeal {
  id: number;
  title: string;
  contactId: number;
  contactName: string;
  stage: DealStage;
  value: number;
  nextFollowUp: string;
  quote: string;
  createdAt: number;
  updatedAt: number;
}

export interface SalesRecords {
  contacts: SalesContact[];
  deals: SalesDeal[];
}

export interface TicketNote {
  id: number;
  ticketId: number;
  author: string;
  handId: number | null;
  content: string;
  createdAt: number;
}

export interface SupportTicket {
  id: number;
  subject: string;
  requester: string;
  openedDate: string;
  status: TicketStatus;
  escalated: boolean;
  escalationApprovalId: number | null;
  notes: TicketNote[];
  createdAt: number;
  updatedAt: number;
}

export interface SupportRefund {
  id: number;
  ticketId: number;
  amount: number;
  note: string;
  actor: string;
  handId: number | null;
  createdAt: number;
}

export interface SupportRecords {
  tickets: SupportTicket[];
  refunds: SupportRefund[];
}

export interface SpendEntry {
  id: number;
  vendor: string;
  amount: number;
  date: string;
  category: string;
  note: string;
  actor: string;
  handId: number | null;
  createdAt: number;
}

export interface Invoice {
  id: number;
  number: string;
  client: string;
  amount: number;
  status: InvoiceStatus;
  dueDate: string;
  actor: string;
  handId: number | null;
  createdAt: number;
  updatedAt: number;
}

export interface FinanceRecords {
  spend: SpendEntry[];
  invoices: Invoice[];
}

export interface Supplier {
  id: number;
  name: string;
  contact: string;
  terms: string;
  createdAt: number;
  updatedAt: number;
}

export interface OpsOrder {
  id: number;
  supplier: string;
  item: string;
  expectedDate: string;
  status: OrderStatus;
  note: string;
  createdAt: number;
  updatedAt: number;
}

export interface OpsSchedule {
  id: number;
  title: string;
  date: string;
  time: string;
  owner: string;
  note: string;
  createdAt: number;
  updatedAt: number;
}

export interface OpsBlocker {
  line: string;
  updatedAt: number;
  updatedBy: string;
}

export interface OpsRecords {
  suppliers: Supplier[];
  orders: OpsOrder[];
  schedules: OpsSchedule[];
  blocker: OpsBlocker;
}

export interface LogEntry {
  id: number;
  at: number;
  actor: string;
  action: string;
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
  channels: Channel[];
  archivedJobs: Job[];
  notifications: Notification[];
  audit: AuditEntry[];
  sales?: SalesRecords;
  support?: SupportRecords;
  finance?: FinanceRecords;
  ops?: OpsRecords;
  playbooks?: Playbook[];
  playbookRuns?: PlaybookRun[];
  allowedSites?: AllowedSite[];
  org?: OrgChart | null;
  machines?: MachineView[];
}

export interface NewCompany {
  folder: string;
  name: string;
  does: string;
  offPlate: string;
  ownerName: string;
  starter?: string | null;
}

export interface StarterApplyResult {
  state: CompanyState;
  message: string;
  addedHands: number;
  addedChannels: number;
  addedJobs: number;
  renamed: string[];
}

export interface TestResult {
  ok: boolean;
  message: string;
  reply: string;
  model: string;
  latencyMs: number;
}

export interface StartFreshResult {
  backupPath: string;
  state: CompanyState;
}

export interface BackupResult {
  path: string;
  changedDuringCopy: boolean;
  message: string;
}

export interface RestoreResult {
  state: CompanyState;
  safetyBackupPath: string;
  message: string;
}

export interface UpdateInfo {
  status: 'current' | 'available' | 'none' | 'error';
  currentVersion: string;
  latestVersion: string | null;
  url: string | null;
  notes?: string | null;
  setupUrl?: string | null;
  setupName?: string | null;
  setupSha256?: string | null;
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
  fatalError?: string | null;
  dataFolder?: string | null;
  webviewEnabled?: boolean;
  webviewError?: string | null;
}

export type ChatEvent =
  | { type: 'message'; requestId: string; message: Message }
  | { type: 'turnStart'; requestId: string; handId: number; handName: string }
  | { type: 'queued'; requestId: string; handId: number; handName: string }
  | { type: 'delta'; requestId: string; handId: number; text: string }
  | { type: 'turnEnd'; requestId: string; handId: number }
  | { type: 'stillThinking'; requestId: string; handId: number; handName: string }
  | { type: 'tool'; requestId: string; handId?: number; handName: string; summary: string; label: string; kind: string; targetId: number | null; path?: string | null; size?: number | null }
  | { type: 'refresh' }
  | { type: 'stopped'; requestId: string }
  | { type: 'error'; requestId: string; message: string }
  | { type: 'done'; requestId: string }
  | { type: 'siteRequest'; requestId: string; handId: number; handName: string; host: string; url: string; channel: string };

export interface SiteRequest {
  requestId: string;
  handId: number;
  handName: string;
  host: string;
  url: string;
  channel: string;
}

export interface Draft {
  requestId: string;
  handId: number;
  handName: string;
  channel: string;
  text: string;
  tools: ToolChip[];
  stillThinking?: boolean;
  queued?: boolean;
}

export interface ChatError {
  id: string;
  channel: string;
  message: string;
  at: number;
  text?: string;
}
