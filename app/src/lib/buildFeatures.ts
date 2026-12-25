export type BuildFeatureState = 'Working' | 'Not yet';

export interface BuildFeature {
  name: string;
  state: BuildFeatureState;
}

/**
 * The public site's claims, one line each, checked against this build.
 * Mark Not yet when the app does not really do it yet.
 */
export const BUILD_FEATURES: BuildFeature[] = [
  { name: 'One desktop window for the whole company, with no account and no seat fees.', state: 'Working' },
  { name: 'Your company folder, database and records stay on your own computer.', state: 'Working' },
  { name: 'Ask the whole company in one room; the right desks answer in their own voice.', state: 'Working' },
  { name: 'Live desks show each hand as working, waiting or quiet, with the job it holds.', state: 'Working' },
  { name: 'A real job board: add, assign, comment, move, schedule, archive and clear done jobs.', state: 'Working' },
  { name: 'Approvals show the real pending cards with their exact text; approve, edit, discard, undo and mark done.', state: 'Working' },
  { name: 'A handbook of rules every hand reads before it acts, plus incidents and rule proposals.', state: 'Working' },
  { name: 'Direct chats with each hand, and read-only chats between hands.', state: 'Working' },
  { name: 'Bring your own model key or run a local model such as Ollama.', state: 'Working' },
  { name: 'Spend cap, token cost tracking and usage records stop the team at your limit.', state: 'Working' },
  { name: 'Sales, support, finance and ops records with real counts and money totals.', state: 'Working' },
  { name: 'Each hand has its own machine folder, with file tools and shell commands.', state: 'Working' },
  { name: 'Browser tools open pages on sites you allow and save screenshots.', state: 'Working' },
  { name: 'Playbooks: build steps, run them, pause for approval, and start on a schedule.', state: 'Working' },
  { name: 'Audit trail of cards, messages, jobs, rules, channels, records and playbooks.', state: 'Working' },
  { name: 'Handbook, direct chats, machines and per-hand folders are within two clicks.', state: 'Working' },
  { name: 'Starter companies: Studio, Shop and Agency with real hands, channels and open jobs.', state: 'Working' },
  { name: 'Shared inbox and sending customer email.', state: 'Not yet' },
  { name: 'Handle external service keys in an owner vault.', state: 'Not yet' },
  { name: 'Morning brief delivered to your phone.', state: 'Not yet' },
  { name: 'Slack and Discord chat.', state: 'Not yet' },
  { name: 'Teach a job by recording clicks while you do it.', state: 'Not yet' },
  { name: 'Shadow training, job reviews, team votes and clean firing with handover.', state: 'Not yet' },
  { name: 'Dry-run day on fake data before going live.', state: 'Not yet' },
  { name: 'Per-department daily caps and payroll caps.', state: 'Not yet' },
  { name: 'A screenshot saved with every action in the activity log.', state: 'Not yet' },
  { name: 'Isolated sandbox for each hand\'s commands.', state: 'Not yet' },
  { name: 'Memory that learns automatically from finished work.', state: 'Not yet' },
];
