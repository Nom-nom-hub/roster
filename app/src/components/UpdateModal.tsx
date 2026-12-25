import { useState } from 'react';
import type { UpdateInfo } from '../types';
import { api } from '../lib/api';
import { plainError } from '../lib/errors';
import { Icon } from './BotFace';
import { Modal } from './Modal';

const MISMATCH_LINE = 'The update download did not match the checksum. Nothing changed.';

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
  const [phase, setPhase] = useState<'idle' | 'downloading' | 'installing' | 'installed' | 'mismatch' | 'error'>('idle');
  const [error, setError] = useState<string | null>(null);
  const version = update.latestVersion ?? '';
  const notes = update.notes?.trim();
  const releaseUrl = update.url ?? 'https://github.com/Nom-nom-hub/roster/releases';
  const isPortable = Boolean(update.portable);
  const setupUrl = update.setupUrl ?? null;
  const setupSha256 = update.setupSha256 ?? null;
  const busy = phase === 'downloading' || phase === 'installing';
  const canInstall = !preview && !isPortable && Boolean(setupUrl) && Boolean(setupSha256);

  const downloadAndInstall = async () => {
    if (!setupUrl || !setupSha256 || busy) return;
    setError(null);
    setPhase('downloading');
    try {
      // The desktop command downloads the setup exe and checks its SHA-256
      // against the release notes. A mismatch deletes the file and stops here.
      const path = await api.downloadUpdate(setupUrl, setupSha256);
      setPhase('installing');
      await api.installUpdate(path);
      setPhase('installed');
    } catch (err) {
      const message = plainError(err);
      if (message.includes('did not match')) {
        setError(MISMATCH_LINE);
        setPhase('mismatch');
      } else {
        setError(message);
        setPhase('error');
      }
    }
  };

  const restart = async () => {
    setError(null);
    try {
      await api.restartApp();
    } catch (err) {
      const message = plainError(err);
      setError(message);
      setPhase('error');
      notify('error', message);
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
              This browser preview cannot install an update. In the Windows desktop app, Roster downloads the setup file from this release, checks
              its SHA-256 against the release notes, runs it quietly and then offers Restart with your company folder unchanged.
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
        ) : !setupUrl ? (
          <div className="update-panel">
            <p>This release has no Windows setup file. Open the release page to download the build by hand.</p>
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose}>
                Later
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void openRelease(releaseUrl)}>
                <Icon name="arrow" size={14} /> Open the release page
              </button>
            </div>
          </div>
        ) : !setupSha256 ? (
          <div className="update-panel">
            <p>This release lists no SHA-256 checksum for its Windows setup file, so Roster will not install it. Open the release page to install it by hand.</p>
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose}>
                Later
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void openRelease(releaseUrl)}>
                <Icon name="arrow" size={14} /> Open the release page
              </button>
            </div>
          </div>
        ) : phase === 'installed' ? (
          <div className="update-panel update-panel--confirm">
            <strong>v{version} is installed</strong>
            <p>
              The setup file ran quietly. Restart Roster to use v{version}. Your company data, hands, jobs, files and settings stay where they are.
            </p>
            {error ? (
              <p className="form-note form-note--error" role="alert">
                <Icon name="alert" size={14} /> {error}
              </p>
            ) : null}
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose}>
                Later
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void restart()}>
                Restart
              </button>
            </div>
          </div>
        ) : phase === 'mismatch' ? (
          <div className="update-panel">
            <p className="update-modal__plain" role="alert">
              {MISMATCH_LINE}
            </p>
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose}>
                Later
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void downloadAndInstall()}>
                <Icon name="arrow" size={14} /> Try download again
              </button>
            </div>
          </div>
        ) : (
          <div className="update-panel">
            <p>
              Roster downloads the Windows setup file from this release, checks its SHA-256 against the release notes and runs it quietly. Then it
              offers Restart. Your company folder, hands, jobs, files and settings stay where they are.
            </p>
            {busy ? (
              <div className="update-progress" role="status" aria-live="polite">
                <div className="update-progress__bar">
                  <i />
                </div>
                <span>{phase === 'downloading' ? `Downloading and checking ${update.setupName ?? 'setup file'}…` : `Installing v${version} quietly…`}</span>
              </div>
            ) : null}
            {error ? (
              <p className="form-note form-note--error" role="alert">
                <Icon name="alert" size={14} /> {error}
              </p>
            ) : null}
            <div className="modal__actions">
              <button type="button" className="btn btn--ghost" onClick={onClose} disabled={busy}>
                Later
              </button>
              <button type="button" className="btn btn--dark" onClick={() => void downloadAndInstall()} disabled={busy || !canInstall}>
                <Icon name="arrow" size={14} />
                {phase === 'downloading' ? 'Downloading…' : phase === 'installing' ? 'Installing…' : phase === 'error' ? 'Try again' : `Download and install v${version}`}
              </button>
            </div>
          </div>
        )}
      </div>
    </Modal>
  );
}
