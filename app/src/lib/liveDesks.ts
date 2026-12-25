import type { Approval, CompanyState, Draft, Hand, Job, MachineView, PlaybookRun } from '../types';

export type LiveDeskStatus = 'working' | 'waiting' | 'quiet';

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

const JOB_RANK: Record<string, number> = { doing: 0, waiting: 1, open: 2, done: 3 };

/**
 * Every hand with its real desk state, built only from real company state:
 * active chat turns, playbook runs, jobs and pending approvals. A hand with
 * nothing active is quiet instead of being left out. No counts are invented.
 */
export function liveDeskItems(state: CompanyState, drafts: Draft[]): LiveDeskItem[] {
  const approvals = (state.approvals ?? []).filter((a) => a.status === 'pending');
  const runs = (state.playbookRuns ?? []).filter((r) => r.status === 'running' || r.status === 'paused');
  const items: LiveDeskItem[] = [];
  for (const hand of state.hands ?? []) {
    const draft = drafts.find((d) => d.handId === hand.id);
    const handRuns = runs.filter((r) => r.handId === hand.id).sort((a, b) => b.id - a.id);
    const run = handRuns[0] ?? null;
    const handJobs = (state.jobs ?? [])
      .filter((j) => !j.archived && j.ownerId === hand.id)
      .sort((a, b) => {
        const rank = (JOB_RANK[a.status] ?? 9) - (JOB_RANK[b.status] ?? 9);
        return rank || b.updatedAt - a.updatedAt;
      });
    const activeJobs = handJobs.filter((j) => j.status === 'doing' || j.status === 'waiting');
    const jobFromRun = run?.jobId != null ? (state.jobs ?? []).find((j) => j.id === run.jobId) ?? null : null;
    const job = jobFromRun ?? activeJobs[0] ?? handJobs[0] ?? null;
    const approval =
      approvals
        .filter((a) => a.handId === hand.id)
        .sort((a, b) => b.createdAt - a.createdAt)[0] ?? null;

    let status: LiveDeskStatus = 'quiet';
    if (draft || run?.status === 'running' || handJobs.some((j) => j.status === 'doing')) {
      status = 'working';
    } else if (run?.status === 'paused' || handJobs.some((j) => j.status === 'waiting') || approval) {
      status = 'waiting';
    }
    const statusLabel = status === 'working' ? 'Working' : status === 'waiting' ? 'Waiting' : 'Quiet';
    const jobLine = job
      ? `Job · #${job.id} ${job.title}`
      : approval
        ? `Approval · ${approval.title}`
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
