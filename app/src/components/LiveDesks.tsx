import { useEffect, useState } from 'react';
import type { LiveDeskItem } from '../lib/liveDesks';
import { api } from '../lib/api';
import { BotFace, Icon } from './BotFace';

function LiveDeskScreen({ item }: { item: LiveDeskItem }) {
  const [src, setSrc] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const path = item.screenshot;
  const working = item.status === 'working';

  useEffect(() => {
    let alive = true;
    if (!path) {
      setSrc(null);
      setFailed(false);
      return () => {
        alive = false;
      };
    }
    const load = () => {
      api
        .readScreenshot(item.hand.id, path)
        .then((data) => {
          if (!alive) return;
          setSrc(data);
          setFailed(false);
        })
        .catch(() => {
          if (!alive) return;
          setSrc(null);
          setFailed(true);
        });
    };
    void load();
    if (!working) {
      return () => {
        alive = false;
      };
    }
    const timer = window.setInterval(load, 2500);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [item.hand.id, path, working]);

  return (
    <div className={`live-desk-screen ${src ? 'has-shot' : 'is-empty'}`}>
      {src ? (
        <img src={src} alt={`${item.hand.name}'s latest machine screen`} />
      ) : (
        <div className="live-desk-screen__empty">
          <span className="live-desk-screen__name">{item.hand.name}</span>
          <small>{failed ? 'Screen could not be read' : 'No screenshot yet'}</small>
        </div>
      )}
    </div>
  );
}

export function LiveDesks({
  items,
  open,
  onOpenMachine,
  onReviewApproval,
  onRefresh,
}: {
  items: LiveDeskItem[];
  open: boolean;
  onOpenMachine: (handId: number) => void;
  onReviewApproval: (approvalId: number) => void;
  onRefresh: () => void;
}) {
  const count = items.length;
  const workingCount = items.filter((item) => item.status === 'working').length;

  useEffect(() => {
    if (!open || items.length === 0) return;
    const timer = window.setInterval(() => onRefresh(), 3000);
    return () => window.clearInterval(timer);
  }, [open, items.length, onRefresh]);

  if (!open) return null;

  return (
    <section className="live-desks" aria-label="Live desks">
      <div className="side-head live-desks__head">
        <strong>Live desks</strong>
        <span className={`live-pill ${workingCount === 0 ? 'live-pill--quiet' : ''}`}>
          <span className="live-pill__dot" aria-hidden="true" />
          {workingCount} working · {count} {count === 1 ? 'hand' : 'hands'}
        </span>
      </div>
      {count === 0 ? (
        <p className="side-empty live-desks__empty">
          No hands yet. Hire a hand, and its desk shows here with its real state and the job it holds.
        </p>
      ) : (
        <div className="live-desks__grid">
          {items.map((item) => (
            <article className="live-desk-tile" key={item.hand.id}>
              <button
                type="button"
                className="live-desk-tile__open"
                onClick={() => onOpenMachine(item.hand.id)}
                aria-label={`Open ${item.hand.name}'s machine page`}
              >
                <span className="live-desk-tile__head">
                  <BotFace
                    bot={{ name: item.hand.name, tone: item.hand.tone, variant: item.hand.variant }}
                    size={22}
                    live={item.status !== 'quiet'}
                    state={item.status === 'working' ? 'working' : item.status === 'waiting' ? 'thinking' : 'idle'}
                  />
                  <span className="live-desk-tile__who">
                    <strong>{item.hand.name}</strong>
                    <small title={`${item.hand.title}${item.hand.dept ? ` · ${item.hand.dept}` : ''}`}>
                      {item.hand.title}
                    </small>
                  </span>
                  <span
                    className={`live-status-dot live-status-dot--${item.status}`}
                    title={item.statusLabel}
                    aria-label={item.statusLabel}
                  />
                </span>
                <LiveDeskScreen item={item} />
                <span className="live-desk-tile__foot" title={`${item.statusLabel} · ${item.jobLine}`}>
                  <b>{item.statusLabel}</b> · {item.jobLine}
                </span>
              </button>
              {item.approval ? (
                <div className="live-desk-approval" role="group" aria-label={`Waiting approval for ${item.hand.name}`}>
                  <span className="approval-card__label">
                    <Icon name="lock" size={12} /> Waiting approval
                  </span>
                  <strong title={item.approval.title}>{item.approval.title}</strong>
                  <button
                    type="button"
                    className="btn btn--dark btn--small live-desk-approval__btn"
                    onClick={() => onReviewApproval(item.approval!.id)}
                  >
                    Review
                  </button>
                </div>
              ) : null}
            </article>
          ))}
        </div>
      )}
    </section>
  );
}
