// Osmium browser bridge: talks to the Osmium app on http://127.0.0.1:<port>.
const api = globalThis.browser ?? globalThis.chrome;

const DEFAULTS = { port: 52525, intercept: true, minSizeMB: 0, skipTypes: "" };
async function settings() {
  return Object.assign({}, DEFAULTS, await api.storage.local.get(DEFAULTS));
}
async function base() {
  return `http://127.0.0.1:${(await settings()).port}`;
}

async function osmiumAlive() {
  try {
    const ctl = new AbortController();
    setTimeout(() => ctl.abort(), 800);
    const r = await fetch(`${await base()}/ping`, { signal: ctl.signal });
    return r.ok;
  } catch {
    return false;
  }
}

async function cookieHeader(url) {
  try {
    const list = await api.cookies.getAll({ url });
    return list.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

// Send links to Osmium. Cookies are only attached for a single link (the logged-in download case).
async function sendToOsmium({ urls, referrer, filename, package: pkg, media }) {
  const body = { urls, referrer, filename, package: pkg, media: !!media };
  if (urls.length === 1 && /^https?:/i.test(urls[0])) body.cookies = await cookieHeader(urls[0]);
  const r = await fetch(`${await base()}/add`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!r.ok) throw new Error(`Osmium answered ${r.status}`);
  return r.json();
}

function notify(msg) {
  try {
    api.notifications.create({ type: "basic", iconUrl: "icons/48.png", title: "Osmium", message: msg });
  } catch {}
}

// ---------- context menus ----------
api.runtime.onInstalled.addListener(() => {
  api.contextMenus.removeAll(() => {
    api.contextMenus.create({ id: "osmium-link", title: "Download with Osmium", contexts: ["link"] });
    api.contextMenus.create({ id: "osmium-media", title: "Download media with Osmium", contexts: ["video", "audio"] });
    api.contextMenus.create({ id: "osmium-page-video", title: "Download this page's video with Osmium", contexts: ["page"] });
    api.contextMenus.create({ id: "osmium-selection", title: "Send links in selection to Osmium", contexts: ["selection"] });
  });
});

api.contextMenus.onClicked.addListener(async (info, tab) => {
  try {
    if (info.menuItemId === "osmium-link") {
      await sendToOsmium({ urls: [info.linkUrl], referrer: info.pageUrl });
    } else if (info.menuItemId === "osmium-media") {
      const src = info.srcUrl && !info.srcUrl.startsWith("blob:") ? info.srcUrl : info.pageUrl;
      await sendToOsmium({ urls: [src], referrer: info.pageUrl, media: src === info.pageUrl });
    } else if (info.menuItemId === "osmium-page-video") {
      await sendToOsmium({ urls: [info.pageUrl], media: true });
    } else if (info.menuItemId === "osmium-selection") {
      const [{ result }] = await api.scripting.executeScript({
        target: { tabId: tab.id },
        func: () => {
          const sel = window.getSelection();
          const out = new Set();
          if (sel.rangeCount) {
            const frag = sel.getRangeAt(0).cloneContents();
            frag.querySelectorAll("a[href]").forEach((a) => out.add(a.href));
          }
          (sel.toString().match(/(magnet:\?[^\s"'<>]+|(?:https?|ftp):\/\/[^\s"'<>]+)/gi) || []).forEach((u) => out.add(u));
          return [...out];
        },
      });
      if (result.length) await sendToOsmium({ urls: result, referrer: info.pageUrl, package: tab.title });
    }
  } catch (e) {
    notify("Couldn't reach Osmium. Is the app running?");
  }
});

// ---------- take over browser downloads ----------
const handled = new Set();
api.downloads.onCreated.addListener(async (item) => {
  const s = await settings();
  if (!s.intercept) return;
  const url = item.finalUrl || item.url;
  if (!/^(https?|ftp):/i.test(url) || handled.has(url)) return;
  if (s.minSizeMB > 0 && item.totalBytes > 0 && item.totalBytes < s.minSizeMB * 1048576) return;
  const ext = (item.filename || url).split("?")[0].split(".").pop().toLowerCase();
  const skip = s.skipTypes.split(/[\s,]+/).filter(Boolean).map((x) => x.replace(/^\./, "").toLowerCase());
  if (skip.includes(ext)) return;
  if (!(await osmiumAlive())) return; // Osmium not running: let the browser download normally.
  try {
    await api.downloads.cancel(item.id);
    await api.downloads.erase({ id: item.id });
    const name = item.filename ? item.filename.split(/[\\/]/).pop() : undefined;
    await sendToOsmium({ urls: [url], referrer: item.referrer, filename: name });
    notify(`Sent to Osmium: ${name || url}`);
  } catch (e) {
    // If Osmium refused, retry in the browser once.
    handled.add(url);
    api.downloads.download({ url });
  }
});

// ---------- messages from the popup ----------
api.runtime.onMessage.addListener((msg, _sender, reply) => {
  (async () => {
    try {
      if (msg.type === "alive") reply({ ok: await osmiumAlive() });
      else if (msg.type === "send") reply({ ok: true, res: await sendToOsmium(msg.payload) });
    } catch (e) {
      reply({ ok: false, error: String(e) });
    }
  })();
  return true;
});
