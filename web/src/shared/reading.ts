import { untrack } from 'svelte';
const layouts = new WeakMap<Element, () => void>();

/** A release can save or restore before the browser delivers a pending resize. */
export function syncConversationLayout(box: Element) {
  layouts.get(box)?.();
}

/** WebKit truncates scrollTop writes. Round both directions alike so opposite shifts cancel. */
export function shiftConversation(box: Element, delta: number) {
  box.scrollTop += Math.sign(delta) * Math.round(Math.abs(delta));
}

/** Keep the visible line in the pane through late images, reports, and composer resizes. */
export function followConversation(content: HTMLElement, follow: (live: boolean) => void, decision: boolean) {
  const box = content.parentElement!;
  let live = !decision;
  let anchor: Element | undefined;
  let top = 0;
  let message: Element | null | undefined;
  let messageTop = 0;
  let readerTop = 0;
  let lastScroll = box.scrollTop;
  let height = box.clientHeight;
  let screen = innerHeight;

  function remember() {
    height = box.clientHeight;
    screen = innerHeight;
    lastScroll = box.scrollTop;
    const rect = box.getBoundingClientRect();
    readerTop = rect.top;
    if (live) { anchor = undefined; return; }
    const focused = document.activeElement;
    anchor = focused && content.contains(focused) && focused.matches('textarea:focus')
      ? focused
      : document.elementsFromPoint(rect.left + rect.width / 2, rect.top + 24)
          .find(el => el !== content && content.contains(el));
    if (anchor?.closest('[data-preview="true"]')) anchor = [...content.querySelectorAll('.options')].find(row => {
      const { top, bottom } = row.getBoundingClientRect();
      return top < rect.bottom && bottom > rect.top;
    }) ?? anchor;
    top = anchor?.getBoundingClientRect().top ?? 0;
    message = anchor?.closest('article');
    messageTop = message?.getBoundingClientRect().top ?? 0;
  }

  function scrolled() {
    if (box.scrollTop === lastScroll) return;
    const atBottom = box.scrollHeight - box.clientHeight - box.scrollTop <= 1;
    if (screen !== innerHeight && !atBottom) return;
    // A dock can expand and shrink before one resize callback, leaving a clamp above
    // the bottom. A notice moves the pane itself and may coincide with reading up.
    if (height !== box.clientHeight && (atBottom || box.getBoundingClientRect().top === readerTop)) {
      const grew = box.clientHeight - height, decrease = lastScroll - box.scrollTop;
      if (atBottom || (grew > 0 && decrease >= grew - 1 && decrease <= grew + 1)) {
        height = box.clientHeight;
        lastScroll = box.scrollTop;
        return;
      }
    }
    live = !decision && atBottom;
    follow(live);
    remember();
  }

  function layout() {
    // The browser can move the scroll position before delivering the scroll event.
    if (box.scrollTop !== lastScroll) scrolled();
    if (message && !content.contains(anchor!)) { anchor = message; top = messageTop; }
    // Opening a dock reveals the new field. The old reading anchor must not undo that scroll.
    const focused = content.querySelector('textarea:focus');
    if (focused && focused !== anchor) return remember();
    if (live && !focused && !content.querySelector('.keyboard-open')) box.scrollTop = box.scrollHeight;
    else if (anchor && content.contains(anchor)) {
      // When the quota row takes space above a visible answer, keep its
      // keyboard dismissal in reach without undoing an intentional scroll.
      const field = focused === anchor && focused.closest('.keyboard-open');
      const y = anchor.getBoundingClientRect().top;
      if (field && top >= readerTop && top < readerTop + height && box.clientHeight < height) {
        top = Math.max(top, box.getBoundingClientRect().top + y - field.getBoundingClientRect().top);
      }
      shiftConversation(box, y - top);
    }
    remember();
  }

  function holdOpened(event: Event) {
    const summary = (event.target as Element).closest('summary');
    if (!summary) return;
    live = false;
    remember();
    anchor = summary;
    top = summary.getBoundingClientRect().top;
    message = summary.closest('article');
    messageTop = message?.getBoundingClientRect().top ?? 0;
  }
  function toggled() {
    live = !decision && box.scrollHeight - box.clientHeight - box.scrollTop <= 1;
    follow(live);
    remember();
  }

  follow(live);
  layout();
  layouts.set(box, layout);
  const sizes = new ResizeObserver(layout);
  sizes.observe(content);
  sizes.observe(box);
  box.addEventListener('scroll', scrolled);
  content.addEventListener('click', holdOpened);
  content.addEventListener('toggle', toggled, true);
  return {
    readDecision() {
      decision = true;
      live = false;
      follow(false);
      remember();
    },
    jump() {
      decision = false;
      live = true;
      box.scrollTop = box.scrollHeight;
      follow(true);
      remember();
    },
    destroy() { layouts.delete(box); sizes.disconnect(); box.removeEventListener('scroll', scrolled); content.removeEventListener('click', holdOpened); content.removeEventListener('toggle', toggled, true); },
  };
}

export function landOn(message: Element) {
  const box = message.closest('.pane-body');
  if (box) syncConversationLayout(box);
  message.scrollIntoView({ block: 'start' });
  if (box) syncConversationLayout(box);
}

export const whenShown = (tell: () => void) => (node: Element) => {
  let shown = false;
  const check = () => { if (shown && !document.hidden) { stop(); tell(); } };
  const observer = new IntersectionObserver(rows => { shown = rows.at(-1)!.isIntersecting; check(); }, { root: node.closest('.pane-body'), rootMargin: '-24px 0px' });
  const stop = () => { observer.disconnect(); document.removeEventListener('visibilitychange', check); };
  observer.observe(node);
  document.addEventListener('visibilitychange', check);
  return stop;
};

function origin(box: Element) {
  return box.matches('.pane-body') ? 0 : box.getBoundingClientRect().top;
}

// The open lists of a view marked data-keep-open, each named by the summaries that enclose it.
function folds(box: Element) {
  return Array.from(box.querySelectorAll<HTMLDetailsElement>('[data-keep-open] details'), details => {
    const names = [];
    for (let at: HTMLDetailsElement | null = details; at; at = at.parentElement?.closest('details') ?? null) {
      names.unshift(at.querySelector(':scope > summary')?.textContent?.trim());
    }
    return { name: JSON.stringify(names), details };
  });
}

export const firstOpen = (open: () => boolean) => (details: HTMLDetailsElement) => { details.open = untrack(open); };

/** Which lists of a view marked data-keep-open are open, to give back to reopen. */
export function openLists(box: Element) {
  return folds(box).map(({ name, details }) => [name, details.open] as const);
}

/** Opens and closes the lists as they were saved; a list without a saved state keeps its own. */
export function reopen(box: Element, saved?: ReturnType<typeof openLists>) {
  const open = new Map(saved);
  for (const { name, details } of folds(box)) {
    const kept = open.get(name);
    if (kept !== undefined) details.open = kept;
  }
}

export function position(selector: string) {
  const box = document.querySelector(selector);
  if (!box) return;
  const open = openLists(box);
  syncConversationLayout(box);
  if (selector === '.pane-body' && box.scrollHeight - box.clientHeight - box.scrollTop <= 1) return;
  const top = box.getBoundingClientRect().top;
  const article = box.querySelector('.reader .markdown');
  if (article && box.scrollTop) {
    const column = article.getBoundingClientRect();
    let line = top;
    for (const nav of box.querySelectorAll('.reader > nav')) {
      const rect = nav.getBoundingClientRect();
      if (rect.left < column.right && rect.right > column.left) line = Math.max(line, rect.bottom);
    }
    const block = Array.from(article.children).findIndex(el => el.getBoundingClientRect().bottom > line);
    if (block >= 0) return { scroll: box.scrollTop, block, offset: article.children[block].getBoundingClientRect().top - top, open };
  }
  const anchor = Array.from(box.querySelectorAll<HTMLElement>('[data-entry], [data-thread]'))
    .find(el => el.getBoundingClientRect().bottom > top);
  return { scroll: box.scrollTop, id: anchor?.dataset.entry ?? anchor?.dataset.thread,
    offset: anchor && anchor.getBoundingClientRect().top - origin(box), open };
}

export function restore(selector: string, saved: ReturnType<typeof position>) {
  const box = document.querySelector(selector);
  if (!box || !saved) return;
  // Reopen the lists first so the scroll below lands on the same rows. A position saved by an older release has none.
  reopen(box, saved.open);
  syncConversationLayout(box);
  const article = box.querySelector('.reader .markdown');
  const block = article && saved.block !== undefined && article.children[saved.block];
  if (block && saved.offset !== undefined) {
    // Fonts and diagrams above the visible text can still change the layout.
    // Stop compensating as soon as the reader takes control.
    const offset = saved.offset;
    const align = () => {
      const delta = block.getBoundingClientRect().top - box.getBoundingClientRect().top - offset;
      if (Math.abs(delta) >= 0.5) box.scrollTop += delta;
    };
    const observer = new ResizeObserver(align);
    const events = new AbortController();
    function finish() { observer.disconnect(); events.abort(); }
    for (const type of ['wheel', 'pointerdown', 'touchstart', 'keydown', 'click', 'pagehide']) {
      window.addEventListener(type, finish, { capture: true, passive: true, signal: events.signal });
    }
    observer.observe(article);
    align();
    return finish;
  }
  const id = saved.id && CSS.escape(saved.id);
  const anchor = id && box.querySelector(`[data-entry="${id}"], [data-thread="${id}"]`);
  if (anchor && saved.offset !== undefined) {
    const delta = anchor.getBoundingClientRect().top - origin(box) - saved.offset;
    if (selector === '.pane-body') shiftConversation(box, delta);
    else box.scrollTop += delta;
  } else box.scrollTop = saved.scroll;
  box.dispatchEvent(new Event('scroll'));
}
