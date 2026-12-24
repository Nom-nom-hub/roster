import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  Bootstrap,
  ChatEvent,
  CompanyState,
  CustomRoleInput,
  DryRunReport,
  JobPatch,
  JobStatus,
  MachineInspect,
  NewCompany,
  PlaybookRun,
  PlaybookStep,
  SettingsInput,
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
  allowPageSite(handId: number, channel: string, url: string): Promise<CompanyState>;
  testProvider(input: SettingsInput): Promise<TestResult>;
  checkUpdate(): Promise<UpdateInfo>;
  downloadUpdate(url: string): Promise<string>;
  installUpdate(setupPath: string): Promise<void>;
  openExternal(url: string): Promise<void>;
  openDataFolder(): Promise<string>;
  createPlaybook(handId: number, name: string, steps: PlaybookStep[]): Promise<CompanyState>;
  updatePlaybook(id: number, name: string, steps: PlaybookStep[]): Promise<CompanyState>;
  deletePlaybook(id: number): Promise<CompanyState>;
  dryRunPlaybook(playbookId: number, jobId?: number | null): Promise<DryRunReport>;
  runPlaybook(playbookId: number, jobId?: number | null): Promise<CompanyState>;
  stopRun(runId: number): Promise<CompanyState>;
  allowSite(site: string): Promise<CompanyState>;
  removeAllowedSite(site: string): Promise<CompanyState>;
  saveJobSchedule(jobId: number, playbookId: number, kind: 'hours' | 'daily', everyHours: number, atTime: string, tzOffsetMin: number): Promise<CompanyState>;
  deleteJobSchedule(jobId: number): Promise<CompanyState>;
  tickSchedules(): Promise<CompanyState>;
  createMachine(handId: number): Promise<CompanyState>;
  openMachineFolder(handId: number): Promise<string>;
  inspectMachine(handId: number): Promise<MachineInspect>;
  resetMachine(handId: number): Promise<CompanyState>;
  setMachineEnabled(handId: number, enabled: boolean): Promise<CompanyState>;
  readScreenshot(handId: number, path: string): Promise<string>;
  sendMessage(requestId: string, channel: string, text: string, recipients?: number[]): Promise<void>;
  stopChat(requestId: string): Promise<void>;
  onChatEvent(handler: (event: ChatEvent) => void): () => void;
  onPlaybookEvent(handler: (run: PlaybookRun) => void): () => void;
}

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

const tauriApi: RosterApi = {
  inTauri: true,
  bootstrap: () => invoke<Bootstrap>('bootstrap'),
  defaultCompanyDir: (name) => invoke<string>('default_company_dir_for', { name }),
  createCompany: (input) => invoke<CompanyState>('create_company', { input }),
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
  allowPageSite: (handId, channel, url) => invoke<CompanyState>('allow_page_site', { handId, channel, url }),
  testProvider: (input) => invoke<TestResult>('test_provider', { input }),
  checkUpdate: () => invoke<UpdateInfo>('check_update'),
  downloadUpdate: (url) => invoke<string>('download_update', { url }),
  installUpdate: (setupPath) => invoke<void>('install_update', { setupPath }),
  openExternal: (url) => invoke<void>('open_external', { url }),
  openDataFolder: () => invoke<string>('open_data_folder'),
  createPlaybook: (handId, name, steps) => invoke<CompanyState>('create_playbook', { handId, name, steps }),
  updatePlaybook: (id, name, steps) => invoke<CompanyState>('update_playbook', { id, name, steps }),
  deletePlaybook: (id) => invoke<CompanyState>('delete_playbook', { id }),
  dryRunPlaybook: (playbookId, jobId) => invoke<DryRunReport>('dry_run_playbook', { playbookId, jobId: jobId ?? null }),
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
  inspectMachine: (handId) => invoke<MachineInspect>('inspect_machine', { handId }),
  resetMachine: (handId) => invoke<CompanyState>('reset_machine', { handId }),
  setMachineEnabled: (handId, enabled) => invoke<CompanyState>('set_machine_enabled', { handId, enabled }),
  readScreenshot: (handId, path) => invoke<string>('read_screenshot', { handId, path }),
  sendMessage: (requestId, channel, text, recipients) => invoke<void>('send_message', { requestId, channel, text, recipients: recipients ?? null }),
  stopChat: (requestId) => invoke<void>('stop_chat', { requestId }),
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

export const api: RosterApi = inTauri ? tauriApi : createPreviewApi();
