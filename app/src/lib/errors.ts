/**
 * Turn any thrown error into a short plain sentence for the owner. Raw stack or
 * runtime text never reaches the screen; core messages that are already plain
 * keep their wording.
 */
export function plainError(err: unknown, fallback = 'That did not work. Try again.'): string {
  let text = err instanceof Error ? err.message : typeof err === 'string' ? err : '';
  text = text.replace(/^Error:\s*/i, '').trim();
  if (!text) return fallback;
  if (/^(TypeError|ReferenceError|SyntaxError|NetworkError|AbortError|RangeError)\b/i.test(text) || /failed to fetch|networkerror|load failed|fetch failed/i.test(text)) {
    return 'Could not reach the local service. Check that it is running, then try again.';
  }
  if (/sqlite|diesel|serde|panicked|unwrap\(|os error \d+|ENOENT|EACCES|EPERM|stack trace|\bat\s+\S+:\d+/i.test(text)) {
    return 'Roster could not read or write the company file. Try again, or open the company folder in Settings.';
  }
  if (/invoke|ipc|tauri|channel closed|unknown command|connection refused/i.test(text)) {
    return 'The local service did not answer. Restart Roster and try again.';
  }
  if (text.length > 260) return fallback;
  return text;
}
