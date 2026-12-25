import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { AuditEntry, Bootstrap, ChatError, ChatEvent, CompanyState, Draft, FaceState, SiteRequest, UpdateInfo } from './types';
import { api, inTauri } from './lib/api';
import { liveDeskItems } from './lib/liveDesks';
import { makeId } from './lib/format';
import { plainError } from './lib/errors';
import { Setup } from './components/Setup';
import { Sidebar } from './components/Sidebar';
import { Chat, type ActiveRequest } from './components/Chat';
import { Board } from './components/Board';
import { SidePanel } from './components/SidePanel';
import { Audit } from './components/Audit';
import { Records, recordsTabForRefKind, type RecordsFocus } from './components/Records';
import { Workspace } from './components/Workspace';
import { OrgChart } from './components/OrgChart';
import { Machines } from './components/Machines';
import { WhatThisBuildDoes } from './components/WhatThisBuildDoes';
import { HireModal } from './components/HireModal';
import { SettingsModal } from './components/SettingsModal';
import { UpdateModal } from './components/UpdateModal';
import { Icon, RosterMark } from './components/BotFace';
import { ViewBoundary } from './components/States';

interface Toast {
  id: string;
  kind: 'ok' | 'info' | 'error';
  text: string;
}

export default function App() {
  const [boot, setBoot] = useState<Bootstrap | null>(null);
  const [bootError, setBootError] = useState<string | null>(null);
  const [state, setState] = useState<CompanyState | null>(null);
  const [view, setView] = useState<'chat' | 'board' | 'audit' | 'records' | 'workspace' | 'org' | 'machines' | 'build'>('chat');
  const [workspaceHandId, setWorkspaceHandId] = useState<number | null>(null);
  const [recordsFocus, setRecordsFocus] = useState<RecordsFocus | null>(null);
  const [channel, setChannel] = useState('general');
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [errors, setErrors] = useState<ChatError[]>([]);
  const [siteRequests, setSiteRequests] = useState<SiteRequest[]>([]);
  const [activeRequests, setActiveRequests] = useState<ActiveRequest[]>([]);
  const [update, setUpdate] = useState<UpdateInfo | null>({
    status: 'current',
    currentVersion: __APP_VERSION__,
    latestVersion: null,
    url: null,
    message: 'Checking GitHub Releases for a newer version.',
  });
  const [serviceLine, setServiceLine] = useState<string | null>(null);
  const prevServiceRunning = useRef<boolean | null>(null);
  const [updateOpen, setUpdateOpen] = useState(false);
  const [modal, setModal] = useState<null | 'hire' | 'settings'>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [newHandId, setNewHandId] = useState<number | null>(null);
  const [focusJobId, setFocusJobId] = useState<number | null>(null);
  const [focusApprovalId, setFocusApprovalId] = useState<number | null>(null);
  const [machineFocusId, setMachineFocusId] = useState<number | null>(null);
  // The live desks panel is open on wide windows, hidden below 1100px until
  // the toggle is pressed.
  const [narrowWindow, setNarrowWindow] = useState(
    () => typeof window !== 'undefined' && window.matchMedia('(max-width: 1099px)').matches,
  );
  const [liveChoice, setLiveChoice] = useState<boolean | null>(null);

  const channelRef = useRef(channel);
  channelRef.current = channel;
  const requestChannel = useRef(new Map<string, string>());
  const requestText = useRef(new Map<string, string>());
  const viewRef = useRef(view);
  viewRef.current = view;

  const notify = useCallback((kind: Toast['kind'], text: string) => {
    const id = makeId();
    setToasts((list) => [...list.slice(-2), { id, kind, text }]);
    window.setTimeout(() => {
      setToasts((list) => list.filter((t) => t.id !== id));
    }, kind === 'error' ? 7000 : 4200);
  }, []);

  const load = useCallback(async () => {
    setBootError(null);
    try {
      const data = await api.bootstrap();
      setBoot(data);
      setState(data.state);
    } catch (err) {
      setBootError(plainError(err, 'Roster could not open your company. Try again.'));
    }
  }, []);

  useEffect(() => {
    if (typeof window === 'undefined') return;
    const media = window.matchMedia('(max-width: 1099px)');
    const onChange = () => {
      setNarrowWindow(media.matches);
      setLiveChoice(null);
    };
    onChange();
    media.addEventListener('change', onChange);
    return () => media.removeEventListener('change', onChange);
  }, []);

  // Open the company on startup. Nothing calls out to the internet here.
  useEffect(() => {
    void load();
  }, [load]);

  // Startup and every six hours: check GitHub Releases for a newer version.
  useEffect(() => {
    let alive = true;
    const check = () => {
      api
        .checkUpdate()
        .then((info) => {
          if (alive) setUpdate(info);
        })
        .catch((err) => {
          if (alive) {
            setUpdate({
              status: 'error',
              currentVersion: __APP_VERSION__,
              latestVersion: null,
              url: null,
              message: `Update check failed: ${plainError(err)}`,
            });
          }
        });
    };
    check();
    const timer = window.setInterval(check, 6 * 60 * 60 * 1000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, []);

  // Watch the local service. If it crashes while the window is open, restart it
  // once and say so in one plain line. A stop from Settings stays stopped.
  const hasCompany = Boolean(state);
  useEffect(() => {
    if (!hasCompany) return;
    let alive = true;
    const check = async () => {
      try {
        const health = await api.serviceHealth!();
        if (!alive) return;
        const was = prevServiceRunning.current;
        prevServiceRunning.current = health.running;
        if (health.running) {
          setServiceLine(null);
          return;
        }
        const manual = window.sessionStorage.getItem('roster-service-manual-stop') === '1';
        if (manual) {
          setServiceLine('The local service is stopped. Press Start in Settings to run it again.');
          return;
        }
        if (was === true) {
          try {
            await api.restartService!();
            if (!alive) return;
            prevServiceRunning.current = true;
            setServiceLine('The local service stopped. I restarted it.');
            notify('info', 'The local service stopped. I restarted it.');
          } catch (err) {
            if (alive) setServiceLine(`The local service is not running. ${plainError(err)}`);
          }
        } else {
          setServiceLine(`The local service is not running. ${plainError(health.message)}`);
        }
      } catch (err) {
        if (alive) setServiceLine(`The local service is not running. ${plainError(err)}`);
      }
    };
    void check();
    const timer = window.setInterval(check, 5000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [hasCompany, notify]);

  const refresh = useCallback(async () => {
    try {
      const next = await api.loadState();
      setState(next);
    } catch {
      /* a refresh after a failed action is not worth an error bubble */
    }
  }, []);

  // One event stream from the Rust engine for every channel and hand.
  useEffect(() => {
    const onEvent = (event: ChatEvent) => {
      switch (event.type) {
        case 'message':
          setState((prev) => {
            if (!prev || prev.messages.some((m) => m.id === event.message.id)) return prev;
            return { ...prev, messages: [...prev.messages, event.message] };
          });
          break;
        case 'turnStart': {
          const ch = requestChannel.current.get(event.requestId) ?? channelRef.current;
          setDrafts((list) => [
            ...list.filter((d) => !(d.requestId === event.requestId && d.handId === event.handId)),
            { requestId: event.requestId, handId: event.handId, handName: event.handName, channel: ch, text: '', tools: [] as Draft['tools'], stillThinking: false },
          ]);
          break;
        }
        case 'queued': {
          const ch = requestChannel.current.get(event.requestId) ?? channelRef.current;
          setDrafts((list) => [
            ...list.filter((d) => !(d.requestId === event.requestId && d.handId === event.handId)),
            { requestId: event.requestId, handId: event.handId, handName: event.handName, channel: ch, text: '', tools: [] as Draft['tools'], stillThinking: false, queued: true },
          ]);
          break;
        }
        case 'delta':
          setDrafts((list) =>
            list.map((d) =>
              d.requestId === event.requestId && d.handId === event.handId ? { ...d, text: d.text + event.text } : d,
            ),
          );
          break;
        case 'tool':
          setDrafts((list) =>
            list.map((d) =>
              d.requestId === event.requestId && d.handName === event.handName
                ? {
                    ...d,
                    tools: [
                      ...d.tools,
                      { kind: event.kind, id: event.targetId, label: event.label || event.summary, path: event.path ?? null, size: event.size ?? null },
                    ],
                  }
                : d,
            ),
          );
          break;
        case 'siteRequest':
          setSiteRequests((list) =>
            list.some((r) => r.requestId === event.requestId)
              ? list
              : [...list, { requestId: event.requestId, handId: event.handId, handName: event.handName, host: event.host, url: event.url, channel: event.channel }],
          );
          break;
        case 'stillThinking':
          setDrafts((list) =>
            list.map((d) =>
              d.requestId === event.requestId && d.handId === event.handId ? { ...d, stillThinking: true } : d,
            ),
          );
          break;
        case 'turnEnd':
          setDrafts((list) => list.filter((d) => !(d.requestId === event.requestId && d.handId === event.handId)));
          break;
        case 'refresh':
          void refresh();
          break;
        case 'stopped': {
          const ch = requestChannel.current.get(event.requestId) ?? channelRef.current;
          setDrafts((list) => list.filter((d) => d.requestId !== event.requestId));
          setActiveRequests((list) => list.filter((r) => r.id !== event.requestId));
          requestChannel.current.delete(event.requestId);
          notify('info', 'Stopped. What the hand wrote so far is kept.');
          void refresh();
          void ch;
          break;
        }
        case 'error': {
          const ch = requestChannel.current.get(event.requestId) ?? channelRef.current;
          const failedText = requestText.current.get(event.requestId);
          requestText.current.delete(event.requestId);
          const entry: ChatError = { id: makeId(), channel: ch, message: event.message, at: Date.now(), text: failedText };
          setErrors((list) => [...list.slice(-5), entry]);
          notify('error', event.message);
          if (viewRef.current !== 'chat' || channelRef.current !== ch) {
            // The message stays in the channel feed even when the owner is elsewhere.
          }
          break;
        }
        case 'done':
          requestText.current.delete(event.requestId);
          setDrafts((list) => list.filter((d) => d.requestId !== event.requestId));
          setActiveRequests((list) => list.filter((r) => r.id !== event.requestId));
          requestChannel.current.delete(event.requestId);
          void refresh();
          break;
      }
    };
    return api.onChatEvent(onEvent);
  }, [notify, refresh]);

  // Live playbook progress: the running step and the page it is on.
  useEffect(() => {
    return api.onPlaybookEvent((run) => {
      setState((prev) => {
        if (!prev) return prev;
        const runs = prev.playbookRuns ?? [];
        const exists = runs.some((r) => r.id === run.id);
        return {
          ...prev,
          playbookRuns: exists ? runs.map((r) => (r.id === run.id ? run : r)) : [run, ...runs],
        };
      });
    });
  }, []);

  // While the app is open, check the job schedules once a minute.
  useEffect(() => {
    if (!inTauri || !state) return;
    const timer = window.setInterval(() => {
      api
        .tickSchedules()
        .then((next) => {
          if (next.playbookRuns && next.playbookRuns.length !== (state.playbookRuns?.length ?? 0)) setState(next);
        })
        .catch(() => undefined);
    }, 60 * 1000);
    return () => window.clearInterval(timer);
  }, [state]);

  // Glow a fresh hire in the rail for a moment.
  useEffect(() => {
    if (newHandId === null) return;
    const timer = window.setTimeout(() => setNewHandId(null), 2600);
    return () => window.clearTimeout(timer);
  }, [newHandId]);

  const handStates = useMemo(() => {
    const map: Record<number, FaceState> = {};
    for (const draft of drafts) {
      map[draft.handId] = draft.text ? 'working' : 'thinking';
    }
    return map;
  }, [drafts]);
  void handStates;

  const liveDesks = useMemo(() => (state ? liveDeskItems(state, drafts) : []), [state, drafts]);
  const liveDesksOpen = liveChoice ?? !narrowWindow;

  const sendMessage = (text: string, recipients?: number[]) => {
    if (!state || !text.trim()) return;
    const requestId = makeId();
    const ch = channel;
    requestChannel.current.set(requestId, ch);
    requestText.current.set(requestId, text);
    setActiveRequests((list) => [...list, { id: requestId, channel: ch }]);
    api.sendMessage(requestId, ch, text, recipients).catch((err) => {
      const message = plainError(err);
      requestText.current.delete(requestId);
      setErrors((list) => [...list, { id: makeId(), channel: ch, message, at: Date.now(), text }]);
      notify('error', message);
      setActiveRequests((list) => list.filter((r) => r.id !== requestId));
      requestChannel.current.delete(requestId);
    });
  };

  const stop = (stopChannel: string) => {
    const targets = activeRequests.filter((r) => r.channel === stopChannel);
    for (const target of targets) {
      api.stopChat(target.id).catch((err) => notify('error', plainError(err)));
    }
  };

  const openChat = () => {
    setView('chat');
    setChannel('general');
  };

  const openHandbook = () => {
    setView('chat');
    window.setTimeout(() => {
      document.getElementById('handbook-section')?.scrollIntoView({ block: 'start', behavior: 'smooth' });
    }, 60);
  };

  const openHand = (handId: number) => {
    setNewHandId(handId);
    setView('chat');
    setChannel(`hand-${handId}`);
  };

  const openWorkspace = (handId?: number | null) => {
    if (handId != null) setWorkspaceHandId(handId);
    else if (workspaceHandId == null && state?.hands[0]) setWorkspaceHandId(state.hands[0].id);
    setView('workspace');
  };

  const openMachine = (handId: number) => {
    setMachineFocusId(null);
    setView('machines');
    window.setTimeout(() => setMachineFocusId(handId), 0);
  };

  const showApproval = (approvalId: number) => {
    setFocusApprovalId(null);
    window.setTimeout(() => setFocusApprovalId(approvalId), 0);
  };

  // Open the card, job, chat, rule or channel a row on the Audit page points at.
  const openAuditRef = (entry: AuditEntry) => {
    switch (entry.refKind) {
      case 'card': {
        const id = Number(entry.refId);
        setView('chat');
        window.setTimeout(() => {
          setFocusApprovalId(null);
          setFocusApprovalId(Number.isFinite(id) ? id : null);
        }, 0);
        break;
      }
      case 'job': {
        const id = Number(entry.refId);
        setFocusJobId(Number.isFinite(id) ? id : null);
        setView('board');
        break;
      }
      case 'chat':
      case 'channel': {
        const exists = state?.channels.some((c) => c.id === entry.refId);
        setView('chat');
        setChannel(exists ? entry.refId : 'general');
        break;
      }
      case 'hand': {
        const id = Number(entry.refId);
        setWorkspaceHandId(Number.isFinite(id) ? id : state?.hands[0]?.id ?? null);
        setView('workspace');
        break;
      }
      case 'settings': {
        setModal('settings');
        break;
      }
      default: {
        const tab = recordsTabForRefKind(entry.refKind);
        if (tab) {
          setRecordsFocus({ tab, refKind: entry.refKind, refId: entry.refId });
          setView('records');
        } else {
          // A rule opens in the side panel handbook next to chat.
          setView('chat');
        }
        break;
      }
    }
  };

  const updateLabel = (() => {
    if (!update) return 'Checking for updates…';
    switch (update.status) {
      case 'current':
        return `Up to date · v${update.currentVersion}`;
      case 'available':
        return `Update v${update.latestVersion} available`;
      case 'none':
        return `No release published yet · v${update.currentVersion}`;
      default:
        return `Update check: offline · v${update.currentVersion || __APP_VERSION__}`;
    }
  })();

  const openDataFolder = async () => {
    try {
      const folder = await api.openDataFolder();
      notify('info', folder ? `Company data folder: ${folder}` : 'Company data folder opened.');
    } catch (err) {
      notify('error', plainError(err));
    }
  };

  if (bootError) {
    return (
      <div className="boot">
        <div className="boot__card">
          <RosterMark size={44} />
          <h1>Roster could not open</h1>
          <p role="alert">{plainError(bootError)}</p>
          <div className="boot__actions">
            <button type="button" className="btn btn--light" onClick={() => void openDataFolder()}>
              <Icon name="folder" size={14} /> Open data folder
            </button>
            <button type="button" className="btn btn--dark" onClick={() => void load()}>
              Retry
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (boot?.fatalError) {
    return (
      <div className="boot">
        <div className="boot__card">
          <RosterMark size={44} />
          <h1>Roster could not open your company</h1>
          <p role="alert">{plainError(boot.fatalError)}</p>
          {boot.dataFolder ? <p className="boot__path">Data folder: {boot.dataFolder}</p> : null}
          <p>Your data file was not changed. Back it up from the data folder before you try again.</p>
          <div className="boot__actions">
            <button type="button" className="btn btn--light" onClick={() => void openDataFolder()}>
              <Icon name="folder" size={14} /> Open data folder
            </button>
            <button type="button" className="btn btn--dark" onClick={() => void load()}>
              Retry
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (!boot) {
    return (
      <div className="boot" role="status" aria-live="polite">
        <div className="boot__card boot__card--quiet">
          <RosterMark size={44} />
          <p>Opening your company…</p>
        </div>
      </div>
    );
  }

  if (!state) {
    return (
      <Setup
        positions={boot.positions}
        defaultDir={boot.defaultDir}
        pointerError={boot.pointerError}
        onCreated={(next) => {
          setState(next);
          setView('chat');
          setChannel('general');
          const openJobs = next.jobs.filter((job) => !job.archived && job.status !== 'done').length;
          notify(
            'ok',
            next.hands.length > 0
              ? `${next.company.name} is ready with ${next.hands.length} hands and ${openJobs} open jobs.`
              : `${next.company.name} is ready. Hire your first hand.`,
          );
        }}
      />
    );
  }

  return (
    <div className="app">
      <header className="topbar">
        <div className="topbar__left">
          <RosterMark size={22} />
          <span className="brand__word">Roster</span>
          <span className="topbar__divider" aria-hidden="true" />
          <strong className="topbar__company" title={state.company.folder}>
            {state.company.name}
          </strong>
          {!inTauri ? <span className="mini-pill mini-pill--purple">Browser preview</span> : null}
        </div>
        <div className="topbar__right">
          {update?.status === 'available' ? (
            <button
              type="button"
              className="update-chip update-chip--available update-chip--button"
              title={update.notes ? `${update.message}\n\n${update.notes}` : update.message}
              onClick={() => setUpdateOpen(true)}
            >
              <i className="update-chip__dot" />
              <span>Update v{update.latestVersion}</span>
            </button>
          ) : (
            <span
              className={`update-chip update-chip--${update?.status ?? 'checking'}`}
              title={update?.message ?? 'Checking GitHub Releases for a newer version.'}
              role="status"
            >
              <i className="update-chip__dot" />
              <span>{updateLabel}</span>
            </span>
          )}
          <button
            type="button"
            className={`btn btn--small live-toggle ${liveDesksOpen ? 'btn--dark' : 'btn--light'}`}
            aria-pressed={liveDesksOpen}
            onClick={() => setLiveChoice(!liveDesksOpen)}
            title="Show or hide the live desks panel"
          >
            <Icon name="server" size={13} /> Live desks
            {liveDesks.length > 0 ? <span className="live-toggle__count">{liveDesks.length}</span> : null}
          </button>
          <button type="button" className="btn btn--light btn--small" onClick={() => setModal('settings')}>
            <Icon name="sliders" size={14} /> Settings
          </button>
        </div>
      </header>
      {serviceLine ? (
        <div className="service-line" role="status">
          <Icon name="alert" size={14} /> {serviceLine}
        </div>
      ) : null}
      {state && !state.settings.model.trim() && state.hands.length > 0 ? (
        <div className="service-line" role="status">
          <Icon name="alert" size={14} /> No model is selected yet. Start Ollama on this machine and pick a model in Settings.
          <button type="button" className="btn btn--light btn--small" onClick={() => setModal('settings')}>
            Open Settings
          </button>
        </div>
      ) : null}

      <div className="shell">
        <Sidebar
          state={state}
          view={view}
          channel={channel}
          drafts={drafts}
          newHandId={newHandId}
          onChat={() => setView('chat')}
          onBoard={() => setView('board')}
          onRecords={() => setView('records')}
          onAudit={() => setView('audit')}
          onOrg={() => setView('org')}
          onMachines={() => setView('machines')}
          onHandbook={openHandbook}
          onBuild={() => setView('build')}
          onWorkspace={() => openWorkspace(null)}
          onSelectChannel={(next) => {
            setView('chat');
            setChannel(next);
          }}
          onHire={() => setModal('hire')}
          onState={setState}
          notify={notify}
        />

        <ViewBoundary name="chat" resetKey={view}>
        {view === 'chat' ? (
          <Chat
            state={state}
            channel={channel}
            drafts={drafts}
            errors={errors}
            activeRequests={activeRequests}
            onSend={sendMessage}
            onStop={stop}
            onState={setState}
            notify={notify}
            onOpenBoard={(jobId) => {
              setFocusJobId(jobId ?? null);
              setView('board');
            }}
            onOpenApproval={showApproval}
            onOpenWorkspace={(handId) => openWorkspace(handId)}
            onOpenHire={() => setModal('hire')}
            onOpenSettings={() => setModal('settings')}
            onDismissError={(id) => setErrors((list) => list.filter((e) => e.id !== id))}
            siteRequests={siteRequests}
            onSiteHandled={(id) => setSiteRequests((list) => list.filter((r) => r.requestId !== id))}
          />
        ) : view === 'board' ? (
          <Board
            state={state}
            onState={setState}
            onOpenHire={() => setModal('hire')}
            notify={notify}
            focusJobId={focusJobId}
          />
        ) : view === 'audit' ? (
          <Audit state={state} onOpenRef={openAuditRef} onOpenChat={openChat} />
        ) : view === 'org' ? (
          <OrgChart
            state={state}
            onHire={() => setModal('hire')}
            onOpenMachine={openMachine}
            onOpenChat={(handId) => openHand(handId)}
          />
        ) : view === 'build' ? (
          <WhatThisBuildDoes />
        ) : view === 'machines' ? (
          <Machines
            state={state}
            onState={setState}
            notify={notify}
            onOpenWorkspace={(handId) => { setWorkspaceHandId(handId); setView('workspace'); }}
            focusHandId={machineFocusId}
          />
        ) : view === 'workspace' ? (
          <Workspace
            state={state}
            handId={workspaceHandId}
            onSelectHand={setWorkspaceHandId}
            onState={setState}
            notify={notify}
            webviewEnabled={Boolean(boot.webviewEnabled)}
            webviewError={boot.webviewError ?? null}
            onOpenChat={(handId) => openHand(handId)}
          />
        ) : (
          <Records
            state={state}
            focus={recordsFocus}
            onOpenChat={openChat}
            onOpenCard={(approvalId) => {
              setView('chat');
              window.setTimeout(() => {
                setFocusApprovalId(null);
                setFocusApprovalId(approvalId);
              }, 0);
            }}
          />
        )}
        </ViewBoundary>

        <ViewBoundary name="side panel" resetKey={`${view}|${state.approvals.length}`}>
          <SidePanel
            state={state}
            positions={boot.positions}
            liveDesks={liveDesks}
            liveDesksOpen={liveDesksOpen}
            onOpenMachine={openMachine}
            onReviewApproval={showApproval}
            onRefresh={() => void refresh()}
            onState={setState}
            onOpenBoard={() => setView('board')}
            onOpenChat={openChat}
            notify={notify}
            focusApprovalId={focusApprovalId}
          />
        </ViewBoundary>
      </div>

      {modal === 'hire' ? (
        <HireModal
          positions={boot.positions}
          state={state}
          onClose={() => setModal(null)}
          onState={setState}
          onHired={(handId, handName, title) => {
            openHand(handId);
            notify('ok', `${handName} joined the team · ${title}`);
          }}
        />
      ) : null}

      {modal === 'settings' ? (
        <SettingsModal state={state} onState={setState} onClose={() => setModal(null)} notify={notify} />
      ) : null}

      {updateOpen && update?.status === 'available' ? (
        <UpdateModal update={update} preview={!inTauri} onClose={() => setUpdateOpen(false)} notify={notify} />
      ) : null}

      <div className="toasts" aria-live="polite" aria-atomic="false">
        {toasts.map((toast) => (
          <div className={`toast toast--${toast.kind}`} key={toast.id} role={toast.kind === 'error' ? 'alert' : 'status'}>
            <span className="toast__icon">
              <Icon name={toast.kind === 'error' ? 'alert' : toast.kind === 'ok' ? 'check' : 'spark'} size={13} strokeWidth={2.2} />
            </span>
            <span>{toast.text}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
