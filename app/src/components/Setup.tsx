import { useEffect, useRef, useState, type FormEvent } from 'react';
import type { CompanyState, OllamaInfo, PositionView } from '../types';
import { api } from '../lib/api';
import { plainError } from '../lib/errors';
import { STARTERS, firstJobFor, starterChannels } from '../lib/starters';
import { BotFace, Icon, RosterMark } from './BotFace';

const STEPS = [
  {
    kicker: 'Question 1 of 6',
    title: 'What does your',
    accent: 'company do?',
    hint: 'One or two plain sentences. The hands read this before every answer, so they know the business.',
    label: 'What the company does',
    placeholder: 'For example: We design brands for small shops and handle their print.',
  },
  {
    kicker: 'Question 2 of 6',
    title: 'What do you want',
    accent: 'off your plate?',
    hint: 'Name the work you are tired of carrying. New hands get their duties from the positions you hire for, and they read this every morning.',
    label: 'What you want off your plate',
    placeholder: 'For example: Chasing late invoices, answering customer emails, posting on socials.',
  },
  {
    kicker: 'Question 3 of 6',
    title: 'What should we call',
    accent: 'the company?',
    hint: 'Roster creates a company folder with a local database inside. You own the folder. Model keys, messages, jobs and approvals all stay in it.',
    label: 'Company name',
    placeholder: 'For example: Acme Studio',
  },
  {
    kicker: 'Question 4 of 6',
    title: 'What should we call',
    accent: 'you?',
    hint: 'Hands use this name once in their instructions. You can change it later in Settings. Leave it blank and they will say “the owner”.',
    label: 'Your name (optional)',
    placeholder: 'For example: Alex Rivera',
  },
  {
    kicker: 'Question 5 of 6',
    title: 'Pick a local',
    accent: 'model.',
    hint: 'Roster asks for no account and no key. It checks Ollama on this machine and lists the models you already have. Leave it blank and pick one later in Settings.',
    label: 'Local model',
    placeholder: 'Pick a model',
  },
  {
    kicker: 'Step 6 of 6',
    title: 'Start with a company',
    accent: 'that already works.',
    hint: 'Pick one to finish. Each adds real hands, channels and open jobs you can change later. Or start empty and build your own.',
    label: 'Starter company',
    placeholder: '',
  },
];

export function Setup({
  positions,
  defaultDir,
  pointerError,
  onCreated,
}: {
  positions: PositionView[];
  defaultDir: string | null;
  pointerError: string | null;
  onCreated: (state: CompanyState) => void;
}) {
  const [step, setStep] = useState(0);
  const [does, setDoes] = useState('');
  const [offPlate, setOffPlate] = useState('');
  const [name, setName] = useState('');
  const [ownerName, setOwnerName] = useState('');
  const [folder, setFolder] = useState(defaultDir ?? '');
  const [folderTouched, setFolderTouched] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [ollama, setOllama] = useState<OllamaInfo | null>(null);
  const [chosenModel, setChosenModel] = useState('');
  const [ollamaBusy, setOllamaBusy] = useState(false);
  const fieldRef = useRef<HTMLTextAreaElement & HTMLInputElement>(null);

  const current = STEPS[step];
  const isStarterStep = step === STEPS.length - 1;
  const value = step === 0 ? does : step === 1 ? offPlate : step === 2 ? name : step === 3 ? ownerName : chosenModel;

  useEffect(() => {
    fieldRef.current?.focus();
  }, [step]);

  const checkOllama = () => {
    setOllamaBusy(true);
    api
      .ollamaModels!()
      .then((info) => {
        setOllama(info);
        if (info.models.length > 0 && !chosenModel) setChosenModel(info.models[0]);
      })
      .catch((err) => setOllama({ reachable: false, models: [], message: plainError(err, 'Could not check Ollama on this machine. You can still create the company and pick a model later in Settings.') }))
      .finally(() => setOllamaBusy(false));
  };

  useEffect(() => {
    if (step === 4 && !ollama && !ollamaBusy) checkOllama();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step]);

  // Keep the folder suggestion in step with the company name until the owner edits it.
  useEffect(() => {
    if (step !== 2 || folderTouched) return;
    let cancelled = false;
    api
      .defaultCompanyDir(name)
      .then((dir) => {
        if (!cancelled) setFolder(dir);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [name, step, folderTouched]);

  const setValue = (next: string) => {
    setError(null);
    if (step === 0) setDoes(next);
    else if (step === 1) setOffPlate(next);
    else if (step === 2) setName(next);
    else if (step === 3) setOwnerName(next);
    else setChosenModel(next);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || isStarterStep) return;
    if (step < 4) {
      if (step < 3 && !value.trim()) {
        setError(step === 0 ? 'Say what the company does.' : step === 1 ? 'Say what you want off your plate.' : 'Give the company a name.');
        return;
      }
      if (step === 3 && ownerName.trim().length > 60) {
        setError('Keep your name to 60 characters or fewer.');
        return;
      }
      setStep(step + 1);
      return;
    }
    setError(null);
    setStep(step + 1);
  };

  const finish = async (starter: string | null) => {
    if (busy) return;
    if (!folder.trim()) {
      setError('Choose a folder for the company.');
      return;
    }
    if (ownerName.trim().length > 60) {
      setError('Keep your name to 60 characters or fewer.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      let state = await api.createCompany({ folder: folder.trim(), name, does, offPlate, ownerName, starter });
      const model = chosenModel.trim();
      try {
        state = await api.saveSettings({
          baseUrl: 'http://127.0.0.1:11434/v1',
          model,
          apiKey: '',
          ownerName: ownerName.trim(),
          spendCapUsd: 5,
          priceInPerMtok: 0,
          priceOutPerMtok: 0,
        });
      } catch {
        // The company still opens with no model configured; Settings says what is missing.
      }
      onCreated(state);
    } catch (err) {
      setError(plainError(err, 'Could not create the company. Try again.'));
      setBusy(false);
    }
  };

  const back = () => {
    setError(null);
    setStep((s) => Math.max(0, s - 1));
  };

  return (
    <div className="setup">
      <header className="setup__top">
        <span className="brand">
          <RosterMark size={26} />
          <span className="brand__word">Roster</span>
        </span>
        <span className="eyebrow eyebrow--pill">
          <i className="eyebrow__dot" />
          First run · 6 short steps
        </span>
      </header>

      <main className={`setup__card${isStarterStep ? ' setup__card--starter' : ''}`}>
        <div className="setup__intro">
          <span className="eyebrow">{current.kicker}</span>
          <h1 className="setup__title">
            <span>{current.title}</span>
            <em>{current.accent}</em>
          </h1>
          <p className="setup__hint">{current.hint}</p>
        </div>

        <form className="setup__form" onSubmit={submit}>
          <div className="setup__progress" aria-hidden="true">
            {STEPS.map((s, index) => (
              <i key={s.kicker} className={index <= step ? 'is-on' : ''} />
            ))}
          </div>

          {step < 2 ? (
            <label className="field">
              <span className="field__label">{current.label}</span>
              <textarea
                ref={fieldRef}
                key={step}
                className="field__input field__input--area"
                value={value}
                onChange={(e) => setValue(e.target.value)}
                placeholder={current.placeholder}
                rows={3}
                maxLength={600}
                aria-invalid={Boolean(error)}
                aria-describedby={error ? 'setup-error' : undefined}
              />
            </label>
          ) : step === 2 ? (
            <>
              <label className="field">
                <span className="field__label">{current.label}</span>
                <input
                  ref={fieldRef}
                  key={step}
                  className="field__input"
                  value={name}
                  onChange={(e) => setValue(e.target.value)}
                  placeholder={current.placeholder}
                  maxLength={60}
                  autoComplete="off"
                  aria-invalid={Boolean(error) && !name.trim()}
                />
              </label>
              <label className="field">
                <span className="field__label">
                  <Icon name="folder" size={14} /> Company folder
                </span>
                <input
                  className="field__input field__input--mono"
                  value={folder}
                  onChange={(e) => {
                    setFolder(e.target.value);
                    setFolderTouched(true);
                    setError(null);
                  }}
                  placeholder="C:\\Users\\you\\Documents\\Roster\\Acme Studio"
                  spellCheck={false}
                  autoComplete="off"
                />
                <span className="field__help">Roster puts roster.db inside this folder. Nothing is uploaded anywhere.</span>
              </label>
            </>
          ) : step === 3 ? (
            <label className="field">
              <span className="field__label">{current.label}</span>
              <input
                ref={fieldRef}
                key={step}
                className="field__input"
                value={ownerName}
                onChange={(e) => setValue(e.target.value)}
                placeholder={current.placeholder}
                maxLength={60}
                autoComplete="off"
              />
              <span className="field__help">The hands call you this once, then say “the owner”. Company name: {name.trim() || 'your company'}.</span>
            </label>
          ) : step === 4 ? (
            <div className="setup__ollama">
              <div className="settings__allow-head">
                <strong>Ollama on this machine</strong>
                <button type="button" className="btn btn--light btn--small" disabled={ollamaBusy} onClick={() => checkOllama()}>
                  <Icon name="refresh" size={12} /> {ollamaBusy ? 'Checking…' : 'Check again'}
                </button>
              </div>
              <p className="field__help">
                {ollama?.message ?? 'Checking http://127.0.0.1:11434 on this machine…'}
              </p>
              {ollama && ollama.models.length > 0 ? (
                <label className="field">
                  <span className="field__label">{current.label}</span>
                  <select className="field__input" value={chosenModel} onChange={(e) => { setChosenModel(e.target.value); setError(null); }}>
                    <option value="">No model yet (pick one later in Settings)</option>
                    {ollama.models.map((m) => (
                      <option key={m} value={m}>{m}</option>
                    ))}
                  </select>
                  <span className="field__help">Model calls go only from this machine to Ollama at 127.0.0.1:11434. No account and no key.</span>
                </label>
              ) : (
                <p className="form-note form-note--warn" role="status">
                  <Icon name="alert" size={14} /> You can still create the company now. Roster opens fine and says what is missing.
                </p>
              )}
            </div>
          ) : (
            <div className="setup__starter">
              <div className="starter-cards">
                {STARTERS.map((starter) => (
                  <button
                    key={starter.id}
                    type="button"
                    className="starter-card"
                    disabled={busy}
                    onClick={() => void finish(starter.id)}
                    aria-label={`Start with ${starter.name}`}
                  >
                    <span className="starter-card__top">
                      <strong>{starter.name}</strong>
                      <span>{starter.hands.length} hands · {starter.jobs.length} jobs</span>
                    </span>
                    <span className="starter-card__line">{starter.line}</span>
                    <span className="starter-card__label">Hands and first job</span>
                    <span className="starter-card__hands">
                      {starter.hands.map((hand) => {
                        const job = firstJobFor(starter, hand.name);
                        return (
                          <span key={hand.name} className="starter-card__hand">
                            <span className="starter-card__hand-top"><strong>{hand.name}</strong> · {hand.title}</span>
                            <span className="starter-card__job">{job?.title ?? 'Open job'}</span>
                          </span>
                        );
                      })}
                    </span>
                    <span className="starter-card__channels">
                      Channels: {starterChannels(starter).map((channel) => `# ${channel}`).join(', ')}
                    </span>
                    <span className="starter-card__cta">
                      {busy ? 'Creating the company…' : `Start with ${starter.name}`} <Icon name="arrow" size={14} />
                    </span>
                  </button>
                ))}
              </div>
              <div className="starter-empty-row">
                <button type="button" className="starter-empty" disabled={busy} onClick={() => void finish(null)}>
                  Start empty
                </button>
                <span>No hands or jobs yet. You can hire and add jobs yourself.</span>
              </div>
            </div>
          )}

          {pointerError && !error ? (
            <p className="form-note form-note--warn" role="status">
              <Icon name="alert" size={14} /> {pointerError}
            </p>
          ) : null}
          {error ? (
            <p className="form-note form-note--error" id="setup-error" role="alert">
              <Icon name="alert" size={14} /> {error}
            </p>
          ) : null}

          <div className="setup__actions">
            {step > 0 ? (
              <button type="button" className="btn btn--ghost" onClick={back} disabled={busy}>
                Back
              </button>
            ) : (
              <span />
            )}
            {isStarterStep ? (
              <span className="setup__actions-note">Pick one card above, or start empty.</span>
            ) : (
              <button type="submit" className="btn btn--dark btn--lg" disabled={busy || (step < 3 && !value.trim())}>
                {busy ? 'Creating the company…' : (
                  <>
                    Continue <Icon name="arrow" size={16} />
                  </>
                )}
              </button>
            )}
          </div>
        </form>

        <div className="setup__faces" aria-hidden="true" style={isStarterStep ? { display: 'none' } : undefined}>
          {positions.map((p, index) => (
            <span key={p.id} className="setup__face" style={{ animationDelay: `${index * 0.35}s` }}>
              <BotFace bot={{ name: p.title, tone: p.tone, variant: p.variant }} size={44} live seed={`setup-${p.id}`} />
              <small>{p.title}</small>
            </span>
          ))}
        </div>
      </main>

      <footer className="setup__foot">
        <span>Three starter companies or start empty · local Ollama by default · your folder, your company</span>
        <span className="setup__foot-dot" />
        <span>v{__APP_VERSION__}</span>
      </footer>
    </div>
  );
}
