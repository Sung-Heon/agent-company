import { version } from '$app/env';
import { position, restore } from '../shared/reading.ts';
import { smallerPicture } from '../shared/shrink.ts';
import type { ImageRef } from './workspace.ts';

const attemptKey = 'ac.release.attempt';
const positionKey = 'ac.release.position';
type View = 'boards' | 'recent' | 'links';

export class PageRelease {
  ready = $state(false);
  private uploads = 0;
  private editor: Element | null = null;
  private pressing = false;
  private choosing = false;
  private checking?: AbortController;
  private navigating = false;

  readonly version = version;
  constructor(private root: string, private writing: () => boolean, private terminalOpen: () => boolean, private view: () => View, private actor: () => string | undefined) {}

  async upload(file: File, endpoint: string, token: string): Promise<ImageRef> {
    ++this.uploads;
    try {
      const body = await smallerPicture(file);
      if (body.size > 8 * 1024 * 1024) throw new Error('Use an image smaller than 8 MiB.');
      const send = async () => {
        const response = await fetch(`${endpoint}/images`, { method: 'POST', headers: { Authorization: `Bearer ${token}` }, body, signal: AbortSignal.timeout(45000) });
        return { ok: response.ok, result: await response.json() };
      };
      const afterDrop = async () => { await new Promise(next => setTimeout(next, 1500)); return send(); };
      const { ok, result } = await send().catch(afterDrop).catch(afterDrop).catch(() => { throw new TypeError('The image did not arrive.'); });
      if (!ok) throw new Error(result.error ?? 'The image could not be preserved.');
      return { ...result, client_release: this.version };
    } finally { --this.uploads; }
  }

  /** Whether this load resumes a position saved before a release reload. */
  get resuming() {
    try { return !!sessionStorage.getItem(positionKey); } catch { return false; /* @recovery Without storage there is no saved position. */ }
  }

  restore(actor: string, setView: (view: View) => void) {
    const raw = sessionStorage.getItem(positionKey);
    if (!raw) return;
    sessionStorage.removeItem(positionKey);
    let saved;
    try { saved = JSON.parse(raw); } catch { return; }
    // Another account never inherits this view, its scroll or its open lists; null names no account, and an older release saved none.
    if (saved?.url !== location.href || (saved.actor !== undefined && saved.actor !== actor)) return;
    setView(saved.view);
    requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => {
      if (saved.url !== location.href) return;
      restore('.stage', saved.stage);
      restore('.pane-body', saved.pane);
    })));
  }

  private async check() {
    this.checking?.abort();
    if (document.hidden || this.navigating) return;
    const controller = this.checking = new AbortController();
    try {
      const response = await fetch(`${this.root}_app/version.json`, {
        cache: 'no-store', signal: AbortSignal.any([controller.signal, AbortSignal.timeout(2800)])
      });
      if (!response.ok) return;
      const next = (await response.json()).version;
      if (controller.signal.aborted || document.hidden || typeof next !== 'string' || !/^[a-f0-9]{40}$/.test(next)) return;
      // Showing a pending notice on terminal close shifts the reading position before it is saved.
      this.ready = !this.terminalOpen() && next !== this.version;
      const pair = this.version + ':' + next;
      if (sessionStorage.getItem(attemptKey) === pair) return;
      sessionStorage.removeItem(attemptKey);
      if (!this.ready || this.pressing || this.choosing || this.uploads || this.writing()) return;
      const active = document.activeElement;
      if (active && (active === this.editor || (active instanceof HTMLTextAreaElement && active.inputMode === 'none' && active.value))) return;
      if (document.querySelector('.amend, .company-settings, [aria-busy=true]')) return;
      sessionStorage.setItem(positionKey, JSON.stringify({ url: location.href, actor: this.actor() ?? null, view: this.view(),
        stage: position('.stage'), pane: position('.pane-body') }));
      sessionStorage.setItem(attemptKey, pair);
      this.navigating = true;
      location.reload();
    } catch { /* @recovery The next poll retries after a restart or an incomplete response. */ }
  }

  settled(sent = false) {
    if (sent && this.editor instanceof HTMLTextAreaElement && !this.editor.value) this.editor = null;
    if (this.ready && !this.pressing && !this.writing() && this.editor !== document.activeElement) void this.check();
  }

  watch() {
    const events = new AbortController();
    const options = { signal: events.signal, capture: true };
    const wake = () => { void this.check(); };
    const edit = (event: Event) => {
      const field = event.target;
      if (!(field instanceof Element)) return;
      if (field.matches('textarea, input:not([type=file]), [contenteditable=true]')) this.editor = field;
    };
    document.addEventListener('input', edit, options);
    document.addEventListener('click', event => {
      if (event.target instanceof HTMLInputElement && event.target.type === 'file') this.choosing = true;
      else edit(event);
    }, options);
    const picked = () => { this.choosing = false; };
    document.addEventListener('change', picked, options);
    document.addEventListener('cancel', picked, options);
    document.addEventListener('keydown', edit, options);
    document.addEventListener('compositionstart', edit, options);
    document.addEventListener('pointerdown', event => { this.pressing = true; edit(event); }, options);
    const release = () => { this.pressing = false; this.settled(); };
    document.addEventListener('pointerup', () => setTimeout(release, 0), options);
    document.addEventListener('pointercancel', release, options);
    document.addEventListener('focusout', () => { if (!this.pressing) this.settled(); }, options);
    document.addEventListener('visibilitychange', () => { if (document.hidden) this.pressing = false; }, options);
    window.addEventListener('pageshow', wake, options);
    window.addEventListener('online', wake, options);
    const timer = setInterval(wake, 3000);
    wake();
    return () => { events.abort(); this.checking?.abort(); clearInterval(timer); };
  }
}
