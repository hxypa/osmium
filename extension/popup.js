const api = globalThis.browser ?? globalThis.chrome;
const $ = (id) => document.getElementById(id);
const msg = (t) => ($("msg").textContent = t);
const send = (m) => new Promise((res) => api.runtime.sendMessage(m, res));

// Which links on a page are worth grabbing, grouped for the checklist.
const GROUPS = [
  ["fuckingfast", /^https?:\/\/(www\.)?fuckingfast\.co\/(?!dl\/?$)\w/i],
  ["datanodes", /^https?:\/\/(www\.)?datanodes\.to\/\w/i],
  ["mega", /^https?:\/\/(www\.)?mega\.(nz|co\.nz|io)\/(file|folder|#)/i],
  ["gofile", /^https?:\/\/(www\.)?gofile\.io\/d\//i],
  ["mediafire", /^https?:\/\/(www\.)?mediafire\.com\/(file|folder|\?)/i],
  ["google drive", /^https?:\/\/(drive|docs)\.google\.com\/(file|drive|uc|open)/i],
  ["pixeldrain", /^https?:\/\/(www\.)?pixeldrain\.com\/(u|l)\//i],
  ["1fichier", /^https?:\/\/(www\.)?1fichier\.com\/\?/i],
  ["krakenfiles", /^https?:\/\/(www\.)?krakenfiles\.com\/view\//i],
  ["buzzheavier", /^https?:\/\/(www\.)?buzzheavier\.com\/\w/i],
  ["other hosts", /^https?:\/\/(www\.)?(send\.cm|uploadrar\.com|usersdrive\.com|hexload\.com|dropbox\.com\/s|1drv\.ms|we\.tl|wetransfer\.com\/downloads)\//i],
  ["magnet links", /^magnet:\?/i],
  [".torrent files", /\.torrent(\?|$)/i],
  ["archives & installers", /\.(rar|zip|7z|iso|exe|msi|bin|tar|gz|xz|dmg|apk|part\d+\.rar|\d{3})(\?|$)/i],
  ["video & audio files", /\.(mp4|mkv|webm|avi|mov|mp3|flac|m4a|wav)(\?|$)/i],
];

let tab, found = {};

// Fake repack sites copy famous names to spread malware. Warn when the name doesn't match the real domain.
const OFFICIAL = [
  ["fitgirl", ["fitgirl-repacks.site"]],
  ["dodi", ["dodi-repacks.site"]],
];
function checkFake(url, title) {
  let host = "";
  try { host = new URL(url).hostname.replace(/^www\./, ""); } catch { return; }
  const text = (host + " " + (title || "")).toLowerCase();
  for (const [name, domains] of OFFICIAL) {
    const claims = text.includes(name);
    const real = domains.some((d) => host === d || host.endsWith("." + d));
    if (claims && !real && host.includes(name)) {
      const w = document.getElementById("warn");
      w.style.display = "block";
      w.textContent = `⚠ This is not the official ${name} site (${domains[0]}). Copycat sites often spread malware — download from the real one.`;
    }
  }
}

async function init() {
  const s = await api.storage.local.get({ port: 52525, intercept: true, minSizeMB: 0, skipTypes: "" });
  $("intercept").checked = s.intercept;
  $("port").value = s.port;
  $("minSize").value = s.minSizeMB;
  $("skipTypes").value = s.skipTypes;
  for (const [id, key, conv] of [["intercept", "intercept", (e) => e.checked], ["port", "port", (e) => +e.value || 52525], ["minSize", "minSizeMB", (e) => +e.value || 0], ["skipTypes", "skipTypes", (e) => e.value]]) {
    $(id).addEventListener("change", () => api.storage.local.set({ [key]: conv($(id)) }));
  }

  const alive = (await send({ type: "alive" }))?.ok;
  $("dot").className = "dot " + (alive ? "on" : "off");
  $("state").textContent = alive ? "connected" : "Osmium isn't running";

  [tab] = await api.tabs.query({ active: true, currentWindow: true });
  $("pkg").value = cleanTitle(tab?.title || "");
  checkFake(tab?.url || "", tab?.title || "");
  try {
    const [{ result }] = await api.scripting.executeScript({
      target: { tabId: tab.id },
      func: () => [...document.querySelectorAll("a[href]")].map((a) => a.href),
    });
    const links = [...new Set(result)];
    found = {};
    for (const [name, re] of GROUPS) {
      const hits = links.filter((l) => re.test(l));
      if (hits.length) found[name] = hits;
    }
  } catch {
    found = {};
  }
  renderGroups();
}

function cleanTitle(t) {
  return t.replace(/\s*[-–|:]\s*(FitGirl Repacks|Download).*$/i, "").replace(/[\\/:*?"<>|]/g, "").trim().slice(0, 120);
}

function renderGroups() {
  const box = $("groups");
  box.innerHTML = "";
  const names = Object.keys(found);
  if (!names.length) {
    box.innerHTML = '<span class="muted">No downloadable links found on this page.</span>';
    $("sendLinks").disabled = true;
    return;
  }
  for (const n of names) {
    const l = document.createElement("label");
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.dataset.group = n;
    cb.checked = n !== "video & audio files";
    cb.addEventListener("change", updateCount);
    const span = document.createElement("span");
    span.textContent = found[n].length;
    l.append(cb, document.createTextNode(n), span);
    box.append(l);
  }
  updateCount();
}

function selected() {
  const urls = [];
  document.querySelectorAll("#groups input:checked").forEach((cb) => urls.push(...found[cb.dataset.group]));
  return [...new Set(urls)];
}

function updateCount() {
  const n = selected().length;
  $("sendLinks").disabled = n === 0;
  $("sendLinks").textContent = n ? `Send ${n} link${n > 1 ? "s" : ""} to Osmium` : "Send links";
}

$("sendLinks").addEventListener("click", async () => {
  const urls = selected();
  const r = await send({ type: "send", payload: { urls, referrer: tab.url, package: $("pkg").value.trim() || undefined } });
  msg(r?.ok ? `Sent ${r.res.added} link(s) to Osmium.` : "Couldn't reach Osmium. Is it running?");
});

$("video").addEventListener("click", async () => {
  const r = await send({ type: "send", payload: { urls: [tab.url], media: true } });
  msg(r?.ok ? "Sent to Osmium." : "Couldn't reach Osmium. Is it running?");
});

init();
