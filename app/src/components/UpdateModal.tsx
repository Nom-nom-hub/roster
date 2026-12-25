import { useState } from 'react';
import type { UpdateInfo } from '../types';
import { api } from '../lib/api';
import { plainError } from '../lib/errors';
import { Icon } from './BotFace';
import { Modal } from './Modal';

export function UpdateModal({
  update,
  preview,
  onClose,
  notify,
}: {
  update: UpdateInfo;
  preview: boolean;
  onClose: () => void;
  notify: (kind: 'ok' | 'info' | 'error', text: string) => void;
}) {
  const [phase, setPhase] = useState<'idle' | 'downloading' | 'downloaded' | 'installing' | 'error'>('idle');
  const [error, setError] = useState<string | null>(null);
  const [setupPath, setSetupPath] = useState<string | null>(null);
  const version = update.latestVersion ?? '';
  const notes = update.notes?.trim();
  const releaseUrl = update.url ?? 'https://github.com/Nom-nom-hub/roster/releases';
  const isPortable = Boolean(update.portable);
  const canInstall = !preview && !isPortable && Boolean(update.setupUrl);

  const download = async () => {
    if (!update.setupUrl || phase === 'downloading') return;
    setPhase('downloading');
    setError(null);
    try {
      const path = await api.downloadUpdate(update.setupUrl);
      setSetupPath(path);
      setPhase('downloaded');
    } catch (err) {
      setError(plainError(err));
      setPhase('error');
    }
  };

  const install = async () => {
    if (!setupPath || phase === 'installing') return;
    setPhase('installing');
    setError(null);
    try {
      await api.installUpdate(setupPath);
    } catch (err) {
      setError(plainError(err));
      setPhase('error');
      notify('error', plainError(err));
    }
  };

  const openRelease = async (url: string) => {
    try {
      await api.openExternal(url);
    } catch (err) {
      notify('error', plainError(err));
    }
  };

  return (
    <Modal
      title={`Update v${version}`}
      subtitle={`You are on v${update.currentVersion}. Roster checks GitHub Releases at startup and every six hours.`}
      onClose={onClose}
      wide
    >
      <div className="update-modal">
        {notes ? (
          <div className="update-notes">
            <span className="field__label">
              What changed since v{update.currentVersion} (installed) · new version v{version}
            </span>
            <pre className="update-notes__body">{notes}</pre>
          </div>
        ) : (
          <p className="update-modal__plain">
            The release notes for the versions after v{update.currentVersion} are on the release page.
          </p>
        )}

        {isPortable ? (
          <div className="update-panel update-panel--portable">
            <strong>You are running the portable build</strong>
            <p>
              Roster cannot install over a portable exe. Download the new portable file and replace your old one. Your company folder and data stay
              where they are.
            </p>
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose}>
                Later
              </button>
              {update.portableUrl ? (
                <button type="button" className="btn btn--dark" onClick={() => void openRelease(update.portableUrl!)}>
                  <Icon name="arrow" size={14} /> Download portable v{version}
                </button>
              ) : (
                <button type="button" className="btn btn--dark" onClick={() => void openRelease(releaseUrl)}>
                  <Icon name="arrow" size={14} /> Open the release page
                </button>
              )}
            </div>
            {update.portableUrl ? (
              <button type="button" className="link-btn" onClick={() => void openRelease(releaseUrl)}>
                Or open the full release page
              </button>
            ) : null}
          </div>
        ) : preview ? (
          <div className="update-panel">
            <p>
              This browser preview cannot install an update. In the Windows desktop app, Roster downloads the setup file from this release, installs
              it silently and reopens with your company folder unchanged.
            </p>
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose}>
                Close
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void openRelease(releaseUrl)}>
                <Icon name="arrow" size={14} /> Open the release page
              </button>
            </div>
          </div>
        ) : !update.setupUrl ? (
          <div className="update-panel">
            <p>This release has no Windows setup file attached. Open the release page to download the build by hand.</p>
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose}>
                Later
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void openRelease(releaseUrl)}>
                <Icon name="arrow" size={14} /> Open the release page
              </button>
            </div>
          </div>
        ) : phase === 'downloaded' || phase === 'installing' ? (
          <div className="update-panel update-panel--confirm">
            <strong>Install v{version} now?</strong>
            <p>
              Roster will close, run <code>{update.setupName ?? 'the setup file'}</code> silently and reopen on the new version. Your company folder
              and its data stay where they are.
            </p>
            {error ? (
              <p className="form-note form-note--error" role="alert">
                <Icon name="alert" size={14} /> {error}
              </p>
            ) : null}
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose} disabled={phase === 'installing'}>
                Later
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void install()} disabled={phase === 'installing'}>
                {phase === 'installing' ? 'Installing and reopening…' : 'Install and reopen'}
              </button>
            </div>
          </div>
        ) : (
          <div className="update-panel">
            <p>
              Roster downloads the setup file from the GitHub release, installs it with one confirmation, and reopens. Your company folder and its
              data stay where they are.
            </p>
            {phase === 'downloading' ? (
              <div className="update-progress" role="status" aria-live="polite">
                <div className="update-progress__bar">
                  <i />
                </div>
                <span>Downloading {update.setupName ?? 'setup file'}…</span>
              </div>
            ) : null}
            {error ? (
              <p className="form-note form-note--error" role="alert">
                <Icon name="alert" size={14} /> {error}
              </p>
            ) : null}
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose} disabled={phase === 'downloading'}>
                Later
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void download()} disabled={phase === 'downloading' || !canInstall}>
                <Icon name="arrow" size={14} />
                {phase === 'downloading' ? 'Downloading…' : phase === 'error' ? 'Try download again' : `Download and install v${version}`}
              </button>
            </div>
          </div>
        )}
      </div>
    </Modal>
  );
}
