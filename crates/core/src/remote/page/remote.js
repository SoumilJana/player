"use strict";
const $ = (id) => document.getElementById(id);
let state = null, seen = 0, shownAt = 0, dragging = false, polling = false, stopped = false;

function show(paired) { $("pair").hidden = paired; $("app").hidden = !paired; }
function clock(s) { s = Math.max(0, Math.floor(s || 0)); return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0"); }

async function api(path, body) {
  const res = await fetch(path, body === undefined ? { credentials: "same-origin" } : {
    method: "POST", credentials: "same-origin",
    headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  if (res.status === 401) { stopped = true; show(false); throw new Error("pair"); }
  return res;
}

// Waits on the laptop until something changes, so nothing runs while nothing happens.
async function poll() {
  if (polling) return;
  polling = true; stopped = false;
  while (!stopped && !document.hidden) {
    try {
      const res = await api("/api/state?seen=" + seen);
      if (!res.ok) throw new Error(res.status);
      const s = await res.json();
      seen = s.v; draw(s); show(true);
    } catch (e) {
      if (e.message === "pair") break;
      await new Promise((r) => setTimeout(r, 2000));
    }
  }
  polling = false;
}
document.addEventListener("visibilitychange", () => { if (!document.hidden) poll(); });

function row(song, i, extra) {
  const li = document.createElement("li");
  if (song.art && song.art.startsWith("https://")) {
    const img = document.createElement("img"); img.src = song.art; img.alt = ""; img.loading = "lazy"; li.append(img);
  }
  const main = document.createElement("button"); main.className = "text";
  const b = document.createElement("b"); b.textContent = song.title;
  const s = document.createElement("span"); s.textContent = song.artists;
  main.append(b, s); li.append(main);
  return { li, main };
}

function draw(s) {
  state = s; shownAt = Date.now();
  $("title").textContent = s.song ? s.song.title : "Nothing playing";
  $("artist").textContent = s.song ? s.song.artists : "";
  const art = $("art");
  if (s.song && s.song.art && s.song.art.startsWith("https://")) { if (art.src !== s.song.art) art.src = s.song.art; art.hidden = false; }
  else art.hidden = true;
  $("toggle").textContent = s.playing ? "⏸" : "▶";
  $("shuffle").classList.toggle("on", s.shuffle);
  $("repeat").classList.toggle("on", s.repeat !== "off");
  $("repeat").textContent = s.repeat === "one" ? "↻¹" : "↻";
  $("message").textContent = s.loading ? "Loading…" : (s.message || "");
  if (document.activeElement !== $("volume")) $("volume").value = s.volume;
  $("dur").textContent = s.duration ? clock(s.duration) : "";
  tick();
  $("queue-count").textContent = s.queue.length + (s.queue.length === 1 ? " song" : " songs");
  const ul = $("queue"); ul.replaceChildren();
  s.queue.forEach((song, i) => {
    const { li, main } = row(song);
    if (i === s.index) li.className = "current";
    main.onclick = () => send("/api/queue", { action: "jump", index: i });
    const x = document.createElement("button"); x.className = "small"; x.textContent = "✕"; x.setAttribute("aria-label", "Remove");
    x.onclick = () => send("/api/queue", { action: "remove", index: i });
    li.append(x); ul.append(li);
  });
}

// The position moves by itself between changes, from where it was and how long ago.
function tick() {
  if (!state || dragging) return;
  const p = state.position + (state.playing ? (Date.now() - shownAt) / 1000 : 0);
  const pos = state.duration ? Math.min(p, state.duration) : p;
  $("pos").textContent = clock(pos);
  $("seek").value = state.duration ? Math.round(1000 * pos / state.duration) : 0;
}
setInterval(() => { if (!document.hidden && state && state.playing) tick(); }, 500);

function send(path, body) { api(path, body).then(() => poll()).catch(() => {}); }
const control = (action, value) => send("/api/control", { action, value });

$("toggle").onclick = () => control("toggle");
$("prev").onclick = () => control("previous");
$("next").onclick = () => control("next");
$("shuffle").onclick = () => control("shuffle");
$("repeat").onclick = () => control("repeat");
$("seek").oninput = () => { dragging = true; if (state && state.duration) $("pos").textContent = clock(state.duration * $("seek").value / 1000); };
$("seek").onchange = () => { dragging = false; if (state && state.duration) control("seek", state.duration * $("seek").value / 1000); };
let volTimer = 0;
$("volume").oninput = () => { clearTimeout(volTimer); volTimer = setTimeout(() => control("volume", Number($("volume").value)), 80); };
$("clear").onclick = () => send("/api/queue", { action: "clear" });

function tab(name) {
  $("queue-view").hidden = name !== "queue"; $("search-view").hidden = name !== "search";
  $("tab-queue").classList.toggle("on", name === "queue"); $("tab-search").classList.toggle("on", name === "search");
}
$("tab-queue").onclick = () => tab("queue");
$("tab-search").onclick = () => tab("search");

$("search-form").onsubmit = async (e) => {
  e.preventDefault();
  const q = $("q").value.trim(); if (!q) return;
  $("search-note").textContent = "Searching…"; $("results").replaceChildren();
  try {
    const res = await api("/api/search?q=" + encodeURIComponent(q));
    const data = await res.json();
    if (!res.ok) { $("search-note").textContent = data.error || "Search failed"; return; }
    $("search-note").textContent = data.songs.length ? "" : "Nothing found";
    for (const song of data.songs) {
      const { li, main } = row(song);
      main.onclick = () => play(song.id, "now");
      for (const [label, mode] of [["Next", "next"], ["Add", "last"], ["Radio", "radio"]]) {
        const b = document.createElement("button"); b.className = "small"; b.textContent = label;
        b.onclick = () => play(song.id, mode, b); li.append(b);
      }
      $("results").append(li);
    }
  } catch (err) { if (err.message !== "pair") $("search-note").textContent = "Couldn't reach Mote"; }
};
function play(id, mode, button) {
  api("/api/play", { id, mode }).then((r) => { if (button && r.ok) { button.textContent = "✓"; } poll(); })
    .catch(() => {});
}

$("forget").onclick = async () => { try { await api("/api/forget", {}); } catch (e) {} stopped = true; show(false); };

function deviceName() {
  const ua = navigator.userAgent;
  const os = /iPhone/.test(ua) ? "iPhone" : /iPad/.test(ua) ? "iPad" : /Android/.test(ua) ? "Android phone" : /Windows/.test(ua) ? "Windows PC" : /Mac/.test(ua) ? "Mac" : "A browser";
  const br = /Edg\//.test(ua) ? "Edge" : /Firefox\//.test(ua) ? "Firefox" : /Chrome\//.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "";
  return br ? os + " · " + br : os;
}
$("pair-form").onsubmit = async (e) => {
  e.preventDefault();
  $("pair-note").textContent = "";
  try {
    const res = await fetch("/api/pair", { method: "POST", credentials: "same-origin",
      headers: { "Content-Type": "application/json" }, body: JSON.stringify({ code: $("code").value, name: deviceName() }) });
    const data = await res.json().catch(() => ({}));
    if (res.ok) { $("code").value = ""; seen = 0; poll(); }
    else if (res.status === 429) $("pair-note").textContent = "Too many tries. Wait " + data.seconds + " seconds.";
    else $("pair-note").textContent = "That code isn't right. Check Mote's Settings: it changes after each pairing.";
  } catch (err) { $("pair-note").textContent = "Couldn't reach Mote."; }
};

show(false); $("pair").hidden = true; poll();
