import starterData from '../../shared/starters.json';

export interface StarterHand {
  name: string;
  position: string;
  title: string;
  dept: string;
  tone: string;
  duties: string[];
  signoff: string;
}

export interface StarterJob {
  owner: string;
  title: string;
  detail: string;
}

export interface StarterCompany {
  id: string;
  name: string;
  line: string;
  channels: string[];
  hands: StarterHand[];
  jobs: StarterJob[];
}

export const STARTERS = starterData as StarterCompany[];

export function findStarter(id: string): StarterCompany | undefined {
  const clean = id.trim().toLowerCase();
  return STARTERS.find((starter) => starter.id === clean);
}

/** The first job on the card for a hand, matched by the hand's template name. */
export function firstJobFor(starter: StarterCompany, handName: string): StarterJob | undefined {
  return starter.jobs.find((job) => job.owner === handName);
}

/** Channels shown on a card: # general always exists, then the starter's own. */
export function starterChannels(starter: StarterCompany): string[] {
  return ['general', ...starter.channels];
}
