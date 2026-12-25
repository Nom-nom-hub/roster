import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  BackupResult,
  Bootstrap,
  ChatEvent,
  CompanyState,
  CustomRoleInput,
  JobPatch,
  JobStatus,
  MachineInspect,
  Message,
  NewCompany,
  OllamaInfo,
  ServiceHealth,
  ServiceStatus,
  PlaybookRun,
  PlaybookStep,
  RestoreResult,
  SettingsInput,
  StarterApplyResult,
  StartFreshResult,
  TestResult,
  UpdateInfo,
} from '../types';
import { createPreviewApi } from './preview';

export interface RosterApi {
  inTauri: boolean;
  bootstrap(): Promise<Bootstrap>;
  defaultCompanyDir(name: string): Promise<string>;
  createCompany(input: NewCompany): Promise<CompanyState>;
  applyStarter(starter: string): Promise<StarterApplyResult>;
  loadState(): Promise<CompanyState>;
  hireHand(name: string, position: string, model: string, custom?: CustomRoleInput | null): Promise<CompanyState>;
  addJob(title: string, detail: string, ownerId: number): Promise<CompanyState>;
  updateJob(jobId: number, patch: JobPatch): Promise<CompanyState>;
  addJobComment(jobId: number, content: string): Promise<CompanyState>;
  archiveJob(jobId: number, reason: string): Promise<CompanyState>;
  clearDone(): Promise<CompanyState>;
  restoreJob(jobId: number): Promise<CompanyState>;
  addChannel(name: string): Promise<CompanyState>;
  renameChannel(id: string, name: string): Promise<CompanyState>;
  deleteChannel(id: string): Promise<CompanyState>;
  reorderChannels(ids: string[]): Promise<CompanyState>;
  clearChat(channel: string): Promise<CompanyState>;
  deleteChat(id: string): Promise<CompanyState>;
  startHandChat(handId: number): Promise<CompanyState>;
  searchChatMessages(query: string): Promise<Message[]>;
  moveJob(jobId: number, status: JobStatus): Promise<CompanyState>;
  approveApproval(id: number): Promise<CompanyState>;
  editApproval(id: number, content: string): Promise<CompanyState>;
  editHireApproval(id: number, name?: string, position?: string): Promise<CompanyState>;
  discardApproval(id: number): Promise<CompanyState>;
  undoApproval(id: number): Promise<CompanyState>;
  markApprovalDone(id: number): Promise<CompanyState>;
  deleteApproval(id: number): Promise<CompanyState>;
  addRule(text: string): Promise<CompanyState>;
  editRule(id: number, text: string): Promise<CompanyState>;
  deleteRule(id: number): Promise<CompanyState>;
  saveSettings(input: SettingsInput): Promise<CompanyState>;
  startFresh(confirm: string): Promise<StartFreshResult>;
  chooseBackupDestination(defaultName: string): Promise<string | null>;
  chooseBackupFile(): Promise<string | null>;
  saveBackup(destination: string): Promise<BackupResult>;
  restoreBackup(path: string): Promise<RestoreResult>;
  allowPageSite(handId: number, channel: string, url: string): Promise<CompanyState>;
  testProvider(input: SettingsInput): Promise<TestResult>;
  checkUpdate(): Promise<UpdateInfo>;
  downloadUpdate(url: string, sha256: string): Promise<string>;
  installUpdate(setupPath: string): Promise<void>;
  restartApp(): Promise<void>;
  openExternal(url: string): Promise<void>;
  openDataFolder(): Promise<string>;
  createPlaybook(handId: number, name: string, steps: PlaybookStep[]): Promise<CompanyState>;
  updatePlaybook(id: number, name: string, steps: PlaybookStep[]): Promise<CompanyState>;
  deletePlaybook(id: number): Promise<CompanyState>;
  runPlaybook(playbookId: number, jobId?: number | null): Promise<CompanyState>;
  stopRun(runId: number): Promise<CompanyState>;
  allowSite(site: string): Promise<CompanyState>;
  removeAllowedSite(site: string): Promise<CompanyState>;
  saveJobSchedule(jobId: number, playbookId: number, kind: 'hours' | 'daily', everyHours: number, atTime: string, tzOffsetMin: number): Promise<CompanyState>;
  deleteJobSchedule(jobId: number): Promise<CompanyState>;
  tickSchedules(): Promise<CompanyState>;
  createMachine(handId: number): Promise<CompanyState>;
  openMachineFolder(handId: number): Promise<string>;
  openHandFile(handId: number, path: string): Promise<string>;
  inspectMachine(handId: number): Promise<MachineInspect>;
  resetMachine(handId: number): Promise<CompanyState>;
  setMachineEnabled(handId: number, enabled: boolean): Promise<CompanyState>;
  readScreenshot(handId: number, path: string): Promise<string>;
  sendMessage(requestId: string, channel: string, text: string, recipients?: number[]): Promise<void>;
  stopChat(requestId: string): Promise<void>;
  onChatEvent(handler: (event: ChatEvent) => void): () => void;
  onPlaybookEvent(handler: (run: PlaybookRun) => void): () => void;
  serviceHealth?(): Promise<ServiceHealth>;
  serviceStatus?(): Promise<ServiceStatus>;
  startService?(): Promise<ServiceStatus>;
  stopService?(): Promise<ServiceStatus>;
  restartService?(): Promise<ServiceStatus>;
  setServiceAutostart?(enabled: boolean): Promise<ServiceStatus>;
  ollamaModels?(): Promise<OllamaInfo>;
}

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

const tauriApi: RosterApi = {
  inTauri: true,
  bootstrap: () => invoke<Bootstrap>('bootstrap'),
  defaultCompanyDir: (name) => invoke<string>('default_company_dir_for', { name }),
  createCompany: (input) => invoke<CompanyState>('create_company', { input }),
  applyStarter: (starter) => invoke<StarterApplyResult>('apply_starter', { starter }),
  loadState: () => invoke<CompanyState>('load_state'),
  hireHand: (name, position, model, custom) => invoke<CompanyState>('hire_hand', { name, position, model, custom: custom ?? null }),
  addJob: (title, detail, ownerId) => invoke<CompanyState>('add_job', { title, detail, ownerId }),
  updateJob: (jobId, patch) => invoke<CompanyState>('update_job', { jobId, patch }),
  addJobComment: (jobId, content) => invoke<CompanyState>('add_job_comment', { jobId, content }),
  archiveJob: (jobId, reason) => invoke<CompanyState>('archive_job', { jobId, reason }),
  clearDone: () => invoke<CompanyState>('clear_done'),
  restoreJob: (jobId) => invoke<CompanyState>('restore_job', { jobId }),
  addChannel: (name) => invoke<CompanyState>('add_channel', { name }),
  renameChannel: (id, name) => invoke<CompanyState>('rename_channel', { id, name }),
  deleteChannel: (id) => invoke<CompanyState>('delete_channel', { id }),
  reorderChannels: (ids) => invoke<CompanyState>('reorder_channels', { ids }),
  clearChat: (channel) => invoke<CompanyState>('clear_chat', { channel }),
  deleteChat: (id) => invoke<CompanyState>('delete_chat', { id }),
  startHandChat: (handId) => invoke<CompanyState>('start_hand_chat', { handId }),
  searchChatMessages: (query) => invoke<Message[]>('search_chat_messages', { query }),
  moveJob: (jobId, status) => invoke<CompanyState>('move_job', { jobId, status }),
  approveApproval: (id) => invoke<CompanyState>('approve_approval', { id }),
  editApproval: (id, content) => invoke<CompanyState>('edit_approval', { id, content }),
  editHireApproval: (id, name, position) => invoke<CompanyState>('edit_hire_approval', { id, name: name ?? null, position: position ?? null }),
  discardApproval: (id) => invoke<CompanyState>('discard_approval', { id }),
  undoApproval: (id) => invoke<CompanyState>('undo_approval', { id }),
  markApprovalDone: (id) => invoke<CompanyState>('mark_approval_done', { id }),
  deleteApproval: (id) => invoke<CompanyState>('delete_approval', { id }),
  addRule: (text) => invoke<CompanyState>('add_rule', { text }),
  editRule: (id, text) => invoke<CompanyState>('edit_rule', { id, text }),
  deleteRule: (id) => invoke<CompanyState>('delete_rule', { id }),
  saveSettings: async (input) => {
    const next = await invoke<CompanyState>('save_settings', { input });
    if (input.ownerName !== undefined) {
      return invoke<CompanyState>('save_owner_name', { name: input.ownerName });
    }
    return next;
  },
  startFresh: (confirm) => invoke<StartFreshResult>('start_fresh', { confirm }),
  chooseBackupDestination: async (defaultName) => {
    const { save } = await import('@tauri-apps/plugin-dialog');
    const picked = await save({
      defaultPath: defaultName,
      filters: [{ name: 'Roster backup', extensions: ['zip'] }],
    });
    return typeof picked === 'string' ? picked : null;
  },
  chooseBackupFile: async () => {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: 'Roster backup', extensions: ['zip'] }],
    });
    return typeof picked === 'string' ? picked : null;
  },
  saveBackup: (destination) => invoke<BackupResult>('save_backup', { destination }),
  restoreBackup: (path) => invoke<RestoreResult>('restore_backup', { path }),
  allowPageSite: (handId, channel, url) => invoke<CompanyState>('allow_page_site', { handId, channel, url }),
  testProvider: (input) => invoke<TestResult>('test_provider', { input }),
  checkUpdate: () => invoke<UpdateInfo>('check_update'),
  downloadUpdate: (url, sha256) => invoke<string>('download_update', { url, expectedSha256: sha256 }),
  installUpdate: (setupPath) => invoke<void>('install_update', { setupPath }),
  restartApp: () => invoke<void>('restart_app'),
  openExternal: (url) => invoke<void>('open_external', { url }),
  openDataFolder: () => invoke<string>('open_data_folder'),
  createPlaybook: (handId, name, steps) => invoke<CompanyState>('create_playbook', { handId, name, steps }),
  updatePlaybook: (id, name, steps) => invoke<CompanyState>('update_playbook', { id, name, steps }),
  deletePlaybook: (id) => invoke<CompanyState>('delete_playbook', { id }),
  runPlaybook: (playbookId, jobId) => invoke<CompanyState>('run_playbook', { playbookId, jobId: jobId ?? null }),
  stopRun: (runId) => invoke<CompanyState>('stop_run', { runId }),
  allowSite: (site) => invoke<CompanyState>('allow_site', { site }),
  removeAllowedSite: (site) => invoke<CompanyState>('remove_allowed_site', { site }),
  saveJobSchedule: (jobId, playbookId, kind, everyHours, atTime, tzOffsetMin) =>
    invoke<CompanyState>('save_job_schedule', { jobId, playbookId, kind, everyHours, atTime, tzOffsetMin }),
  deleteJobSchedule: (jobId) => invoke<CompanyState>('delete_job_schedule', { jobId }),
  tickSchedules: () => invoke<CompanyState>('tick_schedules'),
  createMachine: (handId) => invoke<CompanyState>('create_machine', { handId }),
  openMachineFolder: (handId) => invoke<string>('open_machine_folder', { handId }),
  openHandFile: (handId, path) => invoke<string>('open_hand_file', { handId, path }),
  inspectMachine: (handId) => invoke<MachineInspect>('inspect_machine', { handId }),
  resetMachine: (handId) => invoke<CompanyState>('reset_machine', { handId }),
  setMachineEnabled: (handId, enabled) => invoke<CompanyState>('set_machine_enabled', { handId, enabled }),
  readScreenshot: (handId, path) => invoke<string>('read_screenshot', { handId, path }),
  sendMessage: (requestId, channel, text, recipients) => invoke<void>('send_message', { requestId, channel, text, recipients: recipients ?? null }),
  stopChat: (requestId) => invoke<void>('stop_chat', { requestId }),
  serviceHealth: () => invoke<ServiceHealth>('service_health'),
  serviceStatus: () => invoke<ServiceStatus>('service_status'),
  startService: () => invoke<ServiceStatus>('start_service'),
  stopService: () => invoke<ServiceStatus>('stop_service'),
  restartService: () => invoke<ServiceStatus>('restart_service'),
  setServiceAutostart: (enabled) => invoke<ServiceStatus>('set_service_autostart', { enabled }),
  ollamaModels: () => invoke<OllamaInfo>('ollama_models'),
  onChatEvent: (handler) => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    listen<ChatEvent>('chat:event', (event) => handler(event.payload)).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  },
  onPlaybookEvent: (handler) => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    listen<PlaybookRun>('playbook:event', (event) => handler(event.payload)).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  },
};

/// Browser preview wrapper. It keeps the preview backend and adds the local
/// service controls plus the local Ollama default so the UI can be reviewed.
function createBrowserApi(): RosterApi {
  const base = createPreviewApi();
  let running = true;
  let port = 49152;
  let started = Date.now();
  let autostart = false;
  const localDefault = (state: CompanyState): CompanyState => {
    if (!state.settings.model.trim() && /openai\.com/.test(state.settings.baseUrl)) {
      return {
        ...state,
        settings: {
          ...state.settings,
          baseUrl: 'http://127.0.0.1:11434/v1',
          model: '',
          apiKey: '',
          priceInPerMtok: 0,
          priceOutPerMtok: 0,
        },
      };
    }
    return state;
  };
  const ollama = (): OllamaInfo => ({
    reachable: true,
    models: ['llama3.2:latest', 'qwen2.5:7b'],
    message: 'Ollama is reachable at http://127.0.0.1:11434 with 2 models.',
  });
  const health = (): ServiceHealth => ({
    running,
    port: running ? port : null,
    pid: running ? 4242 : null,
    version: running ? '0.1.8' : null,
    uptimeMs: running ? Date.now() - started : null,
    databaseOpen: running ? true : null,
    state: running ? 'idle' : null,
    message: running
      ? `The local service is running on port ${port}.`
      : 'The local service is not running. Start it in Settings.',
  });
  const status = (): ServiceStatus => {
    const info = ollama();
    return {
      ...health(),
      dataFolder: '~/Documents/Roster/Preview',
      databaseCheck: running ? 'ok' : null,
      ollamaReachable: running ? info.reachable : null,
      ollamaModels: running ? info.models : [],
      ollamaMessage: running ? info.message : null,
      diskFreeBytes: running ? 128 * 1024 * 1024 * 1024 : null,
      autostart,
      platform: 'windows',
      serviceExeFound: true,
      lastError: null,
    };
  };
  return {
    ...base,
    async bootstrap() {
      const boot = await base.bootstrap();
      return { ...boot, version: '0.1.8', state: boot.state ? localDefault(boot.state) : null };
    },
    async createCompany(input) {
      return localDefault(await base.createCompany(input));
    },
    async loadState() {
      return localDefault(await base.loadState());
    },
    async checkUpdate() {
      return {
        status: 'current',
        currentVersion: '0.1.8',
        latestVersion: null,
        url: null,
        message: 'Roster runs fully on this machine. To update, run a newer installer.',
      };
    },
    async serviceHealth() {
      return health();
    },
    async serviceStatus() {
      return status();
    },
    async startService() {
      if (!running) {
        running = true;
        started = Date.now();
        port += 1;
      }
      return status();
    },
    async stopService() {
      running = false;
      return status();
    },
    async restartService() {
      running = true;
      started = Date.now();
      port += 1;
      return status();
    },
    async setServiceAutostart(enabled: boolean) {
      autostart = enabled;
      return status();
    },
    async ollamaModels() {
      return ollama();
    },
  };
}

export const api: RosterApi = inTauri ? tauriApi : createBrowserApi();
