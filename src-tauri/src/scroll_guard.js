// Injected into the SilverBullet page by SB Viewer.
//
// WebKit (the Linux/macOS webview) clamps a scroller's scrollTop the moment
// its content gets shorter, even if only for one layout pass. CodeMirror
// briefly lays out the editor without a very tall widget (e.g. a big Lua
// table) when that widget leaves the rendered range, and WebKit then clamps
// the scroll position: the page jumps up by the widget's height while
// scrolling near the end.
//
// Fix: give .cm-content a min-height "floor" that follows its natural height
// upward at once, but only downward once a lower height has held for a
// moment. Shrinks that last a frame never reach the scroller; real ones
// (navigating to a shorter page, a widget collapsing) still apply.
(() => {
  if (window.__sbScrollGuard) return;
  window.__sbScrollGuard = true;

  const SETTLE_MS = 400;
  let content = null;
  let floor = 0;
  let lowerSince = 0;

  // Height of the content without the floor: the bottom of its last child.
  // (min-height on the container doesn't move its children.)
  const natural = (c) => {
    const last = c.lastElementChild;
    if (!last) return 0;
    const pad = parseFloat(getComputedStyle(c).paddingBottom) || 0;
    return last.offsetTop + last.offsetHeight + pad;
  };

  const setFloor = (h) => {
    floor = h;
    content.style.minHeight = h > 0 ? h + "px" : "";
  };

  const tick = () => {
    const c = document.querySelector(".cm-scroller > .cm-content");
    if (c !== content) {
      if (content) content.style.minHeight = "";
      content = c;
      floor = 0;
      lowerSince = 0;
    }
    if (!content) return;
    const h = Math.ceil(natural(content));
    if (h >= floor) {
      lowerSince = 0;
      if (h > floor) setFloor(h);
    } else if (!lowerSince) {
      lowerSince = performance.now();
    } else if (performance.now() - lowerSince >= SETTLE_MS) {
      lowerSince = 0;
      setFloor(h);
    }
  };

  // Raise the floor in the same frame the content grows (before any later
  // shrink can be laid out); lower it from a slow timer.
  const ro = new ResizeObserver(tick);
  const watch = () => {
    tick();
    if (content && !content.__sbObserved) {
      content.__sbObserved = true;
      ro.observe(content);
      for (const child of content.children) ro.observe(child);
      new MutationObserver((muts) => {
        for (const m of muts) for (const n of m.addedNodes) if (n.nodeType === 1) ro.observe(n);
        tick();
      }).observe(content, { childList: true });
    }
  };
  setInterval(watch, 100);
})();
