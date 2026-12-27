// Fast stepping must refresh every image. Coalesce just the address-bar
// writes when a held key or a long replay would hit browser history limits.
let nextBookmark = 0, bookmarkTimer;
function rememberFrame(fragment, push = false) {
  clearTimeout(bookmarkTimer);
  const before = location.hash;
  if (before === fragment) return;
  const now = performance.now();
  // Reserve space for a burst of 40, then a write every 300 ms.
  if (nextBookmark > now + 12000) {
    bookmarkTimer = setTimeout(() => {
      if (location.hash === before) rememberFrame(fragment, push);
    }, 300);
    return;
  }
  nextBookmark = Math.max(now, nextBookmark) + 300;
  if (push) history.pushState(null, "", fragment);
  else history.replaceState(null, "", fragment);
}
