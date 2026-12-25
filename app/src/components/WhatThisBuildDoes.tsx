import { BUILD_FEATURES, type BuildFeatureState } from '../lib/buildFeatures';
import { Icon } from './BotFace';

function FeatureGroup({ state, title, line }: { state: BuildFeatureState; title: string; line: string }) {
  const rows = BUILD_FEATURES.filter((feature) => feature.state === state);
  return (
    <section className="build-section" aria-label={title}>
      <div className="build-section__head">
        <h2>{title}</h2>
        <span className={`build-badge build-badge--${state === 'Working' ? 'working' : 'not-yet'}`}>
          {rows.length}
        </span>
      </div>
      <p className="build-section__line">{line}</p>
      <ul className="build-list">
        {rows.map((feature) => (
          <li key={feature.name} className="build-row">
            <span className="build-row__icon" aria-hidden="true">
              <Icon name={state === 'Working' ? 'check' : 'clock'} size={13} strokeWidth={2.3} />
            </span>
            <span className="build-row__name">{feature.name}</span>
            <span className={`build-badge build-badge--${state === 'Working' ? 'working' : 'not-yet'}`}>
              {feature.state}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/**
 * An honest list of what the public site promises, one line each, marked
 * Working or Not yet against this build.
 */
export function WhatThisBuildDoes() {
  return (
    <main className="main-pane build-page" aria-label="What this build does">
      <header className="audit-head">
        <div>
          <h1>What this build does</h1>
          <p className="audit-sub">
            Every feature the public site claims, one line each, marked Working or Not yet for this build.
            Not yet means the app does not do it yet.
          </p>
        </div>
      </header>
      <FeatureGroup
        state="Working"
        title="Working"
        line="These work in this build with real company data."
      />
      <FeatureGroup
        state="Not yet"
        title="Not yet"
        line="These are on the site but not built here yet. Nothing on this screen pretends they are."
      />
    </main>
  );
}
