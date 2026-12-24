import { useState, type FormEvent } from 'react';
import type { CompanyState, PositionView } from '../types';
import { api } from '../lib/api';
import { TOOL_LABEL } from '../lib/format';
import { BotFace, Icon } from './BotFace';
import { Modal } from './Modal';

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

  const selected = positions.find((p) => p.id === positionId);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (!selected) {
      setError('Pick a position first.');
      return;
    }
    if (!name.trim()) {
      setError('Give the hand a name.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const next = await api.hireHand(name, selected.id, model);
      const hired = [...next.hands].reverse().find((h) => h.name === name.trim() && h.position === selected.id);
      onState(next);
      if (hired) onHired(hired.id, hired.name, hired.title);
      onClose();
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  };

  return (
    <Modal
      title="Hire a hand"
      subtitle={
        state.hands.length === 0
          ? 'Pick a position, give it a name, and it joins the rail with a face and its own channel.'
          : `${state.hands.length} ${state.hands.length === 1 ? 'hand' : 'hands'} on the team. Every hand gets duties, tools, sign-off rules and a model setting.`
      }
      onClose={onClose}
      wide
    >
      <form className="hire" onSubmit={submit}>
        <fieldset className="hire__positions">
          <legend className="field__label">1 · Pick a position</legend>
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
          </div>
        </fieldset>

        {selected ? (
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
              placeholder={selected ? `For example: ${selected.id === 'finance' ? 'Theo Park' : selected.id === 'chief-of-staff' ? 'Mara Chen' : 'June Alvarez'}` : 'Pick a position first'}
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
          <p className="form-note form-note--error" role="alert">
            <Icon name="alert" size={14} /> {error}
          </p>
        ) : null}

        <div className="modal__actions">
          <button type="button" className="btn btn--ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="submit" className="btn btn--dark" disabled={busy || !selected || !name.trim()}>
            {busy ? 'Hiring…' : selected ? `Hire as ${selected.title}` : 'Hire'}
          </button>
        </div>
      </form>
    </Modal>
  );
}
