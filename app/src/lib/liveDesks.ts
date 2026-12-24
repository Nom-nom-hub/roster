import type { Approval, CompanyState, Draft, Hand, Job, MachineView, PlaybookRun } from '../types';

export type LiveDeskStatus = 'running' | 'paused' | 'answering';

export interface LiveDeskItem {
  hand: Hand;
  machine: MachineView | null;
  run: PlaybookRun | null;
  job: Job | null;
  approval: Approval | null;
  /** Latest real screenshot path in the hand's machine folder, when one exists. */
  screenshot: string | null;
  status: LiveDeskStatus;
  statusLabel: string;
  jobLine: string;
}

/**
 * The working hands, built only from real company state: active chat turns,
 * active or paused playbook runs, and jobs that are doing or waiting. A hand
 * with no activity is left out, and a missing screenshot stays missing.
 */
export function liveDeskItems(state: CompanyState, drafts: Draft[]): LiveDeskItem[] {
  const approvals = (state.approvals ?? []).filter((a) => a.status === 'pending');
  const runs = (state.playbookRuns ?? []).filter((r) => r.status === 'running' || r.status === 'paused');
  const items: LiveDeskItem[] = [];
  for (const hand of state.hands ?? []) {
    const draft = drafts.find((d) => d.handId === hand.id);
    const handRuns = runs.filter((r) => r.handId === hand.id).sort((a, b) => b.id - a.id);
    const run = handRuns[0] ?? null;
    const jobs = (state.jobs ?? [])
      .filter((j) => !j.archived && j.ownerId === hand.id && (j.status === 'doing' || j.status === 'waiting'))
      .sort((a, b) => b.updatedAt - a.updatedAt);
    const jobFromRun = run?.jobId != null ? (state.jobs ?? []).find((j) => j.id === run.jobId) ?? null : null;
    const job = jobFromRun ?? jobs[0] ?? null;
    const approval =
      approvals
        .filter((a) => a.handId === hand.id)
        .sort((a, b) => b.createdAt - a.createdAt)[0] ?? null;
    const working = Boolean(draft) || Boolean(run) || jobs.length > 0;
    if (!working) continue;
    const status: LiveDeskStatus = draft ? 'answering' : run?.status === 'paused' ? 'paused' : 'running';
    const statusLabel = status === 'answering' ? 'Answering in chat' : status === 'paused' ? 'Waiting for approval' : 'Running';
    const jobLine = job
      ? `Job · #${job.id} ${job.title}`
      : run
        ? `Playbook · ${run.playbookName}`
        : draft
          ? 'Chat · answering'
          : 'No job yet';
    const machine = (state.machines ?? []).find((m) => m.handId === hand.id) ?? null;
    items.push({
      hand,
      machine,
      run,
      job,
      approval,
      screenshot: machine?.latestScreenshot || null,
      status,
      statusLabel,
      jobLine,
    });
  }
  return items;
}
