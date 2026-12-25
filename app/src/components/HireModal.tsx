import { useState, type FormEvent } from 'react';
import type { CompanyState, PositionView, Tone } from '../types';
import { api } from '../lib/api';
import { plainError } from '../lib/errors';
import { ALL_TOOLS, TONE_OPTIONS, TOOL_LABEL } from '../lib/format';
import { BotFace, Icon } from './BotFace';
import { Modal } from './Modal';

const CUSTOM = 'custom';

export function HireModal({
  positions,
  state,
  onClose,
  onState,
  onHired,
}: {
  positions: PositionView[];
  state: CompanyState;
  onClose: () => void;
  onState: (state: CompanyState) => void;
  onHired: (handId: number, handName: string, title: string) => void;
}) {
  const [positionId, setPositionId] = useState<string>(state.hands.length === 0 ? 'chief-of-staff' : '');
  const [name, setName] = useState('');
  const [model, setModel] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Custom role fields
  const [customTitle, setCustomTitle] = useState('');
  const [customDept, setCustomDept] = useState('');
  const [customDuties, setCustomDuties] = useState('');
  const [customTone, setCustomTone] = useState<Tone>('blue');
  const [customTools, setCustomTools] = useState<string[]>([...ALL_TOOLS]);

  const selected = positions.find((p) => p.id === positionId);
  const isCustom = positionId === CUSTOM;

  const toggleTool = (tool: string) => {
    setCustomTools((list) => (list.includes(tool) ? list.filter((t) => t !== tool) : [...list, tool]));
    setError(null);
  };

  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (busy) return;
    if (!isCustom && !selected) {
      setError('Pick a position first.');
      return;
    }
    if (isCustom && !customTitle.trim()) {
      setError('Give the custom role a title, for example Developer or QA.');
      return;
    }
    if (isCustom && customTools.length === 0) {
      setError('Pick at least one tool for the custom role.');
      return;
    }
    if (!name.trim()) {
      setError('Give the hand a name.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const duties = customDuties
        .split('\n')
        .map((line) => line.trim())
        .filter(Boolean);
      const next = isCustom
        ? await api.hireHand(name, '', model, {
            title: customTitle.trim(),
            dept: customDept.trim() || 'Team',
            duties,
            tone: customTone,
            tools: customTools,
          })
        : await api.hireHand(name, selected!.id, model, null);
      const hired = [...next.hands].reverse().find((h) => h.name === name.trim());
      onState(next);
      if (hired) onHired(hired.id, hired.name, hired.title);
      onClose();
    } catch (err) {
      setError(plainError(err));
      setBusy(false);
    }
  };

  const hireLabel = isCustom ? `Hire as ${customTitle.trim() || 'custom role'}` : selected ? `Hire as ${selected.title}` : 'Hire';

  return (
    <Modal
      title="Hire a hand"
      subtitle={
        state.hands.length === 0
          ? 'Pick a position or make a custom role, give it a name, and it joins the rail with a face and its own channel.'
          : `${state.hands.length} ${state.hands.length === 1 ? 'hand' : 'hands'} on the team. Pick a quick position or build any role your company needs.`
      }
      onClose={onClose}
      wide
    >
      <form className="hire" onSubmit={submit}>
        <fieldset className="hire__positions">
          <legend className="field__label">1 · Pick a position or make a custom role</legend>
          <div className="position-grid" role="radiogroup" aria-label="Position">
            {positions.map((p) => {
              const active = p.id === positionId;
              return (
                <button
                  key={p.id}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  className={`position-card ${active ? 'is-selected' : ''}`}
                  onClick={() => {
                    setPositionId(p.id);
                    setError(null);
                  }}
                >
                  <BotFace bot={{ name: p.title, tone: p.tone, variant: p.variant }} size={34} live seed={`hire-${p.id}`} />
                  <span>
                    <strong>{p.title}</strong>
                    <small>{p.dept}</small>
                  </span>
                  {active ? (
                    <span className="position-card__tick" aria-hidden="true">
                      <Icon name="check" size={12} strokeWidth={2.4} />
                    </span>
                  ) : null}
                </button>
              );
            })}
            <button
              type="button"
              role="radio"
              aria-checked={isCustom}
              className={`position-card position-card--custom ${isCustom ? 'is-selected' : ''}`}
              onClick={() => {
                setPositionId(CUSTOM);
                setError(null);
              }}
            >
              <BotFace bot={{ name: customTitle || 'Custom role', tone: customTone, variant: 0 }} size={34} live seed="hire-custom" />
              <span>
                <strong>Custom role</strong>
                <small>Developer, QA, Designer…</small>
              </span>
              {isCustom ? (
                <span className="position-card__tick" aria-hidden="true">
                  <Icon name="check" size={12} strokeWidth={2.4} />
                </span>
              ) : null}
            </button>
          </div>
        </fieldset>

        {isCustom ? (
          <div className="hire__custom">
            <div className="hire__fields">
              <label className="field">
                <span className="field__label">Role title</span>
                <input
                  className="field__input"
                  value={customTitle}
                  onChange={(e) => {
                    setCustomTitle(e.target.value);
                    setError(null);
                  }}
                  placeholder="For example: Developer"
                  maxLength={64}
                  autoComplete="off"
                />
              </label>
              <label className="field">
                <span className="field__label">Department</span>
                <input
                  className="field__input"
                  value={customDept}
                  onChange={(e) => {
                    setCustomDept(e.target.value);
                    setError(null);
                  }}
                  placeholder="For example: Engineering"
                  maxLength={40}
                  autoComplete="off"
                />
              </label>
            </div>
            <label className="field">
              <span className="field__label">Duties (one per line)</span>
              <textarea
                className="field__input field__input--area"
                value={customDuties}
                onChange={(e) => {
                  setCustomDuties(e.target.value);
                  setError(null);
                }}
                placeholder={'Build and ship the desktop app.\nFix bugs the team finds.'}
                rows={2}
                maxLength={700}
              />
              <span className="field__help">Short and real. The candidate interview uses these duties.</span>
            </label>
            <div className="hire__custom-row">
              <div>
                <span className="field__label">Colour</span>
                <div className="tone-picker" role="radiogroup" aria-label="Role colour">
                  {TONE_OPTIONS.map((t) => {
                    const active = customTone === t.id;
                    return (
                      <button
                        key={t.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        aria-label={`${t.label} colour`}
                        title={t.label}
                        className={`tone-swatch tone-${t.id} ${active ? 'is-selected' : ''}`}
                        onClick={() => setCustomTone(t.id)}
                      >
                        <BotFace bot={{ name: t.label, tone: t.id, variant: 0 }} size={22} seed={`tone-${t.id}`} />
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>
            <div>
              <span className="field__label">Tool set on its record</span>
              <div className="tool-picker" role="group" aria-label="Tools for the custom role">
                {ALL_TOOLS.map((tool) => {
                  const active = customTools.includes(tool);
                  return (
                    <button
                      key={tool}
                      type="button"
                      className={`tool-toggle ${active ? 'is-on' : ''}`}
                      aria-pressed={active}
                      onClick={() => toggleTool(tool)}
                    >
                      {active ? <Icon name="check" size={11} strokeWidth={2.4} /> : null}
                      {TOOL_LABEL[tool] ?? tool}
                    </button>
                  );
                })}
              </div>
            </div>
          </div>
        ) : selected ? (
          <div className="hire__record">
            <div className="hire__record-col">
              <span className="field__label">Duties</span>
              <ul>
                {selected.duties.map((d) => (
                  <li key={d}>{d}</li>
                ))}
              </ul>
            </div>
            <div className="hire__record-col">
              <span className="field__label">Tools on its record</span>
              <div className="chip-row">
                {selected.tools.map((t) => (
                  <span className="chip" key={t}>
                    {TOOL_LABEL[t] ?? t}
                  </span>
                ))}
              </div>
              <span className="field__label field__label--space">Sign-off rules</span>
              <ul>
                {selected.signoff.map((s) => (
                  <li key={s}>{s}</li>
                ))}
              </ul>
            </div>
          </div>
        ) : null}

        <div className="hire__fields">
          <label className="field">
            <span className="field__label">2 · Name the hand</span>
            <input
              className="field__input"
              value={name}
              onChange={(e) => {
                setName(e.target.value);
                setError(null);
              }}
              placeholder={isCustom ? 'For example: Sam Rivera' : selected ? `For example: ${selected.id === 'finance' ? 'Theo Park' : selected.id === 'chief-of-staff' ? 'Mara Chen' : 'June Alvarez'}` : 'Pick a role first'}
              maxLength={32}
              autoComplete="off"
              aria-invalid={Boolean(error) && !name.trim()}
            />
          </label>
          <label className="field">
            <span className="field__label">3 · Model (optional)</span>
            <input
              className="field__input field__input--mono"
              value={model}
              onChange={(e) => setModel(e.target.value)}
              placeholder={`Company default · ${state.settings.model}`}
              spellCheck={false}
              autoComplete="off"
            />
            <span className="field__help">Leave empty to use the company model from Settings.</span>
          </label>
        </div>

        {error ? (
          <div className="settings__error">
            <p className="form-note form-note--error" role="alert">
              <Icon name="alert" size={14} /> {error}
            </p>
            <button type="button" className="btn btn--light btn--small" onClick={() => void submit()} disabled={busy}>
              Retry
            </button>
          </div>
        ) : null}

        <div className="modal__actions">
          <button type="button" className="btn btn--ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button
            type="submit"
            className="btn btn--dark"
            disabled={busy || (!isCustom && !selected) || (isCustom && (!customTitle.trim() || customTools.length === 0)) || !name.trim()}
          >
            {busy ? 'Hiring…' : hireLabel}
          </button>
        </div>
      </form>
    </Modal>
  );
}
