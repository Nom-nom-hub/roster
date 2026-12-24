import { useEffect, useRef, useState, type FormEvent } from 'react';
import type { CompanyState, PositionView } from '../types';
import { api } from '../lib/api';
import { BotFace, Icon, RosterMark } from './BotFace';

const STEPS = [
  {
    kicker: 'Question 1 of 4',
    title: 'What does your',
    accent: 'company do?',
    hint: 'One or two plain sentences. The hands read this before every answer, so they know the business.',
    label: 'What the company does',
    placeholder: 'For example: We design brands for small shops and handle their print.',
  },
  {
    kicker: 'Question 2 of 4',
    title: 'What do you want',
    accent: 'off your plate?',
    hint: 'Name the work you are tired of carrying. New hands get their duties from the positions you hire for, and they read this every morning.',
    label: 'What you want off your plate',
    placeholder: 'For example: Chasing late invoices, answering customer emails, posting on socials.',
  },
  {
    kicker: 'Question 3 of 4',
    title: 'What should we call',
    accent: 'the company?',
    hint: 'Roster creates a company folder with a local database inside. You own the folder. Model keys, messages, jobs and approvals all stay in it.',
    label: 'Company name',
    placeholder: 'For example: Acme Studio',
  },
  {
    kicker: 'Question 4 of 4',
    title: 'What should we call',
    accent: 'you?',
    hint: 'Hands use this name once in their instructions. You can change it later in Settings. Leave it blank and they will say “the owner”.',
    label: 'Your name (optional)',
    placeholder: 'For example: Alex Rivera',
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
  const fieldRef = useRef<HTMLTextAreaElement & HTMLInputElement>(null);

  const current = STEPS[step];
  const value = step === 0 ? does : step === 1 ? offPlate : step === 2 ? name : ownerName;

  useEffect(() => {
    fieldRef.current?.focus();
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
    else setOwnerName(next);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const trimmed = value.trim();
    if (step < 3 && !trimmed) {
      setError(step === 0 ? 'Say what the company does.' : step === 1 ? 'Say what you want off your plate.' : 'Give the company a name.');
      return;
    }
    if (step < 3) {
      setStep(step + 1);
      return;
    }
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
      const state = await api.createCompany({ folder: folder.trim(), name, does, offPlate, ownerName });
      onCreated(state);
    } catch (err) {
      setError(String(err));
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
          First run · 4 short questions
        </span>
      </header>

      <main className="setup__card">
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
          ) : (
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
            <button type="submit" className="btn btn--dark btn--lg" disabled={busy || (step < 3 && !value.trim())}>
              {busy ? 'Creating the company…' : step < 3 ? (
                <>
                  Continue <Icon name="arrow" size={16} />
                </>
              ) : (
                'Create the company'
              )}
            </button>
          </div>
        </form>

        <div className="setup__faces" aria-hidden="true">
          {positions.map((p, index) => (
            <span key={p.id} className="setup__face" style={{ animationDelay: `${index * 0.35}s` }}>
              <BotFace bot={{ name: p.title, tone: p.tone, variant: p.variant }} size={44} live seed={`setup-${p.id}`} />
              <small>{p.title}</small>
            </span>
          ))}
        </div>
      </main>

      <footer className="setup__foot">
        <span>Six positions to hire from · your key, your folder, your company</span>
        <span className="setup__foot-dot" />
        <span>v{__APP_VERSION__}</span>
      </footer>
    </div>
  );
}
